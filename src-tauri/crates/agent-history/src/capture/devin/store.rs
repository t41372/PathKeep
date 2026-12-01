//! Check the shared store's format and member keys without reading a transcript.
use super::*;
use crate::adapters::devin::{LINEAR_MESSAGES, ROLLBACK_JOURNAL, UNKNOWN_SCHEMA};
use rusqlite::{Connection, ffi};
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

pub(super) const MEMBER_IDS: &str = "SELECT id FROM main.sessions ORDER BY id";

pub(super) const TABLES: &[(&str, &str)] = &[
    ("sessions", "id"),
    ("message_nodes", "session_id"),
    ("tool_call_state", "session_id"),
    ("subagent_heads", "session_id"),
    ("live_row_times", "session_id"),
    ("session_window_tools", "session_id"),
    ("prompt_history", "session_id"),
    ("rendered_commits", "session_id"),
];

pub(super) fn schema_reason(db: &rusqlite::Connection) -> Result<Option<&'static str>> {
    let mode: String =
        db.pragma_query_value(None, "journal_mode", |r| r.get(0)).map_err(sqlite::source_error)?;
    if mode != "wal" {
        return Ok(Some(ROLLBACK_JOURNAL));
    }
    let linear: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE name='messages' AND type='table')
         AND NOT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE name='message_nodes' AND type='table')",
        [], |r| r.get(0)
    ).map_err(sqlite::source_error)?;
    if linear {
        return Ok(Some(LINEAR_MESSAGES));
    }
    let mut columns =
        db.prepare("SELECT name FROM pragma_table_info(?1,'main') WHERE EXISTS
             (SELECT 1 FROM pragma_table_list WHERE schema='main' AND name=?1 AND type='table' AND wr=0)").map_err(sqlite::source_error)?;
    for &(table, owner) in TABLES {
        let names = columns
            .query_map([table], |r| r.get::<_, String>(0))
            .and_then(|rows| rows.collect::<std::result::Result<Vec<_>, _>>())
            .map_err(sqlite::source_error)?;
        let required: &[&str] = match table {
            "sessions" => &["id", "created_at", "main_chain_id", "working_directory"],
            "message_nodes" => {
                &["session_id", "node_id", "row_id", "created_at", "parent_node_id", "chat_message"]
            }
            _ => std::slice::from_ref(&owner),
        };
        if !required.iter().all(|key| names.iter().any(|name| name == key)) {
            return Ok(Some(UNKNOWN_SCHEMA));
        }
    }
    Ok(None)
}

/// SQLite owns the open database descriptor. A simultaneous preview must never close
/// a separate descriptor for the inode while a backup holds its POSIX read locks.
pub(super) struct Store {
    db: Connection,
    deadline: Instant,
    path: PathBuf,
    identity: std::fs::Metadata,
    #[cfg(windows)]
    witness: same_file::Handle,
}

impl Store {
    pub(super) fn open(path: &Path, root: &Path, cancel: &CancelToken) -> Result<Self> {
        let path = files::ensure_source_path(path, root)?;
        #[cfg(windows)]
        let witness = same_file::Handle::from_path(&path)?;
        #[cfg(windows)]
        let identity = witness.as_file().metadata()?;
        #[cfg(not(windows))]
        let identity = path.symlink_metadata()?;
        let (db, deadline) =
            sqlite::open_snapshot(&path, &Default::default(), &|| cancel.check().is_err())?;
        Ok(Self {
            db,
            deadline,
            path,
            identity,
            #[cfg(windows)]
            witness,
        })
    }

