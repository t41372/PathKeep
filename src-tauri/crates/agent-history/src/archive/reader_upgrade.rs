//! Build a verified reader and its lexical generation on the install volume.
//! Use the opening owner’s canonical evidence for migrations and reconciliation.
//! Only the new reader, Scratch and its search generation live in the private stage.
use super::{AgentHistoryResources, Archive};
use crate::{Error, Result, capture::BackupOptions};
use std::sync::Arc;
use std::{fs, path::Path};
use vault_store::{Config, Db, Store};

const E: Db = Db::AgentHistoryEvidence;
const R: Db = Db::AgentHistoryReadModel;
const MIB: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Rebuild,
    Search,
}
#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub phase: Phase,
    pub processed: u64,
    pub total: u64,
}

#[cfg(unix)]
pub fn available_space(path: &Path) -> std::io::Result<u64> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // statvfs initializes the output on success and the CString outlives the call.
    if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let stat = unsafe { stat.assume_init() };
    Ok((u128::from(stat.f_bavail) * u128::from(stat.f_frsize)).min(u128::from(u64::MAX)) as u64)
}
#[cfg(windows)]
pub fn available_space(path: &Path) -> std::io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            path: *const u16,
            free: *mut u64,
            total: *mut u64,
            all_free: *mut u64,
        ) -> i32;
    }
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0;
    if unsafe {
        GetDiskFreeSpaceExW(path.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut())
    } == 0
    {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(free)
    }
}

/// E's migration WAL and the staged reader can live on different volumes.
pub fn available_for_replacement(config: &Config) -> std::io::Result<u64> {
    let staging = vault_layout::path(&config.root, vault_layout::ArtifactId::Staging);
    let mut free = available_space(if staging.try_exists()? { &staging } else { &config.root })?;
    for role in [E, R] {
        free = free.min(available_space(config.paths.get(role).parent().unwrap_or(&config.root))?);
    }
    Ok(free)
}

pub fn require_space(needed: u64, free: u64) -> vault_store::Result<()> {
    if free < needed {
        return Err(vault_store::Error::ConversationRebuildNeedsSpace {
            needed_bytes: needed,
            free_bytes: free,
        });
    }
    Ok(())
}

/// The installed reader and lexical files give the rebuild estimate. Leave
/// another GiB for temporary files while the old generation is still in place.
pub fn needed_space(config: &Config) -> vault_store::Result<u64> {
    let mut bytes = 1024 * MIB;
    for suffix in
        vault_layout::database_spec(R).companions.suffixes(vault_layout::CompanionUse::Install)
    {
        let mut member = config.paths.get(R).as_os_str().to_owned();
        member.push(suffix);
        match fs::symlink_metadata(member) {
            Ok(meta) if meta.is_file() => bytes += meta.len(),
            Ok(_) => {
                return Err(vault_store::Error::InvalidConfig(
                    "unexpected reader replacement member".into(),
                ));
            }
            Err(e) if !suffix.is_empty() && e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    // Tantivy's segments and metadata are files at the index root. Its semantic
    // subdirectory belongs to a separately built index.
    let search = vault_layout::path(&config.root, vault_layout::ArtifactId::AgentHistorySearch);
    match fs::read_dir(search) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                if entry.file_type()?.is_file() {
                    bytes += entry.metadata()?.len();
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok(bytes)
}

/// Canonical migrations commit at open. The owner can now announce the
/// rebuild and bind the old generation before interpretation starts.
pub struct ReaderBuild {
    store: Arc<Store>,
    total: u64,
}
impl ReaderBuild {
    pub fn open(config: &Config, stage: &Path) -> Result<Self> {
        if config.owner.is_none() {
            return Err(Error::Integrity("reader replacement requires the archive owner".into()));
        }
        let mut work = config.clone();
        let paths = vault_store::Paths::under(stage);
        work.paths.agent_history_read_model = paths.agent_history_read_model;
        work.paths.scratch = paths.scratch;
        work.databases = vec![E, R, Db::Scratch];
        work.required_existing = vec![E];
        // Share the live owner lock. Stamping the trial pair here would invalidate
        // the installed historical reader if this process stopped before the swap.
        work.pair_seals = false;
        let store = Arc::new(Store::open_detailed(work)?);
        let total = store.read(E, |s| {
            s.query_one("SELECT count(*) FROM ah_sources WHERE kind='transcript'", (), |r| {
                Ok(r.get::<u64>(0)?)
            })
        })?;
        Ok(Self { store, total })
    }
    pub fn source_files(&self) -> u64 {
        self.total
    }
    /// Verify and interpret retained bytes, then build their lexical generation.
    pub fn build(
        self,
        resources: AgentHistoryResources,
        mut send: impl FnMut(Progress) -> Result<()>,
    ) -> Result<()> {
        let Self { store, total } = self;
        let archive = Archive::bind_store(store.clone(), resources)?;
        archive.recover_unfinished_revisions()?;
        archive.recover_backup_runs()?;
        let mut event = Progress { phase: Phase::Rebuild, processed: 0, total };
        archive.build_replacement_reader(
            &BackupOptions { read_git: false, ..Default::default() },
            &mut |_| {
                event.processed += 1;
                send(event)
            },
        )?;
        if store.read(R, |s| s.integrity_check())? != ["ok"] {
            return Err(Error::Integrity(
                "replacement reader failed integrity verification".into(),
            ));
        }
        let total = store.read(R, |s| {
            s.query_one(
                "SELECT count(*) FROM ah_sessions WHERE current_only=0 OR conversation_current=1",
                (),
                |r| Ok(r.get::<u64>(0)?),
            )
        })?;
        event = Progress { phase: Phase::Search, processed: 0, total };
        send(event)?;
        archive.build_replacement_index(&mut |_| {
            event.processed += 1;
            send(event)
        })?;
        if archive.projection_generation()? > 0 {
            archive.search(&crate::SearchQuery {
                text: "pathkeepverificationprobe".into(),
                harness: None,
                project_path: None,
                limit: 1,
            })?;
        }
        archive.stop_jobs();
        drop(archive);
        store.pause()?.close()?;
        Ok(())
    }
}
