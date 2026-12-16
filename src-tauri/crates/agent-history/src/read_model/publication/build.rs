//! Builds private source pages from retained evidence. Visibility is owned by the head-switch transaction.
mod prepared;
use super::{pages, *};
use crate::{
    Archive, ParseContext,
    archive::{ProjectionAttempt, projection::require_work},
};
use sha2::{Digest, Sha256};
use vault_store::{OptionalRow, Priority, Session, params};

pub(super) fn require_staging(tx: &Session<'_>, owner: &str) -> vault_store::Result<()> {
    tx.query_one(
        "SELECT 1 FROM ah_reader_version v WHERE v.token=?1 AND ((v.state='staging' AND
                 EXISTS(SELECT 1 FROM ah_projection_work w WHERE w.session_id=v.source AND
                 w.projection_id=v.attempt)) OR (v.state='repairing' AND EXISTS(SELECT 1 FROM
                 ah_sessions s WHERE s.id=v.source AND s.projection_id=v.attempt)))",
        [owner],
        |_| Ok(()),
    )
}

pub(super) fn key(id: &str) -> String {
    hex::encode(Sha256::digest(id.as_bytes()))
}

/// The final bounded page batch and its directory counts share the ready transaction.
pub(crate) struct BuiltPages {
    pending: Vec<pages::EncodedPiece>,
    saved: Option<crate::capture::lanes::Queued<Vec<pages::EncodedPiece>>>,
    records: u64,
    max_frame: u64,
    format_version: Option<String>,
    spans: u64,
    facts: i64,
    checkpoints: i64,
    flat: Option<(Extents, bool)>,
}
struct PageSource {
    source: crate::archive::SourceInfo,
    active_id: Option<String>,
    unreadable: bool,
    measured_frame: Option<u64>,
}
impl BuiltPages {
    pub(crate) fn summary_rows(&mut self) -> Option<fact_pages::NativeRows<'_>> {
        self.collect_pieces();
        fact_pages::detached(&self.pending)
    }
    pub(crate) fn pieces(&self) -> usize {
        self.pending.len() + self.saved.iter().flat_map(|q| &q.items).map(Vec::len).sum::<usize>()
    }
    pub(crate) fn write_bytes(&self) -> usize {
        self.saved
            .iter()
            .flat_map(|q| &q.items)
            .flatten()
            .chain(&self.pending)
            .filter(|p| self.max_frame > REPLAY_LIMIT || !p.is_display())
            .map(pages::EncodedPiece::bytes)
            .sum()
    }

    fn ready(self, tx: &Session<'_>, token: &str) -> vault_store::Result<()> {
        let (count, max_frame, format_version) =
            (self.records, self.max_frame, self.format_version.clone());
        self.insert(tx, token)?;
        tx.execute(
            "UPDATE ah_reader_version SET
                 records=?2,selective=?3,state='ready',max_frame=?4,format_version=?5 WHERE
                 token=?1",
            params![
                token,
                count as i64,
                i64::from(max_frame > REPLAY_LIMIT),
                max_frame as i64,
                format_version
            ],
        )?;
        manifest::sign_version(tx, token)
    }
    fn insert(self, tx: &Session<'_>, owner: &str) -> vault_store::Result<()> {
        require_staging(tx, owner)?;
        pages::insert_pages(tx, owner, self.pending)?;
        if let Some((e, duplicates)) = self.flat {
            tx.execute("UPDATE ah_reader_version SET rank_pages=?2,visible_total=?3,nonempty_blocks=?4,
                 lookup_pages=?5,postings=?6,leaf_count=-1,directory_pages=?8,duplicate_ids=?7 WHERE token=?1",
                 params![owner,e.blocks as i64,e.visible as i64,e.nonempty as i64,e.lookup as i64,e.postings as i64,i64::from(duplicates),e.directories as i64])?;
        }
        tx.execute(
            "UPDATE ah_reader_version SET span_count=?2,fact_count=?3,checkpoint_count=?4,
             pieces=(SELECT count(*) FROM ah_reader_page WHERE owner=?1) WHERE token=?1",
            params![owner, self.spans as i64, self.facts, self.checkpoints],
        )?;
        Ok(())
    }
}
fn create_version(
    tx: &Session<'_>,
    parser: &ProjectionAttempt,
    revision: &crate::archive::RevisionInfo,
    record_limit: i64,
    decoded_limit: i64,
) -> vault_store::Result<String> {
    let token: String = tx.query_one("SELECT lower(hex(randomblob(16)))", (), |r| Ok(r.get(0)?))?;
    tx.execute(
                "INSERT INTO ah_reader_version(token,attempt,source,revision,digest,byte_len,codec,renderer,records,selective,state,record_limit,decoded_limit,max_frame,format_version)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,0,0,'staging',?9,?10,0,NULL)",
                params![
                    token.clone(),
                    parser.id,
                    parser.source_id.as_str(),
                    revision.id,
                    revision.digest.as_str(),
                    revision.byte_len as i64,
                    CODEC,
                    RENDERER,
                    record_limit,
                    decoded_limit
                ],
            )?;
    Ok(token)
}

