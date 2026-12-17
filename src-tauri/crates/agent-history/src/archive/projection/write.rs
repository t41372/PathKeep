//! Responsibilities: bound parser writes and atomically publish an attempt token.
//! Not responsible for: allocating attempt identities, parsing or retiring raw data.
use super::coverage::validate_coverage;
use super::{ProjectionAttempt, current_projection_id, publish_outbox, require_work, retire};
use crate::adapters::identity::ConversationKey;
use crate::archive::{SourceInfo, attachment_counts::AttachmentCounter, selection::Selection};
use crate::{Error, Result, archive::Archive, model::SessionMetadata};
use vault_store::{Db, OptionalRow, Priority, params};

const MAX_METADATA_BYTES: usize = 64 * 1024 * 1024;

impl Archive {
    /// Makes one fully staged interpretation visible and records search work in
    /// the same transaction. Its raw revision may equal the previous one's.
    pub fn publish_projection_attempt(
        &self,
        attempt: &ProjectionAttempt,
        metadata: &SessionMetadata,
        complete: bool,
    ) -> Result<()> {
        self.publish_projection_attempt_with_coverage(attempt, metadata, complete, complete)
    }

    /// Publishes parsing and resolved-reference coverage together, so a source
    /// with missing attachments is never briefly advertised as complete.
    pub fn publish_projection_attempt_with_coverage(
        &self,
        attempt: &ProjectionAttempt,
        metadata: &SessionMetadata,
        parser_complete: bool,
        combined_complete: bool,
    ) -> Result<()> {
        self.publish_with_job(
            attempt,
            metadata,
            parser_complete,
            combined_complete,
            &Default::default(),
        )
    }
    /// Publishes a staged interpretation under the caller’s cancellation and decode budget.
    pub fn publish_with_job(
        &self,
        attempt: &ProjectionAttempt,
        metadata: &SessionMetadata,
        parser_complete: bool,
        combined_complete: bool,
        job: &crate::read_model::JobControl,
    ) -> Result<()> {
        let _lease = self.jobs.track(&job.cancel)?;
        validate_coverage(parser_complete, combined_complete)?;
        validate_metadata(metadata)?;
        self.stage_reader(attempt, &Default::default(), job)?;
        self.publish_staged(
            attempt,
            metadata,
            parser_complete,
            combined_complete,
            super::ReaderStage::Ready,
            job,
            attempt.revision_id.into(),
        )
        .map(drop)
    }

    pub(crate) fn publish_staged(
        &self,
        attempt: &ProjectionAttempt,
        metadata: &SessionMetadata,
        parser_complete: bool,
        combined_complete: bool,
        reader: super::ReaderStage,
        job: &crate::read_model::JobControl,
        head: crate::archive::RevisionInput<'_>,
    ) -> Result<PublishedIdentity> {
        let _lease = self.jobs.track(&job.cancel)?;
        validate_coverage(parser_complete, combined_complete)?;
        validate_metadata(metadata)?;
        job.cancel.check().map_err(|_| Error::Cancelled)?;

        let expected_head = head.id;

        if head.for_revision(attempt.revision_id).revision(self)?.source_id != attempt.source_id {
            return Err(Error::InvalidInput("revision belongs to another source".into()));
        }
        let source = head.source(self, &attempt.source_id)?;
        if source.latest_revision_id != Some(expected_head) {
            return Err(Error::SourceChanged(
                "raw revision was superseded before projection publication".into(),
            ));
        }
        let key = self.conversation_key(
            &attempt.source_id,
            head.for_revision(attempt.revision_id),
            metadata,
        )?;
        let switch = SourceSwitch::new(
            attempt.clone(),
            source.clone(),
            metadata.clone(),
            key.clone(),
            reader,
            parser_complete,
            combined_complete,
        )?;
        let rollout = switch.rollout.clone();
        let conversation_id = switch.conversation_id.clone();
        if head.committed.is_some() && key.relation.base_native_id.is_none() {
            let _gate = self
                .publication_gate
                .lock()
                .map_err(|_| Error::Integrity("publication gate was poisoned".into()))?;
            self.require_capture_head(attempt, expected_head)?;
            let simple = switch.clone();
            let published =
                self.store.write(Db::AgentHistoryReadModel, Priority::Batch, move |tx| {
                    simple.install_singleton(tx)
                })?;
            if let Some(identity) = published {
                self.flush_reader_heads_controlled(&job.cancel)?;
                return Ok(identity);
            }
        }
        let counter = self.build_attachment_counter(attempt.id, attempt.revision_id)?;
        let snapshot = self.projection_generation()?;
        self.prepare_lineage_boundaries(&source, attempt, &key.relation, rollout.as_deref())?;
        let election = Election::prepare(
            self,
            &source,
            &conversation_id,
            attempt.revision_id,
            &key,
            metadata,
        )?;
        let _publication = self
            .publication_gate
            .lock()
            .map_err(|_| Error::Integrity("publication gate was poisoned".into()))?;
        self.require_capture_head(attempt, expected_head)?;
        job.cancel.check().map_err(|_| Error::Cancelled)?;
        let identity = self.store.write(Db::AgentHistoryReadModel, Priority::Batch, move |tx| {
            let now = tx.query_one("SELECT coalesce(max(seq),0) FROM ah_outbox", (), |r| {
                Ok(r.get::<i64>(0)?)
            })?;
            if now != snapshot {
                return Err(crate::query::operation(Error::SourceChanged(
                    "publication changed while source relations were being validated".into(),
                )));
            }
            switch.install(tx, counter, election.selection, election.prior, election.remaining)
        })?;
        self.flush_reader_heads_controlled(&job.cancel)?;
        Ok(identity)
    }

