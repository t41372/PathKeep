//! Commit ordered directory observations, sealed raw heads, parse evidence and
//! the preceding model batch's membership on the evidence writer.
use super::{
    Archive, CaptureChunks, EvidenceReceipts, NativeEvidence, RevisionInfo, SourceInfo,
    VerifiedRevision, capture_facts, revisions, run_files, sources,
};
use crate::Result;
use vault_store::{Db, Priority, Session};

pub(crate) struct NativeBytes {
    pub digest: String,
    pub length: u64,
    pub chunks: CaptureChunks,
}
pub(crate) struct BatchFile<B = NativeBytes> {
    pub references: Vec<super::BatchReference<B>>,
    pub source: SourceInfo,
    pub new_reservation: bool,
    pub prepare_head: bool,
    pub launch: Option<Option<String>>,
    pub previous: Option<i64>,
    pub bytes: Option<B>,
    pub evidence: NativeEvidence,
}
impl<B> BatchFile<B> {
    pub(crate) fn map_payload<C, E>(
        mut self,
        convert: &mut impl FnMut(&mut Self, B) -> std::result::Result<C, E>,
    ) -> std::result::Result<BatchFile<C>, E> {
        let bytes = self.bytes.take().map(|b| convert(&mut self, b)).transpose()?;
        let references = self
            .references
            .into_iter()
            .map(|r| {
                Ok(super::BatchReference {
                    key: r.key,
                    reason: r.reason,
                    target: r.target.map(|file| file.map_payload(convert)).transpose()?,
                })
            })
            .collect::<std::result::Result<_, E>>()?;
        Ok(BatchFile {
            bytes,
            references,
            source: self.source,
            previous: self.previous,
            evidence: self.evidence,
            new_reservation: self.new_reservation,
            prepare_head: self.prepare_head,
            launch: self.launch,
        })
    }
    pub(crate) fn sources(&self) -> impl Iterator<Item = &BatchFile<B>> {
        std::iter::once(self).chain(self.references.iter().filter_map(|r| r.target.as_ref()))
    }
}

impl BatchFile<VerifiedRevision> {
    pub(super) fn install(
        &self,
        tx: &Session<'_>,
        run: i64,
        files: &std::sync::Mutex<run_files::RunFiles>,
        totals: &mut capture_facts::FileTotals,
    ) -> vault_store::Result<RevisionInfo> {
        let owner = sources::admit_batch(
            tx,
            self.source.clone(),
            run,
            self.new_reservation,
            files,
            totals,
        )?;
        let id = &owner.source.id;
        if owner.source.latest_revision_id != self.previous {
            return Err(revisions::integrity("source changed during admission"));
        }
        let Some(proof) = &self.bytes else {
            let info =
                owner.previous.ok_or_else(|| revisions::integrity("retained head disappeared"))?;
            if self.evidence.facts.is_some() {
                capture_facts::remember_facts(tx, id, info.id, self.evidence.facts.as_deref())?;
            }
            if let Some(report) = &self.evidence.report {
                report.write(tx, info.id)?;
            }
            capture_facts::file_commit(
                tx,
                run,
                id,
                info.id,
                info.byte_len,
                true,
                files.lock().expect("run files").file(run, id),
                totals,
            )?;
            return Ok(info);
        };
        let info = proof.info();
        if info.source_id != *id {
            return Err(revisions::integrity("sealed manifest belongs to another source"));
        }
        let revision = info.id;
        let prefix = match revisions::prefix_check(
            &owner.source.retention,
            owner.previous.as_ref(),
            info,
            &self.evidence,
        ) {
            revisions::Prefix::Witness(old, true) => {
                revisions::require_manifest(tx, old)?;
                true
            }
            _ => false,
        };
        let installed = revisions::install_verified(
            tx,
            proof,
            &self.evidence,
            revisions::HeadSelection { previous: self.previous, duplicate: None },
            prefix,
            None,
            Some((run, totals)),
            files,
        )?;
        if !installed.is_some_and(|(selected, expired)| {
            selected.revision_id == revision && expired.is_empty()
        }) {
            return Err(revisions::integrity("batch selected an unexpected raw revision"));
        }
        Ok(info.clone())
    }
}

