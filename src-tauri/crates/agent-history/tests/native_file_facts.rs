//! A recent write can share a filesystem clock tick with the read that saved it.
//! End-to-end checks use source bytes counted by the producer lease.
#[allow(dead_code)]
mod support;

use agent_history::{Archive, Harness, SourceRoot};
use std::{fs, path::Path, sync::Arc, time::Duration};

struct Fixture {
    _dir: tempfile::TempDir,
    root: SourceRoot,
    archive: Arc<Archive>,
}
impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
        let root = SourceRoot { harness: Harness::Pi, root: dir.path().join("pi") };
        Self { _dir: dir, root, archive: Arc::new(archive) }
    }
    fn write(&self) -> std::path::PathBuf {
        support::fixtures::pi(&self.root.root, "/synthetic/work", "file-facts", "question")
    }
    fn backup(&self) -> (u64, u64) {
        let lease = self.archive.reserve_backup(Default::default()).unwrap();
        let report = lease
            .execute(
                self.archive.start_backup_run().unwrap(),
                std::slice::from_ref(&self.root),
                vec![],
            )
            .unwrap();
        assert_eq!(report.status, "complete", "{:?}", report.issues);
        (report.captured, lease.source_bytes_read())
    }
}

fn age() {
    std::thread::sleep(Duration::from_millis(2100));
}

#[test]
fn a_file_read_in_its_change_window_requires_another_full_read() {
    let fixture = Fixture::new();
    let file = fixture.write();
    assert_eq!(fixture.backup().0, 1);
    age();
    let (saved, read) = fixture.backup();
    assert_eq!(saved, 0);
    assert!(read >= fs::metadata(&file).unwrap().len());
    assert_eq!(fixture.backup(), (0, 0), "the second read can establish the facts");
}

fn replace(path: &Path) {
    let modified = fs::metadata(path).unwrap().modified().unwrap();
    let text = fs::read_to_string(path).unwrap();
    let replacement = path.with_extension("replacement");
    let changed = text.replace("question", "QUESTION");
    assert_ne!(text, changed);
    fs::write(&replacement, changed).unwrap();
    fs::File::options().write(true).open(&replacement).unwrap().set_modified(modified).unwrap();
    fs::rename(replacement, path).unwrap();
}

#[test]
fn a_replacement_at_the_same_path_is_saved() {
    let fixture = Fixture::new();
    let file = fixture.write();
    age();
    fixture.backup();
    assert_eq!(fixture.backup(), (0, 0));
    replace(&file);
    assert_eq!(fixture.backup().0, 1);
}

#[cfg(windows)]
#[test]
fn a_writer_can_open_and_write_while_capture_inspects_the_file() {
    use std::{cell::Cell, io::Write};

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("stream");
    fs::write(&file, vec![b'a'; 128 * 1024]).unwrap();
    let polls = Cell::new(0);
    let inspected = agent_history::capture::files::inspect(&file, dir.path(), &|| {
        polls.set(polls.get() + 1);
        // During the second 64 KiB chunk, the source reader is still open and
        // the pre-read facts have already been sampled.
        if polls.get() == 3 {
            fs::OpenOptions::new().write(true).open(&file).unwrap().write_all(b"b").unwrap();
        }
        false
    });
    assert!(matches!(inspected, Ok(_) | Err(agent_history::Error::SourceChanged(_))));
    assert_eq!(fs::read(file).unwrap()[0], b'b');
}

#[cfg(windows)]
#[test]
fn the_backup_after_writer_close_saves_a_same_size_rewrite() {
    use agent_history::capture::BackupOptions;
    use std::io::Write;

    let fixture = Fixture::new();
    let file = fixture.write();
    age();
    assert_eq!(fixture.backup().0, 1);
    assert_eq!(fixture.backup(), (0, 0));
    let before = fs::read_to_string(&file).unwrap();
    let after = before.replace("question", "QUESTION");
    assert_ne!(after, before);
    assert_eq!(after.len(), before.len());

    let writer = fs::OpenOptions::new().write(true).open(&file).unwrap();
    let replacement = after.clone();
    let options = BackupOptions {
        progress: Some(Arc::new(move |event| {
            // Capture has checked the source. The tool rewrites it through the
            // handle it opened before the backup began.
            if event.phase == "finishing" {
                (&writer).write_all(replacement.as_bytes()).unwrap();
            }
        })),
        ..Default::default()
    };
    let report = fixture.archive.backup(std::slice::from_ref(&fixture.root), &options).unwrap();
    assert_eq!(report.status, "complete", "{:?}", report.issues);
    assert_eq!((report.captured, report.unchanged), (0, 1));
    drop(options); // Close the last writing handle before the next backup.
    assert_eq!(fixture.backup().0, 1);
    let sources = fixture.archive.list_sources(&Default::default()).unwrap();
    let mut saved = Vec::new();
    fixture.archive.write_raw(sources.items[0].latest_revision_id.unwrap(), &mut saved).unwrap();
    assert_eq!(saved, after.as_bytes());
}

#[test]
fn only_the_revision_that_supplied_the_facts_can_use_them() {
    let fixture = Fixture::new();
    let file = fixture.write();
    age();
    fixture.backup();
    replace(&file);
    age();
    fixture.backup();
    assert_eq!(fixture.backup(), (0, 0));
    // Put the older evidence head back while leaving the newer local facts in place.
    let path = fixture.archive.root().to_owned();
    drop(fixture.archive);
    let db = rusqlite::Connection::open(
        path.join(vault_layout::database_path(vault_store::Db::AgentHistoryEvidence)),
    )
    .unwrap();
    assert_eq!(db.execute("UPDATE ah_sources SET latest_revision_id=(SELECT min(id) FROM ah_revisions WHERE state='complete')",[]).unwrap(),1);
    drop(db);
    let fixture = Fixture { archive: Arc::new(Archive::open(&path, b"").unwrap()), ..fixture };
    let (captured, read) = fixture.backup();
    assert_eq!(captured, 1);
    assert!(read >= fs::metadata(file).unwrap().len());
}

#[cfg(unix)]
#[test]
fn a_rewrite_between_the_first_and_last_bytes_of_inspection_cannot_establish_facts() {
    use std::cell::Cell;
    use std::io::{Seek, Write};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stream");
    fs::write(&path, vec![b'a'; 128 * 1024]).unwrap();
    age();
    let calls = Cell::new(0);
    let result = agent_history::capture::files::inspect(&path, dir.path(), &|| {
        calls.set(calls.get() + 1);
        // Cancellation is polled before opening and before each 64 KiB read.
        if calls.get() == 3 {
            let mut f = fs::OpenOptions::new().write(true).open(&path).unwrap();
            f.seek(std::io::SeekFrom::Start(0)).unwrap();
            f.write_all(b"b").unwrap();
        }
        false
    });
    assert!(matches!(result, Err(agent_history::Error::SourceChanged(_))));
}
