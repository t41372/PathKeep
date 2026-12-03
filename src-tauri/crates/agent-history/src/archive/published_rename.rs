//! Recognize a reader ID switch whose evidence transaction never ran.
//! Responsibilities: the proof that a published new ID is a one-to-one rename of the
//! evidence's ID, and replaying the ordinary membership observation for it.
//! Not responsible for: splits and merges (the next capture or reparse observes them), or
//! deciding when to look (open-time maintenance does).
use super::Archive;
use crate::Result;
use vault_store::{CancelToken, Db, Store, params};

/// The read model and the evidence are separate databases. A crash, or a backup stopped
/// between a source's publication and the end of its batch, leaves the reader at the new ID
/// while the evidence still names the old one; nothing else would ever look again.
pub(crate) struct PublishedRename {
    sources: Vec<(String, i64)>,
}

impl PublishedRename {
    /// A stable physical source locates the two groups. Every source and revision
    /// must agree, with no other owner of either name in the other store.
    pub(crate) fn at_source(store: &Store, source: &str, current: &str) -> Result<Option<Self>> {
        let source = source.to_owned();
        let destination = current.to_owned();
        let before = store.read(Db::AgentHistoryEvidence, move |tx| {
            tx.query(
                "SELECT c.conversation_id, c.source_id, c.revision_id,
                        raw.latest_revision_id IS c.revision_id
                 FROM ah_source_conversations witness
                 JOIN ah_source_conversations c ON c.conversation_id = witness.conversation_id
                 JOIN ah_sources raw ON raw.id = c.source_id
                 WHERE witness.source_id = ?1 AND NOT EXISTS (
                     SELECT 1 FROM ah_source_conversations WHERE conversation_id = ?2)
                 ORDER BY c.source_id",
                params![source, destination],
                |r| {
                    Ok((
                        r.get::<String>(0)?,
                        r.get::<String>(1)?,
                        r.get::<i64>(2)?,
                        r.get::<bool>(3)?,
                    ))
                },
            )
        })?;
        let Some((previous, ..)) = before.first() else { return Ok(None) };
        if before.iter().any(|(_, _, _, at_head)| !at_head) {
            return Ok(None);
        }
        let old = previous.clone();
        let new = current.to_owned();
        let source_count = before.len() as i64;
        let after = store.read(Db::AgentHistoryReadModel, move |tx| {
            tx.query(
                "SELECT s.id, s.revision_id, h.members = ?3 AND s.native_id <> '' AND EXISTS (
                            SELECT 1 FROM ah_reader_member m JOIN ah_reader_version v ON v.token=m.version
                            WHERE m.publication=h.publication AND m.source=s.id AND v.source=s.id
                              AND v.revision=s.revision_id AND v.attempt=s.projection_id AND v.state='published')
                 FROM ah_sessions s JOIN ah_reader_head h ON h.conversation=s.conversation_id
                 WHERE s.conversation_id=?1
                   AND NOT EXISTS (SELECT 1 FROM ah_sessions WHERE conversation_id=?2)
                   AND NOT EXISTS (SELECT 1 FROM ah_reader_head WHERE conversation=?2)
                 ORDER BY s.id",
                params![new, old, source_count],
                |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?, r.get::<bool>(2)?)),
            )
        })?;
        let former_sources = before.iter().map(|(_, source, revision, _)| (source, revision));
        let current_sources = after.iter().map(|(source, revision, _)| (source, revision));
        if !former_sources.eq(current_sources) || after.iter().any(|(_, _, ready)| !ready) {
            return Ok(None);
        }
        Ok(Some(Self {
            sources: before.into_iter().map(|(_, source, rev, _)| (source, rev)).collect(),
        }))
    }

    pub(crate) fn observe(&self, archive: &Archive, cancel: &CancelToken) -> Result<()> {
        for (source, revision) in &self.sources {
            cancel.check().map_err(|_| crate::Error::Cancelled)?;
            archive.observe_membership(
                None,
                source,
                *revision,
                false,
                crate::archive::MembershipInput::Lookup(None),
                cancel,
            )?;
        }
        Ok(())
    }
}