impl Entry {
    pub(super) fn interpret(
        locator: RecordLocator,
        ctx: &RecordContext,
        sqlite_transcript: bool,
        value: Option<&serde_json::Value>,
        previous: &mut Option<String>,
        run_start: &mut u64,
    ) -> Result<Self> {
        let event = value.map(|v| ctx.interpret(locator.ordinal, v.clone())).transpose()?;
        Ok(Self::from_record(
            locator,
            ctx,
            sqlite_transcript,
            value,
            event.as_ref(),
            previous,
            run_start,
        ))
    }
    fn from_record(
        locator: RecordLocator,
        ctx: &RecordContext,
        sqlite_transcript: bool,
        value: Option<&serde_json::Value>,
        event: Option<&InterpretedRecord>,
        previous: &mut Option<String>,
        run_start: &mut u64,
    ) -> Self {
        let boundary = event.and_then(|r| r.boundary.clone());
        let visible = boundary.is_some()
            || event.is_some_and(|r| {
                !r.parts.is_empty()
                    || sqlite_transcript
                        && (r.event.role.as_deref() == Some("tool")
                            || r.event.references.iter().any(|r| r.kind == "attachment")
                            || r.event
                                .payload
                                .pointer("/message/content")
                                .and_then(serde_json::Value::as_array)
                                .is_some_and(|blocks| {
                                    blocks.iter().any(crate::read_model::parts::media_block)
                                }))
            });
        let (id, parent, kind, role, timestamp) = event
            .map(|r| {
                (
                    r.event.native_id.clone(),
                    r.event.parent_id.clone(),
                    r.event.kind.clone(),
                    r.event.role.clone(),
                    r.event.timestamp,
                )
            })
            .unwrap_or_default();
        let first_kept = value.and_then(|v| v["firstKeptEntryId"].as_str()).map(str::to_owned);
        let tokens_before = boundary.as_ref().and_then(|b| b.tokens_before);
        if parent.is_none() || &parent != previous {
            *run_start = locator.ordinal.0
        }
        let declared_root = ctx.unordered_nodes() && id.is_some() && parent.is_none()
            || matches!(ctx, RecordContext::Pi { version: Some(1), .. })
            || value.is_some_and(|v| v.get("parentId").is_some_and(serde_json::Value::is_null));
        previous.clone_from(&id);
        Self {
            visible,
            boundary,
            locator,
            context: ctx.clone(),
            id,
            parent,
            run_start: *run_start,
            declared_root,
            kind,
            role,
            timestamp,
            first_kept,
            tokens_before,
        }
    }
}
impl Archive {
    /// A local reader failure leaves a rebuildable member. The parser has already
    /// saved its report, and capture can still publish the native session and events.
    pub(crate) fn stage_capture_reader(
        &self,
        attempt: &ProjectionAttempt,
        context: &ParseContext,
        job: &JobControl,
        head: crate::archive::RevisionInput<'_>,
        measured_frame: Option<u64>,
    ) -> Result<crate::archive::projection::ReaderStage> {
        use crate::archive::projection::ReaderStage;
        match self.stage_reader_at_head(attempt, context, job, head, measured_frame) {
            Ok(()) => Ok(ReaderStage::Ready),
            Err(error) if can_defer_reader_work(&error) => {
                eprintln!(
                    "Conversation reader build deferred for source {}: {error}",
                    attempt.source_id
                );
                Ok(ReaderStage::AwaitingRebuild)
            }
            Err(error) => Err(error),
        }
    }
    /// Builds a private source version. A replacement parser or a newer raw head can still veto publication.
    pub fn stage_reader(
        &self,
        attempt: &ProjectionAttempt,
        context: &ParseContext,
        job: &JobControl,
    ) -> Result<()> {
        self.stage_reader_at_head(attempt, context, job, attempt.revision_id.into(), None)
    }

