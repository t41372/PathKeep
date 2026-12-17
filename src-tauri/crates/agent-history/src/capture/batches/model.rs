//! Bind lane-prepared pages and source switches in discovery order. An election
//! needing retained bytes yields the model writer before staging that source.
use super::*;
use crate::{
    SessionMetadata,
    adapters::identity::ConversationKey,
    archive::{ProjectionAttempt, RevisionInfo, SourceInfo, projection},
    read_model::publication::BuiltPages,
};
use vault_store::{Priority, Session};

pub(super) enum ModelFile {
    Transcript(Box<Transcript>),
    Refresh { source: String, revision: i64 },
    RawOnly { id: String, sibling: Option<String>, transcript: bool, cowork: Option<String> },
}

pub(super) struct Transcript {
    pages: BuiltPages,
    occurrences: Vec<crate::archive::Occurrence>,
    metadata: SessionMetadata,
    key: ConversationKey,
    source: SourceInfo,
    revision: RevisionInfo,
    conversation: String,
    election: Option<projection::Election>,
    complete: bool,
    gaps: Option<crate::archive::parse_gaps::PreparedGaps>,
    head: Option<(crate::chats::NativeSummary, crate::read_model::publication::MemberFacts)>,
}

pub(super) enum Installed {
    Member { id: String, child: bool, attempt: i64 },
    Raw,
    Retry,
    Staged(Option<ProjectionAttempt>),
}

pub(super) fn independent(
    harness: crate::Harness,
    file: &PlannedFile,
    scan: &super::super::projection::Scan,
) -> bool {
    (scan.report.complete || !scan.report.diagnostics.is_empty())
        && scan.report.diagnostics.iter().all(crate::Diagnostic::tolerated_in_batch)
        && (scan.references.as_ref().is_some_and(|refs| !refs.is_empty())
            || scan
                .report
                .references
                .iter()
                .chain(scan.occurrences.iter().flat_map(|(_, rs)| rs))
                .all(|r| {
                    r.kind == "lineage" && !crate::adapters::adapter(harness).lineage_is_path()
                }))
        && crate::adapters::adapter(harness).publishes_transcript(&file.artifact.relative_path)
}
impl ModelFile {
    pub fn prepare(
        root: &SourceRoot,
        file: &PlannedFile,
        source: &SourceInfo,
        revision: &RevisionInfo,
        scan: Option<&mut super::super::projection::Scan>,
        facts: Option<crate::read_model::publication::MemberFacts>,
    ) -> Result<Self> {
        if matches!(file.work, super::super::preparation::Work::Refresh { .. }) {
            return Ok(Self::Refresh { source: source.id.clone(), revision: revision.id });
        }
        if let Some(scan) = scan {
            let pages = scan.pages.take().expect("transcript pages");
            let metadata = scan.report.session.clone().expect("identified transcript");
            let key = scan.key.clone().expect("prepared conversation key");
            let mut occurrences = Vec::new();
            if let Some(receipt) = &scan.receipt {
                if receipt.different_from_inspection {
                    scan.summary = None;
                }
                for (ordinal, refs) in &scan.occurrences {
                    occurrences.extend(crate::archive::Occurrence::at(*ordinal, refs.clone())?);
                }
            }
            return Ok(Self::Transcript(Box::new(Transcript {
                pages,
                occurrences,
                metadata,
                election: None,
                conversation: key.id(root.harness, &source.id),
                key,
                complete: scan.report.complete,
                gaps: scan.gaps.take(),
                head: scan.summary.take_if(|_| facts.is_some()).zip(facts),
                source: source.clone(),
                revision: revision.clone(),
            })));
        }
        let sibling =
            crate::capture::publication::subagent_transcript(root.harness, &file.artifact)
                .map(|f| crate::capture::source_identity(root, &f))
                .transpose()?;
        let cowork = (root.harness == crate::Harness::ClaudeCode
            && !file.work.retained()
            && crate::adapters::claude::cowork_descriptor(&file.artifact.relative_path))
        .then(|| format!("cowork/{}/{}", root.root.display(), file.artifact.relative_path));
        Ok(Self::RawOnly {
            id: source.id.clone(),
            sibling,
            transcript: source.kind == "transcript",
            cowork,
        })
    }