    fn require_capture_head(&self, attempt: &ProjectionAttempt, expected: i64) -> Result<()> {
        if self.source(&attempt.source_id)?.latest_revision_id != Some(expected) {
            return Err(Error::SourceChanged(
                "raw revision was superseded before projection publication".into(),
            ));
        }
        Ok(())
    }
}

pub(crate) struct PublishedIdentity {
    pub prior: Option<String>,
    pub current: Option<(String, bool)>,
}

/// Copy comparisons read immutable Evidence outside the model transaction.
pub(crate) struct Election {
    selection: Selection,
    prior: Option<String>,
    remaining: Option<Selection>,
}

impl Election {
    pub(crate) fn prepare(
        archive: &Archive,
        source: &SourceInfo,
        conversation: &str,
        revision: i64,
        key: &ConversationKey,
        metadata: &SessionMetadata,
    ) -> Result<Self> {
        let selection = super::super::selection::choose(
            archive,
            source,
            conversation,
            revision,
            key,
            metadata,
        )?;
        let id = source.id.clone();
        let prior = archive.store.read(Db::AgentHistoryReadModel, move |tx| {
            tx.query_one("SELECT conversation_id FROM ah_sessions WHERE id=?1", [id], |r| {
                Ok(r.get::<String>(0)?)
            })
            .optional()
        })?;
        let remaining = match &prior {
            Some(id) if id != conversation => {
                super::super::selection::remaining(archive, id, &source.id)?
            }
            _ => None,
        };
        Ok(Self { selection, prior, remaining })
    }
}

#[derive(Clone)]
pub(crate) struct SourceSwitch {
    attempt: ProjectionAttempt,
    source: SourceInfo,
    metadata: SessionMetadata,
    key: ConversationKey,
    conversation_id: String,
    rollout: Option<String>,
    source_time: Option<String>,
    current_only: bool,
    generation_group: Option<String>,
    reader: super::ReaderStage,
    parser_complete: bool,
    combined_complete: bool,
}

impl SourceSwitch {
    pub(crate) fn new(
        attempt: ProjectionAttempt,
        source: SourceInfo,
        metadata: SessionMetadata,
        key: ConversationKey,
        reader: super::ReaderStage,
        parser_complete: bool,
        combined_complete: bool,
    ) -> Result<Self> {
        let harness = source.harness.parse()?;
        let native = crate::adapters::adapter(harness);
        Ok(Self {
            conversation_id: key.id(harness, &source.id),
            rollout: native.physical_source_id(&source.relative_path),
            source_time: native.source_time(&source.relative_path),
            current_only: native.current_source_only(),
            generation_group: native.generation_group(&source.relative_path),
            source,
            metadata,
            key,
            attempt,
            reader,
            parser_complete,
            combined_complete,
        })
    }