    /// An offline rebuild can interpret the last published revision while
    /// pinning the independently recorded, possibly newer raw head.
    pub(crate) fn stage_reader_at_head(
        &self,
        attempt: &ProjectionAttempt,
        context: &ParseContext,
        job: &JobControl,
        head: crate::archive::RevisionInput<'_>,
        measured_frame: Option<u64>,
    ) -> Result<()> {
        let _lease = self.jobs.track(&job.cancel)?;
        let expected_head = head.id;
        let revision = head.for_revision(attempt.revision_id).revision(self)?;
        let source = head.source(self, &attempt.source_id)?;
        if revision.source_id != source.id || source.latest_revision_id != Some(expected_head) {
            return Err(Error::StaleCursor);
        }
        let record_limit = context.max_record_bytes as i64;
        let decoded_limit = job.max_decoded_bytes.min(i64::MAX as u64) as i64;
        // Low-level producers may have staged this version before the scan
        // slot became busy. Publishing a ready version needs no decoder.
        if head.committed.is_none() {
            let probe = attempt.clone();
            let digest = revision.digest.clone();
            let ready=self.store.read(DB,move|tx| {
                require_work(tx,&probe)?;
                tx.query_one("SELECT EXISTS(SELECT 1 FROM ah_reader_version WHERE attempt=?1 AND source=?2 AND revision=?3 AND digest=?4 AND state='ready')",
                    params![probe.id,probe.source_id,probe.revision_id,digest],|r|Ok(r.get::<i64>(0)?!=0))
            })?;
            if ready {
                return Ok(());
            }
        }
        let _guard = self.jobs.enter_scan(&job.cancel)?;
        let parser = attempt.clone();
        let token = self.store.write(DB, Priority::Batch, move |tx| {
            require_work(tx, &parser)?;
            let prior = tx
                .query_one(
                    "SELECT state FROM ah_reader_version WHERE attempt=?1 AND source=?2 AND revision=?3 AND digest=?4 AND state!='retired'",
                    params![parser.id,parser.source_id.clone(),revision.id,revision.digest.clone()],
                    |r| Ok(r.get::<String>(0)?),
                )
                .optional()?;
            if prior.as_deref() == Some("ready") {
                return Ok(None);
            }
            if prior.is_some() {
                return Err(crate::query::operation(Error::SourceChanged(
                    "reader build already in progress".into(),
                )));
            }
            let token=create_version(tx,&parser,&revision,record_limit,decoded_limit)?;
            Ok(Some(token))
        })?;
        let Some(token) = token else { return Ok(()) };
        let built = match self.build_reader_pages(
            &token,
            &attempt.source_id,
            &attempt.parser_version,
            context,
            job,
            measured_frame,
            head.for_revision(attempt.revision_id),
        ) {
            Ok(built) => built,
            Err(error) => {
                self.store.write(DB, Priority::Batch, move |tx| {
                    tx.execute("UPDATE ah_reader_version SET state='retired' WHERE token=?1 AND state='staging'", [token])?;
                    Ok(())
                })?;
                return Err(error);
            }
        };
        self.store.write(DB, Priority::Batch, move |tx| built.ready(tx, &token))?;
        Ok(())
    }
    fn build_reader_pages(
        &self,
        owner: &str,
        source_id: &str,
        parser_version: &str,
        context: &ParseContext,
        job: &JobControl,
        measured_frame: Option<u64>,
        evidence: crate::archive::RevisionInput<'_>,
    ) -> Result<BuiltPages> {
        // Detached builders bind their encoded pages to the allocated token only at insert.
        let source = evidence.source(self, source_id)?;
        let active_id = if RecordContext::new(source.harness.parse()?).unordered_nodes() {
            self.load_versioned_parse_report(evidence.id, parser_version)?
                .and_then(|r| r.session)
                .and_then(|s| s.active_head)
        } else {
            None
        };
        self.assemble_pages(
            Some(owner),
            PageSource {
                source,
                active_id,
                unreadable: parser_version.starts_with("agent-history-unreadable/"),
                measured_frame,
            },
            job,
            |visit, frame, _classified| {
                self.scan_revision_with_frames(evidence, context, job, visit, frame)
            },
            || {
                Ok(self
                    .load_versioned_parse_report(evidence.id, parser_version)?
                    .and_then(|r| r.unknown_suffix))
            },
            None,
            &mut |visit| self.replay_revision(evidence, context, job, visit),
        )
    }