    /// Inspect the native version bytes before BEGIN, which can block a rollback-journal writer.
    pub(super) fn header_reason(&self) -> Result<Option<&'static str>> {
        let mut header = [0u8; 20];
        let mut file: *mut ffi::sqlite3_file = std::ptr::null_mut();
        // FILE_POINTER borrows the main VFS file from this open connection. xRead
        // fills our buffer (zero-padding a short read) without opening another file.
        let rc = unsafe {
            let rc = ffi::sqlite3_file_control(
                self.db.handle(),
                c"main".as_ptr(),
                ffi::SQLITE_FCNTL_FILE_POINTER,
                std::ptr::from_mut(&mut file).cast(),
            );
            if rc != ffi::SQLITE_OK {
                return Err(sqlite::source_error(rusqlite::Error::SqliteFailure(
                    ffi::Error::new(rc),
                    None,
                )));
            }
            let read = (*(*file).pMethods).xRead.expect("open SQLite file has xRead");
            read(file, header.as_mut_ptr().cast(), header.len() as i32, 0)
        };
        if rc != ffi::SQLITE_OK && rc != ffi::SQLITE_IOERR_SHORT_READ {
            return Err(sqlite::source_error(rusqlite::Error::SqliteFailure(
                ffi::Error::new(rc),
                None,
            )));
        }
        Ok(if !header.starts_with(b"SQLite format 3\0") {
            Some(UNKNOWN_SCHEMA)
        } else if header[18..20] == [1, 1] {
            Some(ROLLBACK_JOURNAL)
        } else {
            None
        })
    }

    pub(super) fn still_current(&self) -> bool {
        files::matches_witness(&self.path, &self.identity)
    }

    pub(super) fn read<T>(
        &self,
        cancel: &CancelToken,
        began: impl FnOnce(),
        visit: impl FnOnce(&Connection, Instant) -> Result<T>,
    ) -> Result<T> {
        sqlite::read_transaction(&self.db, self.deadline, &|| cancel.check().is_err(), began, visit)
    }

    pub(super) fn finish<T>(self, released: impl FnOnce() -> T) -> (T, bool) {
        #[cfg(windows)]
        {
            drop(self.db);
            let result = released();
            (result, files::matches_released_witness(&self.path, &self.witness))
        }
        #[cfg(not(windows))]
        {
            // The transaction has ended. Keep SQLite's inode pinned for the final stat.
            let result = released();
            (result, self.still_current())
        }
    }
}

pub(in crate::capture) enum StorePreview {
    Candidate { reason: Option<&'static str> },
    Excluded { reason: &'static str },
}

impl StorePreview {
    fn unsupported(code: &'static str) -> Self {
        Self::Excluded {
            reason: if code == UNKNOWN_SCHEMA { Diagnostic::UNSUPPORTED_FORMAT } else { code },
        }
    }
}

/// The picker checks the store catalogue and the session-ID index only.
pub(in crate::capture) fn preview(
    file: &Artifact,
    root: &SourceRoot,
    tree: &Discovery<'_>,
    cancel: &CancelToken,
) -> Result<StorePreview> {
    tree.check()?;
    if !tree.still_selected() {
        return Err(Error::SourceChanged("preview directory was replaced".into()));
    }
    let input = Store::open(&file.path, &root.root, cancel)?;
    let result = if let Some(code) = input.header_reason()? {
        StorePreview::unsupported(code)
    } else {
        input.read(
            cancel,
            || {},
            |db, _| {
                if !input.still_current() || !tree.still_selected() {
                    return Err(Error::SourceChanged("preview store was replaced".into()));
                }
                if let Some(code) = schema_reason(db)? {
                    return Ok(StorePreview::unsupported(code));
                }
                let mut stmt = db.prepare(MEMBER_IDS).map_err(sqlite::source_error)?;
                let mut ids = stmt.query([]).map_err(sqlite::source_error)?;
                while let Some(row) = ids.next().map_err(sqlite::source_error)? {
                    tree.check()?;
                    if row.get_ref(0).map_err(sqlite::source_error)?.as_str().is_err() {
                        return Ok(StorePreview::Candidate {
                            reason: Some("devin-invalid-session-id"),
                        });
                    }
                }
                Ok(StorePreview::Candidate { reason: None })
            },
        )?
    };
    let (_, current) = input.finish(|| ());
    if !current || !tree.still_selected() {
        return Err(Error::SourceChanged("preview store was replaced".into()));
    }
    Ok(result)
}
