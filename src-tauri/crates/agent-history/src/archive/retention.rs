//! Responsibilities: share verified prefixes and retire superseded state bytes atomically.
//! Not responsible for: selecting sources or treating parser coverage as raw integrity.
use super::{Archive, RevisionInfo};
use crate::Result;
use vault_store::{Db, Priority, Session, params};

/// Release measurements select one bounded slice size for capture, export and verification.
pub const SLICE_BYTES: usize = 4 * 1024 * 1024;

pub(super) fn is_prefix(
    archive: &Archive,
    old: &RevisionInfo,
    new: i64,
    length: u64,
    cancel: &vault_store::CancelToken,
) -> Result<bool> {
    let info = RevisionInfo {
        id: new,
        source_id: old.source_id.clone(),
        digest: String::new(),
        byte_len: length,
        captured_at: 0,
        capture_format: "native".into(),
        bytes_retained: true,
    };
    Ok(archive.revision_prefix_cancellable(old, &info, cancel)?.0)
}

pub(super) fn retire_manifest(tx: &Session<'_>, revision: i64) -> vault_store::Result<()> {
    tx.execute(
        "
        INSERT OR IGNORE INTO ah_chunk_garbage(hash) SELECT chunk_hash FROM ah_revision_chunks
        WHERE revision_id=?1",
        [revision],
    )?;
    tx.execute("DELETE FROM ah_revision_chunks WHERE revision_id=?1", [revision])?;
    Ok(())
}

pub(super) fn share_prefix(
    tx: &Session<'_>,
    previous: i64,
    selected: i64,
) -> vault_store::Result<()> {
    // Flatten every incoming edge in the publication transaction. Readers look up
    // this direct manifest each time they load a slice, including already-open readers.
    let manifest: Option<i64> = tx.query_one(
        "SELECT manifest_revision_id FROM ah_revisions WHERE id=?1",
        [selected],
        |r| Ok(r.get(0)?),
    )?;
    let target = manifest.unwrap_or(selected);
    tx.execute(
        "UPDATE ah_revisions SET manifest_revision_id=?1 WHERE manifest_revision_id=?2 OR id=?2",
        params![target, previous],
    )?;
    retire_manifest(tx, previous)
}

pub(super) fn retain_latest_state(
    tx: &Session<'_>,
    source: &str,
    selected: i64,
) -> vault_store::Result<Vec<i64>> {
    // A manifest may still back a prefix recorded under another retention policy.
    let expired = tx.query(
        "SELECT r.id FROM ah_revisions r WHERE r.source_id=?1 AND r.id<>?2
         AND r.state='complete' AND r.bytes_retained=1
         AND r.state_format=(SELECT state_format FROM ah_revisions
                             WHERE id=?2 AND source_id=?1 AND state='complete' AND bytes_retained=1)
         AND NOT EXISTS (SELECT 1 FROM ah_reference_bindings b WHERE b.target_revision=r.id)
         AND NOT EXISTS (SELECT 1 FROM ah_revisions p WHERE p.manifest_revision_id=r.id
                         AND p.bytes_retained=1)",
        params![source, selected],
        |r| Ok(r.get::<i64>(0)?),
    )?;
    for &revision in &expired {
        retire_manifest(tx, revision)?;
        tx.execute("UPDATE ah_revisions SET bytes_retained=0 WHERE id=?1", [revision])?;
    }
    Ok(expired)
}

impl Archive {
    pub(crate) fn reclaim_slices_with_cancel(
        &self,
        cancel: &vault_store::CancelToken,
    ) -> Result<()> {
        loop {
            cancel.check().map_err(|_| crate::Error::Cancelled)?;
            let count = self.store.write(Db::AgentHistoryEvidence, Priority::Batch, |tx| {
                let hashes = tx.query(
                    "SELECT hash FROM ah_chunk_garbage ORDER BY hash LIMIT 128",
                    (),
                    |r| Ok(r.get::<String>(0)?),
                )?;
                for hash in &hashes {
                    tx.execute(
                        "DELETE FROM ah_chunks WHERE hash=?1 AND NOT EXISTS(SELECT 1 FROM
                        ah_revision_chunks WHERE chunk_hash=?1)",
                        [hash.as_str()],
                    )?;
                    tx.execute("DELETE FROM ah_chunk_garbage WHERE hash=?1", [hash.as_str()])?;
                }
                Ok(hashes.len())
            })?;
            if count == 0 {
                return Ok(());
            }
        }
    }
}