    pub(crate) fn capture_pages(
        &self,
        source: crate::archive::SourceInfo,
        job: &JobControl,
        budget: &crate::capture::lanes::OutputBudget,
        scan: impl FnOnce(
            &mut RecordVisitor<'_>,
            &mut dyn FnMut(TransportFrame) -> Result<()>,
            &mut dyn FnMut(crate::adapters::interpretation::RecordInterpretation) -> Result<()>,
        ) -> Result<ScanReport>,
    ) -> Result<BuiltPages> {
        self.assemble_pages(
            None,
            PageSource { source, active_id: None, unreadable: false, measured_frame: None },
            job,
            scan,
            || Ok(None),
            Some(budget),
            &mut crate::adapters::interpretation::no_replay,
        )
    }

    fn assemble_pages(
        &self,
        owner: Option<&str>,
        input: PageSource,
        job: &JobControl,
        scan: impl FnOnce(
            &mut RecordVisitor<'_>,
            &mut dyn FnMut(TransportFrame) -> Result<()>,
            &mut dyn FnMut(crate::adapters::interpretation::RecordInterpretation) -> Result<()>,
        ) -> Result<ScanReport>,
        suffix: impl FnOnce() -> Result<Option<crate::adapters::interpretation::UnknownSuffix>>,
        budget: Option<&crate::capture::lanes::OutputBudget>,
        replay: &mut crate::adapters::interpretation::Replay<'_>,
    ) -> Result<BuiltPages> {
        let PageSource { source, active_id, unreadable, measured_frame } = input;
        let shared = budget.is_some();
        let token = owner.unwrap_or_default();
        let batch = if let Some(budget) = budget {
            pages::PageBatch::for_capture(budget)
        } else {
            pages::PageBatch::default()
        };
        let mut outline = batch.buffer(OUTLINE, pages::META_BYTES);
        let mut visibility = visible::Builder::new(&batch);
        let mut lookup = if let Some(budget) = budget {
            super::lookup::SortedRuns::for_capture(budget)
        } else {
            super::lookup::SortedRuns::default()
        };
        let mut count = 0;
        let mut decoded_end = 0;
        let mut compressed = false;
        let mut last_frame_end = 0;
        let mut max_frame = 0;
        let mut format_version = None;
        let mut tree = false;
        let mut unique_ids = false;
        let mut active_ordinal = None;
        let mut last_entry = None;
        let mut last_visible_orphan = None;
        let mut header = None;
        let mut first_object = true;
        let mut previous = None;
        let mut run_start = 0;
        let mut authored = authored::Builder::new(
            source,
            measured_frame.is_none_or(|n| n > REPLAY_LIMIT),
            &batch,
        )?;
        let mut complete = true;
        if !unreadable {
            let mut frames = batch.buffer(FRAMES, pages::META_BYTES);
            #[cfg(test)]
            let scan_start = std::time::Instant::now();
            let shared_authored = std::cell::RefCell::new(&mut authored);
            let result = scan(
                &mut |locator, ctx, value| {
                    let mut authored = shared_authored.borrow_mut();
                    decoded_end = locator.start.0 + locator.length;
                    compressed = locator.frame.is_some();
                    if first_object && value.is_some() {
                        if matches!(ctx, RecordContext::Pi { version: Some(_), .. })
                            && value.is_some_and(|v| v["type"] == "session")
                        {
                            header = Some(locator.ordinal.0);
                        }
                        first_object = false;
                        format_version = match ctx {
                            RecordContext::Pi { version, .. }
                            | RecordContext::Deepseek { version } => version.map(|v| v.to_string()),
                            _ => None,
                        };
                    }
                    tree = ctx.branch_tree();
                    unique_ids = ctx.unordered_nodes();
                    let event =
                        value.map(|v| ctx.interpret(locator.ordinal, v.clone())).transpose()?;
                    let entry = Entry::from_record(
                        locator.clone(),
                        ctx,
                        authored.sqlite_transcript,
                        value,
                        event.as_ref(),
                        &mut previous,
                        &mut run_start,
                    );
                    authored.record(
                        self,
                        token,
                        locator,
                        ctx,
                        value,
                        event,
                        (!shared).then_some(&mut *replay),
                    )?;
                    let n = entry.locator.ordinal.0;
                    if tree && entry.id.is_none() && entry.visible {
                        last_visible_orphan = Some(n);
                    }
                    if tree && value.is_some() && Some(n) != header {
                        last_entry = Some(n);
                    }
                    if active_id.is_some() && entry.id == active_id {
                        active_ordinal = Some(n);
                    }
                    if owner.is_none() && tree {
                        return Err(Error::LimitExceeded("private transcript records".into()));
                    }
                    if let Some(id) = &entry.id {
                        lookup.push(self, token, id, n * 2 + 1)?
                    }
                    if tree && let Some(parent) = &entry.parent {
                        lookup.push(self, token, parent, n * 2)?
                    }
                    visibility.add(self, token, &entry)?;
                    outline.push(self, token, &entry)
                },
                &mut |frame| {
                    last_frame_end = frame.decoded_end.0;
                    max_frame = max_frame.max(frame.decoded_end.0 - frame.start.decoded.0);
                    frames.push(self, token, &frame)
                },
                &mut |row| {
                    let mut authored = shared_authored.borrow_mut();
                    authored.settle_classified(row)?;
                    authored.write_ready(self, token)
                },
            );
            frames.flush(self, token)?;
            match result {
                Ok(report) => {
                    #[cfg(test)]
                    super::measure::measured_scan(&report, scan_start.elapsed());
                    count = report.physical_records;
                    max_frame = report.max_frame_bytes;
                }
                Err(Error::LimitExceeded(_))
                    if suffix()?.is_some_and(|s| {
                        s.resource_limited
                            && s.next_ordinal == outline.len()
                            && s.decoded_offset == decoded_end
                    }) =>
                {
                    complete = false;
                    count = outline.len();
                }
                Err(Error::NativeTransport(_)) if !shared => {
                    // A damaged transport suffix can leave a proven native prefix.
                    // A budget cutoff needs the matching parser boundary checked above.
                    complete = false;
                    count = outline.len();
                }
                Err(error) => return Err(error),
            }
        }
        // A record can cross frame boundaries. Only its bytes after the last
        // closed frame belong to the unfinished frame's replay extent.
        if compressed {
            max_frame = max_frame.max(decoded_end.saturating_sub(last_frame_end));
        }
        let (blocks, visible, nonempty) = visibility.finish(self, token)?;
        outline.flush(self, token)?;

        let mut extents = Extents {
            records: count,
            visible: visible as u64,
            blocks: blocks as u64,
            nonempty: nonempty as u64,
            postings: 0,
            lookup: 0,
            directories: 0,
            ambiguous: 0,
        };
        let flat = if !tree && (shared || count <= 128) {
            lookup.flat_page(self, token, &batch, &mut extents)?
        } else {
            None
        };
        if flat.is_none() {
            let token = owner.ok_or_else(|| Error::LimitExceeded("private lookup run".into()))?;
            let owner = token.to_owned();
            self.store.write(DB, Priority::Batch, move |tx| {
            tx.execute(
                "UPDATE ah_reader_version SET rank_pages=?1,visible_total=?2,nonempty_blocks=?4,records=?5 WHERE token=?3",
                params![blocks,visible,owner,nonempty,count as i64],
            )
        })?;
            batch.flush(self, token)?;
            lookup.finish(
                self,
                token,
                job,
                tree,
                header,
                super::lookup::Tips {
                    last_entry,
                    last_visible_orphan,
                    unique_ids,
                    active: active_ordinal,
                },
            )?;
        }
        let (spans, facts, checkpoints) =
            authored.finish(self, token, complete, max_frame > REPLAY_LIMIT, count)?;
        Ok(BuiltPages {
            saved: batch.saved(),
            pending: batch.take(),
            records: count,
            max_frame,
            format_version,
            spans,
            facts,
            checkpoints,
            flat: flat.map(|duplicates| (extents, duplicates)),
        })
    }