    fn install(
        self,
        tx: &Session<'_>,
        parser: &str,
        record: i64,
        decoded: i64,
        heads: &mut Vec<crate::read_model::publication::NativeHead>,
    ) -> vault_store::Result<Installed> {
        match self {
            Self::Transcript(file) => {
                let Transcript {
                    pages,
                    occurrences,
                    metadata,
                    key,
                    source,
                    revision,
                    complete,
                    gaps,
                    head,
                    election,
                    ..
                } = *file;
                let attempt = pages.stage(tx, &revision, parser, record, decoded)?;
                if let (Some(token), Some(gaps)) = (&attempt, gaps) {
                    gaps.install(tx, token)?;
                }
                if let Some(token) = &attempt {
                    let switch = projection::SourceSwitch::new(
                        token.clone(),
                        source,
                        metadata,
                        key,
                        projection::ReaderStage::Ready,
                        complete,
                        complete,
                    )
                    .map_err(crate::query::operation)?;
                    let media = !occurrences.is_empty();
                    if media {
                        crate::archive::Occurrence::install(tx, token.id, occurrences)?;
                    }
                    if let Some((id, child)) = switch.install_group(tx, election, true)?.current {
                        if let Some((summary, facts)) = head {
                            heads.push(crate::read_model::publication::NativeHead {
                                attempt: token.id,
                                id: id.clone(),
                                revision: revision.id,
                                summary,
                                facts,
                            });
                        }
                        return Ok(Installed::Member { id, child, attempt: token.id });
                    }
                    if media {
                        tx.execute(
                            "DELETE FROM ah_event_references WHERE projection_id=?1",
                            [token.id],
                        )?;
                    }
                }
                Ok(Installed::Staged(attempt))
            }
            Self::Refresh { source, revision } => {
                use vault_store::OptionalRow;
                let current = tx.query_one("SELECT conversation_id,parent_session_id IS NOT NULL OR parent_path IS NOT NULL,projection_id
                    FROM ah_sessions WHERE id=?1 AND revision_id=?2 AND parser_version=?3 AND raw_head_current=1
                    AND NOT EXISTS(SELECT 1 FROM ah_projection_work WHERE session_id=?1)",vault_store::params![source,revision,parser],
                    |r| Ok((r.get::<String>(0)?,r.get::<i64>(1)?!=0,r.get::<i64>(2)?))).optional()?;
                Ok(match current {
                    Some((id, child, attempt)) => Installed::Member { id, child, attempt },
                    None => Installed::Staged(None),
                })
            }
            Self::RawOnly { id, sibling, transcript, cowork } => {
                if projection::finish_raw_role(tx, &id, true, transcript, sibling)? {
                    if let Some(dependency) = cowork {
                        crate::read_model::publication::dirty_dependency(tx, &dependency)?;
                    }
                    Ok(Installed::Raw)
                } else {
                    Ok(Installed::Staged(None))
                }
            }
        }
    }
}