    pub(crate) fn install_singleton(
        self,
        tx: &vault_store::Session<'_>,
    ) -> vault_store::Result<Option<PublishedIdentity>> {
        const NEEDS_RELATIONS:&str="SELECT EXISTS(SELECT 1 FROM ah_sessions WHERE conversation_id=?1 AND id<>?2)
                     OR EXISTS(SELECT 1 FROM ah_sessions WHERE id=?2 AND conversation_id<>?1)
                     OR EXISTS(SELECT 1 FROM ah_event_references WHERE projection_id=?3)
                     OR EXISTS(SELECT 1 FROM ah_sessions WHERE harness=?4 AND lineage_base_native_id=?5)";
        let source = &self.attempt.source_id;
        let needs_relations = tx.query_one(
            NEEDS_RELATIONS,
            params![
                self.conversation_id.as_str(),
                source.as_str(),
                self.attempt.id,
                self.source.harness.as_str(),
                self.rollout.clone()
            ],
            |r| Ok(r.get::<i64>(0)? != 0),
        )?;
        if needs_relations {
            return Ok(None);
        }
        self.install_group(tx, None, false).map(Some)
    }

    pub(crate) fn install_group(
        self,
        tx: &vault_store::Session<'_>,
        election: Option<Election>,
        check_references: bool,
    ) -> vault_store::Result<PublishedIdentity> {
        let counter = if check_references {
            AttachmentCounter::from_group(tx, self.attempt.id, self.attempt.revision_id)?
        } else {
            AttachmentCounter { id: 0, total: 0 }
        };
        if let Some(election) = election {
            return self.install(
                tx,
                counter,
                election.selection,
                election.prior,
                election.remaining,
            );
        }
        let source = &self.attempt.source_id;
        let prior = tx
            .query_one(
                "SELECT conversation_id FROM ah_sessions WHERE id=?1 AND native_id<>''",
                [source.as_str()],
                |r| Ok(r.get::<String>(0)?),
            )
            .optional()?;
        let selection = Selection::singleton(source);
        self.install(tx, counter, selection, prior, None)
    }