    /// Rebuild retained source pages before serving summaries derived by an older renderer.
    pub(crate) fn upgrade_reader_versions(&self, cancel: &CancelToken) -> Result<()> {
        // Every open runs this. When no page is older, one index entry answers: the open does
        // not walk every conversation, and damage in the conversation tables is reported by
        // the read that needs them.
        let older = self.store.read(DB, |s| {
            s.query_one(
                "SELECT EXISTS(SELECT 1 FROM ah_reader_version INDEXED BY ah_reader_renderer WHERE state='published' AND renderer<?1)",
                [RENDERER],
                |r| Ok(r.get::<i64>(0)? != 0),
            )
        })?;
        if !older {
            return Ok(());
        }
        let attempts = self.store.read(DB, |s| s.query(
            "SELECT s.id,s.projection_id,s.revision_id,s.parser_version FROM ah_sessions s JOIN ah_reader_version v ON v.attempt=s.projection_id AND v.state='published' WHERE v.renderer<?1",
            [RENDERER], |r| Ok(ProjectionAttempt { source_id:r.get(0)?,id:r.get(1)?,revision_id:r.get(2)?,parser_version:r.get(3)? })))?;
        let job = JobControl { cancel: cancel.clone(), ..Default::default() };
        for attempt in attempts {
            cancel.check().map_err(|_| Error::Cancelled)?;
            match self.repair_reader_version(&attempt, &job) {
                Ok(()) => {}
                Err(Error::Cancelled | Error::Store(vault_store::Error::Cancelled { .. })) => {
                    return Err(Error::Cancelled);
                }
                Err(error) => {
                    cancel.check().map_err(|_| Error::Cancelled)?;
                    eprintln!("Deferred reader upgrade for source {}: {error}", attempt.source_id);
                }
            }
        }
        Ok(())
    }