pub(super) fn install(
    archive: &Archive,
    parser: String,
    options: &BackupOptions,
    mut files: VecDeque<ModelFile>,
    mut media: Vec<(i64, crate::archive::ReferenceReceipt)>,
) -> Result<Vec<Installed>> {
    let record = options.max_record_bytes as i64;
    let decoded = options.max_decoded_bytes.min(i64::MAX as u64) as i64;
    let mut rollouts = Vec::new();
    for file in &files {
        if let ModelFile::Transcript(t) = file
            && t.source.harness == "codex"
        {
            rollouts.push(crate::archive::RolloutBoundary {
                source: t.source.id.clone(),
                revision: t.revision.id,
                path: t.source.relative_path.clone(),
                rollout: crate::adapters::adapter(crate::Harness::Codex)
                    .physical_source_id(&t.source.relative_path),
                relation: t.key.relation.clone(),
            });
        }
    }
    #[cfg(test)]
    let mut observe = options.before_model_group.clone();
    let mut proofs = archive.prepare_group_lineage(rollouts)?;
    let mut installed = Vec::new();
    let role = Db::AgentHistoryReadModel;
    let mut open_heads = Vec::new();
    let mut ready_heads = VecDeque::new();
    while !files.is_empty() || !ready_heads.is_empty() {
        super::super::check_cancel(options)?;
        let count = files.len();
        let control = options.cancel.clone();
        let prior = *archive.awaiting_reader_heads.lock().expect("awaiting reader heads");
        let version = parser.clone();
        let store = archive.store.clone();
        let validated = proofs.take().unwrap_or_default();
        let outcomes = std::mem::take(&mut media);
        let retry_outcomes = outcomes.clone();
        #[cfg(test)]
        let observe = observe.take();
        let result = archive.store.write(role, Priority::Batch, move |tx| {
            #[cfg(test)]
            if let (Some(observe), Some(ModelFile::Transcript(t))) = (observe, files.front()) {
                observe(t.revision.id)?;
            }
            for proof in validated {
                proof.install(tx)?;
            }
            for (revision, refs) in outcomes {
                refs.install_model(tx, revision)?;
            }
            let mut receipts = Vec::new();
            let mut compare = false;
            let mut deferred = Vec::new();
            let mut switched = None;
            let waiting = || store.metrics(role).interactive_pending != 0;
            loop {
                control.check()?;
                if !ready_heads.is_empty() {
                    let next = crate::read_model::publication::publish_native_heads(
                        tx,
                        &mut ready_heads,
                        &mut deferred,
                        waiting,
                        switched.unwrap_or(prior),
                        &control,
                    )
                    .map_err(crate::query::operation)?;
                    if let Some(next) = next {
                        switched = Some(next);
                    }
                    if waiting() {
                        break;
                    }
                }
                if let Some(ModelFile::Transcript(file)) = files.front()
                    && file.election.is_none()
                    && tx.query_one(
                        "SELECT EXISTS(SELECT 1 FROM ah_sessions WHERE conversation_id=?1 AND id<>?2)
                             OR EXISTS(SELECT 1 FROM ah_sessions WHERE id=?2 AND conversation_id<>?1)",
                        vault_store::params![file.conversation.as_str(), file.source.id.as_str()],
                        |row| Ok(row.get::<i64>(0)? != 0),
                    )?
                {
                    compare = true;
                    break;
                }
                let Some(file) = files.pop_front() else { break };
                receipts.push(file.install(
                    tx,
                    &version,
                    record,
                    decoded,
                    &mut open_heads,
                )?);
                if files.is_empty() {
                    // Eligibility was checked for the complete group. Carry a partial
                    // group's plans across priority cuts without exposing those heads.
                    ready_heads.extend(open_heads.drain(..));
                }
                if waiting() {
                    break;
                }
            }
            Ok((receipts, switched, files, open_heads, ready_heads, deferred, compare))
        });
        match result.map_err(Error::from) {
            Ok((receipts, switched, mut remaining, open, ready, deferred, compare)) => {
                if !deferred.is_empty() {
                    let mut cache = archive.run_files.lock().expect("run files");
                    for (attempt, summary) in deferred {
                        cache.keep_summary(attempt, summary);
                    }
                }
                if compare {
                    let Some(ModelFile::Transcript(t)) = remaining.front_mut() else {
                        unreachable!("comparison yielded a transcript");
                    };
                    t.election = Some(projection::Election::prepare(
                        archive,
                        &t.source,
                        &t.conversation,
                        t.revision.id,
                        &t.key,
                        &t.metadata,
                    )?);
                }
                open_heads = open;
                ready_heads = ready;
                installed.extend(receipts);
                files = remaining;
                if let Some(awaiting) = switched {
                    archive.switched(awaiting);
                }
            }
            Err(error) if crate::read_model::publication::can_defer_reader_work(&error) => {
                if !retry_outcomes.is_empty() {
                    archive.store.write(role, Priority::Batch, move |tx| {
                        for (revision, refs) in retry_outcomes {
                            refs.install_model(tx, revision)?;
                        }
                        Ok(())
                    })?;
                }
                installed.extend((0..count).map(|_| Installed::Retry));
                break;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(installed)
}