    fn install(
        self,
        tx: &vault_store::Session<'_>,
        counter: AttachmentCounter,
        selection: Selection,
        prior: Option<String>,
        prior_selection: Option<Selection>,
    ) -> vault_store::Result<PublishedIdentity> {
        let Self {
            attempt,
            source,
            metadata,
            key,
            conversation_id,
            rollout,
            source_time,
            current_only,
            generation_group,
            reader,
            parser_complete,
            combined_complete,
        } = self;
        let base_native = key.relation.base_native_id.clone();
        let relation = serde_json::to_string(&key.relation).map_err(crate::query::operation)?;
        let fork = key.relation.forked_from_native_id.clone();
        let fork_path = key.relation.fork_path.clone();
        let parent_path = key.relation.parent_path;
        let mut metadata = metadata.clone();
        metadata.native_id = key.native_id;
        metadata.parent_session_id = key.relation.parent_native_id.or(metadata.parent_session_id);
        let title_source = if metadata.title.is_some() { "tool" } else { "first-message" };
        let current = (!metadata.native_id.is_empty()).then(|| {
            (conversation_id.clone(), metadata.parent_session_id.is_some() || parent_path.is_some())
        });
        require_work(tx, &attempt)?;
        if matches!(reader, super::ReaderStage::Ready) {
            crate::read_model::publication::install(tx, &attempt)?;
        } else {
            tx.execute("UPDATE ah_reader_version SET state='retired' WHERE attempt=?1 AND state IN ('staging','ready')",[attempt.id])?;
        }
        if let Some(previous) = current_projection_id(tx, &attempt.source_id)? {
            retire(tx, &attempt.source_id, previous)?;
        }
        let (previous_counter, previously_identified) = tx
            .query_one(
                "SELECT attachment_generation,native_id<>'' FROM ah_sessions WHERE id=?1",
                [attempt.source_id.as_str()],
                |row| Ok((row.get::<i64>(0)?, row.get::<i64>(1)? != 0)),
            )
            .optional()?
            .unwrap_or_default();
        tx.execute(
            "INSERT INTO ah_sessions(id, source_id, native_id, harness, project_path,
                    title, created_at, updated_at, origin, harness_version, parent_session_id,
                    model, revision_id, projection_id, parser_version, complete, conversation_id,
                    origin_mark, source_root, relative_path, relation_json, generation,
                    title_source, parent_path, rollout_native_id, lineage_base_native_id,
                    forked_from_native_id, fork_path, current_only, source_time, generation_group,
                    first_record_digest,attachment_generation,attachments_not_kept)
                 VALUES(?1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11,
                    ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26,
                    ?27, ?28, ?29, ?30, ?31, ?32, ?33) ON CONFLICT(id) DO UPDATE SET
                    native_id=excluded.native_id, harness=excluded.harness,
                    project_path=excluded.project_path, title=excluded.title,
                    created_at=excluded.created_at, updated_at=excluded.updated_at,
                    origin=excluded.origin, harness_version=excluded.harness_version,
                    parent_session_id=excluded.parent_session_id, model=excluded.model,
                    revision_id=excluded.revision_id, projection_id=excluded.projection_id,
                    parser_version=excluded.parser_version, complete=excluded.complete,
                    conversation_id=excluded.conversation_id, origin_mark=excluded.origin_mark,
                    source_root=excluded.source_root, relative_path=excluded.relative_path,
                    relation_json=excluded.relation_json, generation=excluded.generation,
                    title_source=excluded.title_source, parent_path=excluded.parent_path,
                    rollout_native_id=excluded.rollout_native_id,
                    lineage_base_native_id=excluded.lineage_base_native_id,
                    forked_from_native_id=excluded.forked_from_native_id,
                    fork_path=excluded.fork_path, current_only=excluded.current_only,
                    source_time=excluded.source_time, generation_group=excluded.generation_group,
                    first_record_digest=excluded.first_record_digest,
                 attachment_generation=excluded.attachment_generation,
                 attachments_not_kept=excluded.attachments_not_kept",
            params![
                attempt.source_id.clone(),
                metadata.native_id,
                source.harness,
                metadata.project_path,
                metadata.title,
                metadata.created_at,
                metadata.updated_at,
                metadata.origin,
                metadata.harness_version,
                metadata.parent_session_id,
                metadata.model,
                attempt.revision_id,
                attempt.id,
                attempt.parser_version,
                i64::from(parser_complete),
                conversation_id.clone(),
                key.origin_mark,
                source.root,
                source.relative_path,
                relation,
                key.generation as i64,
                title_source,
                parent_path,
                rollout,
                base_native,
                fork,
                fork_path,
                i64::from(current_only),
                source_time,
                generation_group,
                key.first_record_digest,
                counter.id,
                counter.total as i64,
            ],
        )?;
        counter.publish(tx, previous_counter)?;
        selection.publish(tx, &conversation_id, Some(&attempt.source_id))?;
        if let (Some(selection), Some(id)) = (prior_selection, prior.as_ref()) {
            selection.publish(tx, id, None)?;
        }
        publish_outbox(tx, &attempt.source_id, attempt.revision_id, attempt.id)?;
        super::coverage::write_status(
            tx,
            &attempt.source_id,
            Some((combined_complete, true)),
            Some(true),
            false,
        )?;
        crate::read_model::publication::refresh(tx, &attempt.source_id, prior.as_deref())?;
        tx.execute("DELETE FROM ah_projection_work WHERE session_id=?1", [attempt.source_id])?;
        Ok(PublishedIdentity { prior: prior.filter(|_| previously_identified), current })
    }
}

pub(crate) fn validate_metadata(metadata: &SessionMetadata) -> Result<()> {
    let bytes = [
        Some(metadata.native_id.as_str()),
        metadata.project_path.as_deref(),
        metadata.title.as_deref(),
        Some(metadata.origin.as_str()),
        metadata.harness_version.as_deref(),
        metadata.parent_session_id.as_deref(),
        metadata.forked_from_session_id.as_deref(),
        metadata.model.as_deref(),
    ]
    .into_iter()
    .flatten()
    .fold(0usize, |total, value| total.saturating_add(value.len()));
    if bytes > MAX_METADATA_BYTES {
        return Err(Error::LimitExceeded("session metadata exceeds 64 MiB".into()));
    }
    Ok(())
}
