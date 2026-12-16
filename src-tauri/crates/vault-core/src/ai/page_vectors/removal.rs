//! Responsibilities: the browsing semantic index the user frees in Settings while semantic
//! search is off: what is on disk (every model's index, and the files an older version kept
//! its index in), a review of it, and removing exactly what was reviewed.
//! Not responsible for: the Agent semantic index (`conversation_vectors`), whether semantic
//! search is off or the receipt is still the user's (`vault-worker`'s data kinds).
//! Failure modes: a backup, or an index build queued or running, refuses both steps, so no
//! build writes pieces while they are removed; anything written between the review and the
//! removal (a file, an Intelligence write) expires the review; a paused build is cancelled in the
//! same commit that forgets the ledger, so it never resumes over files that are gone; removal
//! takes the publication lock, so no search reads a piece while it is removed, and the ones
//! after it find no index; a folder linked outside the archive is refused, never followed.
use super::SWITCH;
use crate::{Vault, ai_sidecar};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};
use vault_store::{Db, Priority, Session};

/// What a review of the index saw, local to the archive it was made on.
pub struct KeptIndex {
    pub bytes: u64,
    files: u64,
    archive: Arc<()>,
    writes: i64,
}

/// Refusals the command layer turns into the same codes as freeing the Agent index.
#[derive(Debug, thiserror::Error)]
pub enum RemovalRefusal {
    #[error("archive-busy")]
    Busy,
    #[error("preview-expired")]
    Expired,
}

/// Intelligence's change counter on its writer connection, or none while an index build is
/// queued or running.
fn database_stamp(s: &Session<'_>) -> Result<Option<i64>> {
    let (active, writes) = s.query_one(
        "SELECT EXISTS(SELECT 1 FROM ai_jobs WHERE state IN ('queued','running')
            AND job_type IN ('index-build','index-clear')), total_changes()",
        (),
        |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
    )?;
    Ok((active == 0).then_some(writes))
}

/// The bytes of every file under the index folders, and a signature of their names, sizes and
/// times. Only metadata: hashing gigabytes of vectors to open a dialog would stall the disk.
fn inventory(v: &Vault) -> Result<(u64, u64)> {
    let mut bytes = 0;
    let mut signature = DefaultHasher::new();
    for path in ai_sidecar::storage_roots(v.paths()) {
        let parent = path.parent().context("semantic index path has no parent")?;
        if parent.try_exists()? {
            ensure!(
                parent.canonicalize()?
                    == v.paths()
                        .app_root
                        .canonicalize()?
                        .join(parent.strip_prefix(&v.paths().app_root)?),
                "semantic index parent is linked outside its archive"
            );
        }
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            meta => ensure!(!meta?.is_symlink(), "linked semantic index directory"),
        }
        for entry in walkdir::WalkDir::new(&path).follow_root_links(false).sort_by_file_name() {
            let entry = entry?;
            entry.path().hash(&mut signature);
            let meta = entry.metadata()?;
            meta.modified()?.hash(&mut signature);
            meta.len().hash(&mut signature);
            if meta.is_file() {
                bytes += meta.len();
            }
        }
    }
    Ok((bytes, signature.finish()))
}

/// Removes the browsing semantic index when the archive is handed to PathKeep 0.5.0: every
/// model's index of pages, which 0.5.0 cannot read, count or free, and a v0.5 index under
/// `derived/vectors/` this version had not finished moving, which 0.5.0 cannot keep without the
/// per-visit rows Intelligence version 6 dropped. 0.5.0 builds its own after its next backup.
/// Under the publication lock, so no search reads a piece while it goes. A folder linked outside
/// the archive is removed as a link, never followed.
pub(crate) fn remove_for_older_version(paths: &crate::ProjectPaths) -> Result<()> {
    let _lock = SWITCH.write().unwrap();
    for id in [vault_layout::ArtifactId::SemanticIndex, vault_layout::ArtifactId::Vectors] {
        let index = paths.artifact_path(id);
        match fs::symlink_metadata(&index) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
            Ok(meta) if meta.is_dir() => vault_fs::remove_dir_all(&index)?,
            Ok(_) => fs::remove_file(&index)?,
        }
    }
    Ok(())
}

/// The bytes `remove_for_older_version` would remove, for the handoff's preview. Only metadata,
/// and a folder linked outside the archive counts as its link.
pub(crate) fn bytes_for_older_version(paths: &crate::ProjectPaths) -> Result<u64> {
    let mut bytes = 0;
    for id in [vault_layout::ArtifactId::SemanticIndex, vault_layout::ArtifactId::Vectors] {
        let index = paths.artifact_path(id);
        if !index.try_exists()? {
            continue;
        }
        for entry in walkdir::WalkDir::new(&index).follow_root_links(false) {
            let meta = entry?.metadata()?;
            if meta.is_file() {
                bytes += meta.len();
            }
        }
    }
    Ok(bytes)
}

/// Reviews what freeing would remove.
pub fn kept_browsing_index(v: &Vault) -> Result<KeptIndex> {
    let _backup = v.begin_backup().map_err(|_| RemovalRefusal::Busy)?;
    let archive = v.store().read_token(Db::Archive)?;
    let writes = v
        .write(Db::Intelligence, Priority::Interactive, database_stamp)?
        .ok_or(RemovalRefusal::Busy)?;
    let (bytes, files) = inventory(v)?;
    Ok(KeptIndex { bytes, files, archive, writes })
}

/// Removes what `kept` reviewed, once `authorize` (which checks the user's settings and holds
/// them still) allows it.
pub fn free_browsing_index(
    v: &Vault,
    kept: &KeptIndex,
    authorize: impl FnOnce() -> Result<crate::ControlGate>,
) -> Result<()> {
    let _backup = v.begin_backup().map_err(|_| RemovalRefusal::Busy)?;
    let files_match = inventory(v)? == (kept.bytes, kept.files)
        && Arc::ptr_eq(&v.store().read_token(Db::Archive)?, &kept.archive);
    let reviewed = kept.writes;
    let control = authorize()?;
    v.write(Db::Intelligence, Priority::Interactive, move |s| {
        let Some(writes) = database_stamp(s)? else { return Ok(Err(RemovalRefusal::Busy)) };
        if !files_match || writes != reviewed {
            return Ok(Err(RemovalRefusal::Expired));
        }
        s.execute(
            "UPDATE ai_jobs SET state='cancelled',stop_requested=1,finished_at=?1,updated_at=?1,
                heartbeat_at=NULL,lease_owner=NULL,lease_expires_at=NULL
                WHERE state IN ('paused','stale') AND job_type IN ('index-build','index-clear')",
            [crate::utils::now_rfc3339()],
        )?;
        s.execute("DELETE FROM ai_index_ledger", ())?;
        Ok(Ok(()))
    })??;
    drop(control);
    // Only files under the lock: a search holding a database connection may be waiting for it.
    // A build that read the manifests before this can no longer publish over what is removed.
    let _lock = SWITCH.write().unwrap();
    for path in ai_sidecar::storage_roots(v.paths()) {
        if path.is_file() {
            crate::durable_io::remove_file_durably(&path)?;
        } else if path.try_exists()? {
            vault_fs::remove_dir_all(&path)?;
        }
    }
    ensure!(inventory(v)?.0 == 0, "semantic index bytes remain after removal");
    Ok(())
}
