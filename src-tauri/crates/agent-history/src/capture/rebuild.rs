//! Rebuild an empty model from retained evidence, including already acknowledged marks.
//! Installation, source authorization and filesystem replacement belong to the data owner.
use super::{BackupOptions, check_cancel};
use crate::{Archive, ArtifactKind, Error, Result};
use vault_store::Db;

pub(super) fn budgets(
    archive: &Archive,
    revision: i64,
    options: &BackupOptions,
) -> Result<BackupOptions> {
    let mut record = options.max_record_bytes;
    let mut decoded = options.max_decoded_bytes;
    let mut after = String::new();
    loop {
        check_cancel(options)?;
        let cursor = after.clone();
        let versions=archive.store.read(Db::AgentHistoryEvidence,move |s|s.query(
            "SELECT parser_version FROM ah_parse_reports WHERE revision_id=?1 AND parser_version>?2 ORDER BY parser_version LIMIT 32",
            vault_store::params![revision,cursor],|r|Ok(r.get::<String>(0)?)))?;
        let Some(last) = versions.last() else { break };
        after = last.clone();
        for version in versions {
            if let Some((_, limits)) = version.split_once(":record=")
                && let Some((r, d)) = limits.split_once(":decoded=")
                && let (Ok(r), Ok(d)) = (r.parse::<usize>(), d.parse::<u64>())
            {
                if r > 64 * 1024 * 1024 {
                    return Err(Error::Integrity("invalid retained parser budget".into()));
                }
                record = record.max(r);
                decoded = decoded.max(d);
            }
        }
    }
    Ok(BackupOptions {
        max_record_bytes: record,
        max_decoded_bytes: decoded,
        cancel: options.cancel.clone(),
        progress: options.progress.clone(),
        read_git: false,
        ..Default::default()
    })
}

impl Archive {
    /// Reconstructs a new read model offline using a disposable working copy of evidence.
    /// The caller keeps the original evidence, including its run ledger and capture grants.
    pub fn rebuild_from_retained_evidence(&self, options: &BackupOptions) -> Result<()> {
        self.rebuild_model(options, false, |_| Ok(()))
    }

    /// Recover marks before the staged memberships change, so trusted old marks
    /// can follow a verified one-to-one change and a destination edit wins.
    pub fn rebuild_salvaged_model(
        &self,
        options: &BackupOptions,
        input: &vault_store::Config,
        trust_model: bool,
        diag: &mut crate::archive::salvage::Diagnostics,
    ) -> Result<()> {
        self.rebuild_model(options, true, |archive| {
            archive.recover_salvaged_marks(input, trust_model, &options.cancel, diag)?;
            archive.exclude_unproven_groups(diag, &options.cancel)
        })
    }

    fn exclude_unproven_groups(
        &self,
        diag: &crate::archive::salvage::Diagnostics,
        cancel: &vault_store::CancelToken,
    ) -> Result<()> {
        use vault_store::Priority;
        if diag.incomplete_membership_inventory {
            self.store.write(Db::AgentHistoryEvidence, Priority::Batch, |s| {
                s.execute("UPDATE ah_identity_changes SET continuation=0", ())?;
                Ok(())
            })?;
        } else if diag.has_lost_memberships {
            let mut after = String::new();
            loop {
                cancel.check().map_err(|_| Error::Cancelled)?;
                let ids =
                    self.store.read(Db::Scratch, move |s| {
                        s.query(
                    "SELECT id FROM salvage_lost_membership WHERE id>?1 ORDER BY id LIMIT 128",
                    [after], |r|Ok(r.get::<String>(0)?))
                    })?;
                let Some(last) = ids.last() else { break };
                after = last.clone();
                self.store.write(Db::AgentHistoryEvidence,Priority::Batch,move|s|{
                    for id in ids {
                        s.execute("UPDATE ah_identity_changes SET continuation=0 WHERE old_id=?1 OR new_id=?1",[id])?;
                    }
                    Ok(())
                })?;
            }
        }
        Ok(())
    }