#[derive(Default)]
pub(crate) struct EvidenceBatch {
    pub references: std::collections::HashMap<i64, super::ReferenceReceipt>,
    pub revisions: std::collections::HashMap<usize, RevisionInfo>,
    pub events: std::collections::HashMap<i64, super::MemberReceipt>,
    pub facts: std::collections::HashMap<i64, crate::read_model::publication::MemberFacts>,
}

#[derive(Default)]
pub(crate) struct WriteBatch {
    pub saved: EvidenceBatch,
    pub sealed: Vec<(usize, BatchFile<RevisionInfo>)>,
    pub stages: Vec<LaneStage>,
}

impl Archive {
    /// Fold only receipts already offered by the publisher. Never wait in a
    /// transaction for a verifier or a source switch. Interactive cuts acknowledge
    /// exactly the committed prefix of the shared receipt queue.
    pub(crate) fn write_capture_batch(
        &self,
        run: i64,
        inputs: Vec<(usize, BatchFile)>,
        ready: &EvidenceReceipts,
        stop: &vault_store::CancelToken,
        result: &mut WriteBatch,
    ) -> Result<()> {
        use super::capture_memberships::Receipt;
        let role = Db::AgentHistoryEvidence;
        let mut inputs = std::collections::VecDeque::from(inputs);
        while !inputs.is_empty() || !ready.is_empty() {
            let claims = ready.claim();
            let files = self.run_files.clone();
            let store = self.store.clone();
            let stop = stop.clone();
            let (part, rest, recorded, delta, launches) =
                self.store.write(role, Priority::Batch, move |tx| {
                    let mut sources = Vec::new();
                    for claim in &claims {
                        match claim {
                            Receipt::Member(_, m) => sources.push(m.source.as_str()),
                            Receipt::Complete(_, file) => {
                                sources.extend(file.sources().map(|f| f.source.id.as_str()))
                            }
                        }
                    }
                    let accounting = std::sync::Mutex::new(
                        files.lock().expect("run files").transaction(run, sources.into_iter()),
                    );
                    let mut part = WriteBatch::default();
                    let mut totals = std::collections::BTreeMap::new();
                    let mut launches = std::collections::HashMap::new();
                    let mut descriptors = Vec::new();
                    let claimed = claims.len();
                    let mut recorded = 0;
                    for claim in claims {
                        match claim {
                            Receipt::Member(revision, m) => {
                                part.saved
                                    .events
                                    .insert(revision, m.record(tx, run, revision, &accounting)?);
                            }
                            Receipt::Complete(ordinal, file) => {
                                let scope = (file.source.harness.clone(), file.source.root.clone());
                                let bucket = totals.entry(scope).or_insert_with(|| {
                                    capture_facts::FileTotals::Group(Default::default())
                                });
                                let info = file.install(tx, run, &accounting, bucket)?;
                                if !file.references.is_empty() {
                                    let mut receipt = super::ReferenceReceipt::default();
                                    for reference in &file.references {
                                        reference.install(
                                            tx,
                                            run,
                                            info.id,
                                            &accounting,
                                            &mut totals,
                                            &mut receipt,
                                        )?;
                                    }
                                    part.saved.references.insert(info.id, receipt);
                                }
                                if let Some(call) = &file.launch {
                                    launches.insert(info.id, call.clone());
                                }
                                if file.prepare_head {
                                    descriptors.push((ordinal, file));
                                }
                                part.saved.revisions.insert(ordinal, info);
                            }
                        }
                        recorded += 1;
                        if store.metrics(role).interactive_pending != 0 {
                            break;
                        }
                    }
                    if stop.check().is_err() {
                        inputs.clear();
                    }
                    while recorded == claimed
                        && let Some((ordinal, file)) = inputs.pop_front()
                    {
                        let sealed = file.map_payload(&mut |file, bytes| {
                            let source = &file.source;
                            let reserved = bytes.chunks.reserved_source
                                || super::sources::reserve_private(tx, source)? != 0;
                            file.new_reservation = reserved;
                            let info = bytes.chunks.seal_in(tx, bytes.digest, bytes.length)?;
                            if info.source_id != source.id {
                                return Err(revisions::integrity(
                                    "sealed manifest belongs to another source",
                                ));
                            }
                            part.stages.push(LaneStage {
                                source: source.id.clone(),
                                reserved,
                                revision: Some(info.id),
                            });
                            Ok(info)
                        })?;
                        part.sealed.push((ordinal, sealed));
                        if stop.check().is_err() || store.metrics(role).interactive_pending != 0 {
                            break;
                        }
                    }
                    for (scope, delta) in totals {
                        delta.flush(tx, run, scope)?;
                    }
                    let cache = files.lock().expect("run files");
                    for (ordinal, file) in descriptors {
                        let info = &part.saved.revisions[&ordinal];
                        if let Some(facts) = crate::read_model::publication::MemberFacts::captured(
                            tx,
                            &file.source,
                            info,
                            |r| launches.get(&r).or_else(|| cache.launch_calls.get(&r)).cloned(),
                        )? {
                            part.saved.facts.insert(info.id, facts);
                        }
                    }
                    Ok((
                        part,
                        inputs,
                        recorded,
                        accounting.into_inner().expect("transaction accounting"),
                        launches,
                    ))
                })?;
            ready.acknowledge(recorded);
            let mut cache = self.run_files.lock().expect("run files");
            cache.committed(delta);
            cache.launch_calls.extend(launches);
            result.sealed.extend(part.sealed);
            result.stages.extend(part.stages);
            result.saved.revisions.extend(part.saved.revisions);
            result.saved.references.extend(part.saved.references);
            result.saved.facts.extend(part.saved.facts);
            result.saved.events.extend(part.saved.events);
            inputs = rest;
        }
        Ok(())
    }
}