    /// Regenerates pages for the existing interpretation, including an older retained
    /// generation. No live root, backup run, mark queue or search writer is involved.
    pub fn rebuild_reader_catalog(&self, job: &JobControl) -> Result<u64> {
        let _guard = self.jobs.enter_scan(&job.cancel)?;
        let mut conversation = String::new();
        let mut count = 0;
        loop {
            let after = conversation.clone();
            let next = self.store.read(DB, move |tx| {
                tx.query_one(
                    "SELECT conversation_id FROM ah_sessions WHERE conversation_id>?1
                     ORDER BY conversation_id LIMIT 1",
                    [after],
                    |row| Ok(row.get::<String>(0)?),
                )
                .optional()
            })?;
            let Some(id) = next else { break };
            conversation = id;
            count += self.rebuild_conversation_versions(&conversation, job)?;
            let _guard =
                self.publication_gate.lock().map_err(|_| pages::invalid("publication lock"))?;
            // A damaged dependency in another group stays parked until its turn.
            self.recover_reader_heads(&job.cancel)?;
        }
        {
            let _guard =
                self.publication_gate.lock().map_err(|_| pages::invalid("publication lock"))?;
            self.store.write(DB, Priority::Batch, |tx| {
                let inserted = tx.execute(
                    "INSERT OR IGNORE INTO ah_reader_dirty
                SELECT p.conversation,p.ticket FROM ah_reader_parked p
                UNION ALL SELECT h.conversation,lower(hex(randomblob(16))) FROM ah_reader_head h
                WHERE NOT EXISTS(SELECT 1 FROM ah_sessions s WHERE s.conversation_id=h.conversation)
                UNION ALL SELECT w.conversation,lower(hex(randomblob(16))) FROM ah_reader_serving w
                WHERE NOT EXISTS(SELECT 1 FROM ah_sessions s WHERE s.conversation_id=w.conversation)",
                    (),
                )?;
                if inserted > 0 { tx.report_reader_repair(|| Ok(true)); }
                Ok(())
            })?;
            self.recover_reader_heads(&job.cancel)?;
            if self.store.read(DB, |tx| {
                tx.query_one("SELECT EXISTS(SELECT 1 FROM ah_reader_parked)", (), |r| {
                    Ok(r.get::<i64>(0)? != 0)
                })
            })? {
                return Err(Error::ReaderRebuildRequired);
            }
        }
        // A repair can replace a summary without changing a native projection. Publish its
        // queued title and card before collecting the superseded presentation.
        self.synchronize_search_with_cancel(&|| job.cancel.check().is_err())?;
        self.collect_reader_garbage(&job.cancel)?;
        Ok(count)
    }