    fn rebuild_model(
        &self,
        options: &BackupOptions,
        salvage: bool,
        before_reconcile: impl FnOnce(&Self) -> Result<()>,
    ) -> Result<()> {
        use vault_store::{Db, OptionalRow, Priority, params};
        if self.projection_generation()? != 0 {
            return Err(Error::InvalidInput("cold rebuild requires an empty projection".into()));
        }
        let _producer = self.jobs.enter(Some(&options.cancel))?;
        Self::verify_retained_evidence(&self.store, &options.cancel)?;
        self.begin_identity_batch()?;
        let mut query = crate::query::SourceQuery {
            kind: Some(ArtifactKind::Transcript),
            ..Default::default()
        };
        loop {
            let page = self.list_sources(&query)?;
            for source in page.items {
                let harness = match source.harness.parse() {
                    Ok(h) => h,
                    Err(_) if salvage => continue,
                    Err(e) => return Err(e),
                };
                if source.latest_revision_id.is_none()
                    || self.retired_fallback(&source)?
                    || !crate::adapters::adapter(harness)
                        .publishes_transcript(&source.relative_path)
                {
                    self.stage_unpublished_membership(&source.id)?;
                    continue;
                }
                let id = source.id.clone();
                let published = self.store.read(Db::AgentHistoryEvidence, move |s| {
                    s.query_one(
                        "SELECT revision_id FROM ah_source_conversations WHERE source_id=?1",
                        [id],
                        |r| Ok(r.get::<i64>(0)?),
                    )
                    .optional()
                })?;
                let head = source.latest_revision_id.expect("retained transcript head");
                let fallback = published.filter(|rev| *rev != head);
                let interpret = |revision, preserve_previous| {
                    self.reinterpret(
                        &source.id,
                        options,
                        super::reparse::Mode::Rebuild { revision, preserve_previous },
                    )
                };
                let mut revision = head;
                match interpret(head, fallback.is_some()) {
                    Err(error)
                        if super::reparse::native_limitation(&error) && fallback.is_some() =>
                    {
                        revision = fallback.unwrap();
                        interpret(revision, false)?;
                        self.set_coverage(&source.id, false)?;
                    }
                    Err(error) if salvage && super::reparse::native_limitation(&error) => {}
                    result => {
                        result?;
                    }
                }
                self.observe_membership(
                    None,
                    &source.id,
                    revision,
                    false,
                    crate::archive::MembershipInput::Lookup(None),
                    &options.cancel,
                )?;
            }
            let Some(next) = page.next_cursor else { break };
            query.after = Some(next);
        }
        // Metadata may still carry an old parser's membership. Its exclusion
        // participates in the group decision just like a parsed one-to-zero.
        self.store.write(Db::AgentHistoryEvidence,Priority::Batch,|s| {
            s.execute("INSERT OR IGNORE INTO ah_identity_changes(src,old_id,revision,child,changed,continuation)
                SELECT c.source_id,c.conversation_id,c.revision_id,c.is_child,0,0 FROM ah_source_conversations c
                JOIN ah_sources s ON s.id=c.source_id WHERE s.kind<>'transcript'",())?;
            Ok(())
        })?;
        before_reconcile(self)?;
        self.finish_identity_batch(crate::archive::MembershipRun::Rebuild, &options.cancel)?;
        // Ordinary attachment only replays pending edits. A new model needs every
        // canonical mark, including acknowledged edits and marks on trashed sessions.
        let mut after = String::new();
        loop {
            check_cancel(options)?;
            let cursor = after.clone();
            let rows = self.store.read(Db::AgentHistoryEvidence,move |s| s.query(
                "SELECT conversation_id,starred,put_away,trashed_at,title FROM ah_user_state WHERE conversation_id>?1 ORDER BY conversation_id LIMIT 128",
                [cursor], |r| Ok((r.get::<String>(0)?,r.get::<i64>(1)?,r.get::<i64>(2)?,r.get::<Option<i64>>(3)?,r.get::<Option<String>>(4)?))))?;
            let Some(last) = rows.last() else { break };
            after = last.0.clone();
            self.store.write(Db::AgentHistoryReadModel, Priority::Batch, move |s| {
                for (id, star, away, trash, title) in rows {
                    s.execute(
                        "INSERT OR REPLACE INTO ah_user_state VALUES(?1,?2,?3,?4,?5)",
                        params![id, star, away, trash, title],
                    )?;
                }
                Ok(())
            })?;
        }
        self.ensure_projects()?;
        self.refresh_project_rollups()?;
        self.refresh_insight_hours(&options.cancel)?;
        self.synchronize_search()?;
        Ok(())
    }
}