pub(crate) struct LaneStage {
    pub source: String,
    pub reserved: bool,
    pub revision: Option<i64>,
}

/// Reclaim only a lane's private allocation after the consumer and all lanes have exited.
/// A completed revision or an admitted source may already be visible to other callers.
impl Archive {
    pub(crate) fn discard_lane_stages(&self, stages: Vec<LaneStage>) -> Result<()> {
        if stages.is_empty() {
            return Ok(());
        }
        self.store.write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
            for stage in &stages {
                let source = &stage.source;
                if let Some(id) = stage.revision && tx.query_one(
                    "SELECT EXISTS(SELECT 1 FROM ah_revisions WHERE id=?1 AND source_id=?2 AND state IN ('abandoned','staged','sealing'))",
                    vault_store::params![id, source.as_str()], |r| Ok(r.get::<i64>(0)? != 0))? {
                    super::retention::retire_manifest(tx, id)?;
                    tx.execute("DELETE FROM ah_revisions WHERE id=?1", [id])?;
                }
            }
            for stage in stages {
                if stage.reserved {
                    discard_unobserved_sources(tx, Some(&stage.source))?;
                }
            }
            Ok(())
        })?;
        Ok(())
    }
}

/// An unobserved reservation has no durable user-facing history. The same
/// predicate applies after the lane joins and when reopening after a crash.
pub(super) fn discard_unobserved_sources(
    tx: &vault_store::Session<'_>,
    source: Option<&str>,
) -> vault_store::Result<()> {
    let source_filter = if source.is_some() { "id=?1 AND " } else { "" };
    let sql = format!(
        "DELETE FROM ah_sources WHERE {source_filter}{NEVER_OBSERVED}
        AND NOT EXISTS(SELECT 1 FROM ah_revisions WHERE source_id=ah_sources.id)"
    );
    if let Some(source) = source {
        tx.execute(&sql, [source])?;
    } else {
        tx.execute(&sql, ())?;
    }
    Ok(())
}

pub(super) const NEVER_OBSERVED: &str =
    "ah_sources.latest_revision_id IS NULL AND ah_sources.last_seen_at IS NULL
    AND NOT EXISTS(SELECT 1 FROM ah_source_observations WHERE source_id=ah_sources.id)";