    pub(super) fn rebuild_conversation_versions(
        &self,
        conversation: &str,
        job: &JobControl,
    ) -> Result<u64> {
        let mut count = 0;
        let mut after = String::new();
        loop {
            job.cancel.check().map_err(|_| Error::Cancelled)?;
            let (id, key) = (conversation.to_owned(), after.clone());
            let batch = self.store.read(DB, move |tx| {
                tx.query(crate::read_model::pinned::SESSION_PAGE, params![id, key], |row| {
                    Ok(ProjectionAttempt {
                        source_id: row.get(0)?,
                        id: row.get(1)?,
                        revision_id: row.get(2)?,
                        parser_version: row.get(3)?,
                    })
                })
            })?;
            if batch.is_empty() {
                break;
            }
            for attempt in batch {
                after.clone_from(&attempt.source_id);
                self.repair_reader_version(&attempt, job)?;
                count += 1;
            }
        }
        Ok(count)
    }

    fn repair_reader_version(&self, attempt: &ProjectionAttempt, job: &JobControl) -> Result<()> {
        let result = self.replace_reader_version(attempt, job);
        if result.is_err() {
            // Only the active repair can own a private version of this parser attempt.
            let id = attempt.id;
            self.store.write(DB, Priority::Batch, move |tx| tx.execute(
                "UPDATE ah_reader_version SET state='retired' WHERE attempt=?1 AND state='repairing'", [id]))?;
            self.jobs.request_collection();
        }
        result
    }

    fn replace_reader_version(&self, attempt: &ProjectionAttempt, job: &JobControl) -> Result<()> {
        let info = self.revision(attempt.revision_id)?;
        if info.source_id != attempt.source_id || !info.bytes_retained {
            return Err(Error::StaleCursor);
        }
        let expected_digest = info.digest.clone();
        let expected_head = self.source(&attempt.source_id)?.latest_revision_id;
        let mut context = ParseContext::default();
        let mut job = job.clone();
        for option in attempt.parser_version.split(':') {
            if let Some(size) = option.strip_prefix("record=") {
                context.max_record_bytes = size.parse().map_err(pages::invalid)?;
            }
            if let Some(size) = option.strip_prefix("decoded=") {
                job.max_decoded_bytes =
                    job.max_decoded_bytes.min(size.parse().map_err(pages::invalid)?);
            }
        }
        let record_limit = context.max_record_bytes as i64;
        let decoded_limit = job.max_decoded_bytes.min(i64::MAX as u64) as i64;
        let snapshot = attempt.clone();
        let token = self.store.write(DB, Priority::Batch, move |tx| {
            tx.execute("UPDATE ah_reader_version SET state='retired' WHERE attempt=?1 AND state='repairing'", [snapshot.id])?;
            let token: String = tx.query_one("SELECT lower(hex(randomblob(16)))", (), |r| Ok(r.get(0)?))?;
            tx.execute(
                "INSERT INTO ah_reader_version(token,attempt,source,revision,digest,byte_len,codec,renderer,records,selective,state,record_limit,decoded_limit,max_frame,format_version)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,0,0,'repairing',?9,?10,0,NULL)",
                params![token.clone(), snapshot.id, snapshot.source_id, info.id, info.digest, info.byte_len as i64, CODEC, RENDERER, record_limit, decoded_limit],
            )?;
            require_staging(tx, &token)?;
            Ok(token)
        })?;
        let built = self.build_reader_pages(
            &token,
            &attempt.source_id,
            &attempt.parser_version,
            &context,
            &job,
            None,
            attempt.revision_id.into(),
        )?;
        let attempt_id = attempt.id;
        let staged = token.clone();
        let prior_source = attempt.source_id.clone();
        let previous=self.store.write(DB,Priority::Batch,move|tx|{
            let (records,max_frame,format_version)=(built.records,built.max_frame,built.format_version.clone());
            built.insert(tx,&staged)?;
            tx.execute(
                "UPDATE ah_reader_version SET records=?2,selective=?3,max_frame=?4,format_version=?5 WHERE token=?1",
                params![staged,records as i64,i64::from(max_frame>REPLAY_LIMIT),max_frame as i64,format_version]
            )?;
            serving_version(tx,&prior_source,attempt_id)
        })?;
        let healthy = if let Some((old, _, 1)) = &previous {
            match self.same_reader_pages(old, &token, &job) {
                Ok(equal) => equal,
                Err(error) if local_reader_damage(&error) => false,
                Err(error) => return Err(error),
            }
        } else {
            false
        };
        let _lock = self.publication_gate.lock().map_err(|_| pages::invalid("publication lock"))?;
        let info = self.revision(attempt.revision_id)?;
        if !info.bytes_retained
            || info.digest != expected_digest
            || self.source(&attempt.source_id)?.latest_revision_id != expected_head
        {
            return Err(Error::StaleCursor);
        }
        let source = attempt.source_id.clone();
        self.store.write(DB,Priority::Batch,move|tx|{
            require_staging(tx,&token)?;
            if serving_version(tx,&source,attempt_id)?!=previous{return Err(crate::query::operation(Error::StaleCursor))}
            // A damaged attempt/source column can strand an extra published row. Retire only
            // versions no live legacy projection owns; unrelated valid sources keep their owner.
            tx.execute("UPDATE ah_reader_version SET state='retired' WHERE state='published' AND
                (attempt=?1 OR source=?2) AND NOT EXISTS(SELECT 1 FROM ah_sessions s
                WHERE s.projection_id=ah_reader_version.attempt AND s.id=ah_reader_version.source)",
                params![attempt_id,source.as_str()])?;
            if healthy{
                tx.execute("UPDATE ah_reader_version SET state='retired' WHERE token=?1",[token])?;
            }else{
                tx.execute("UPDATE ah_reader_version SET state='retired' WHERE source=?1 AND attempt=?2 AND state='published'",params![source.as_str(),attempt_id])?;
                let generation=previous.map_or(0,|(_,old,_)|old.checked_add(1).filter(|n|*n>0).unwrap_or(1));
                tx.execute("UPDATE ah_reader_version SET state='published',repair_generation=?2 WHERE token=?1",params![token.clone(),generation])?;
                manifest::sign_version(tx,&token)?;
            }
            refresh(tx,&source,None)
        })?;
        Ok(())
    }
}

/// Record the owner and multiplicity together. Ambiguous or malformed old metadata
/// needs replacement; only an unchanged unique serving version can be reused.
fn serving_version(
    tx: &Session<'_>,
    source: &str,
    attempt: i64,
) -> vault_store::Result<Option<(String, i64, i64)>> {
    tx.query_one("SELECT min(CAST(token AS TEXT)),max(CAST(repair_generation AS INTEGER)),count(*)
        FROM ah_reader_version WHERE attempt=?1 AND source=?2 AND state='published' HAVING count(*)>0",
        params![attempt,source],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()
}
