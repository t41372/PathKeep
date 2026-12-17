//! Bind a grant-checked group to its raw revisions, model switches, then ordered
//! file receipts. Scheduling and window ownership belong to the pipeline.
use super::*;
use crate::archive::{EvidenceReceipts, NativeBytes, RevisionInfo, SourceInfo, VerifiedRevision};
use crate::capture::projection::Scan;

pub(super) struct File {
    pub(super) ordinal: usize,
    source: SourceInfo,
    scan: Option<Box<Scan>>,
    damaged_targets: Vec<crate::capture::batch_references::DamagedTarget>,
}

pub(in super::super) struct Group<B = NativeBytes>(pub(super) Vec<(File, BatchFile<B>)>);
impl<B> Group<B> {
    pub(in super::super) fn new() -> Self {
        Self(Vec::new())
    }
    pub(in super::super) fn push(
        &mut self,
        ordinal: usize,
        input: BatchFile<B>,
        scan: Option<Box<Scan>>,
    ) {
        self.0.push((
            File { ordinal, source: input.source.clone(), scan, damaged_targets: vec![] },
            input,
        ));
    }
    pub(in super::super) fn len(&self) -> usize {
        self.0.len()
    }
    pub(super) fn sources(&self) -> impl Iterator<Item = &BatchFile<B>> {
        self.0.iter().flat_map(|(_, f)| f.sources())
    }
    pub(in super::super) fn needs_seal(&self) -> bool {
        self.sources().any(|file| file.bytes.is_some())
    }
    pub(super) fn split(self) -> (Vec<File>, Vec<(usize, BatchFile<B>)>) {
        self.0
            .into_iter()
            .map(|(file, input)| {
                let i = file.ordinal;
                (file, (i, input))
            })
            .unzip()
    }
}

pub(super) struct Context<'a> {
    pub(super) dest: Destination<'a>,
    pub(super) files: &'a [PlannedFile],
    pub(super) notices: Option<&'a Notices>,
    pub(super) options: &'a BackupOptions,
    pub(super) stop: &'a vault_store::CancelToken,
    pub(super) parser: String,
    pub(super) members: EvidenceReceipts,
}

impl Context<'_> {
    pub(super) fn verify(
        &self,
        group: Group<RevisionInfo>,
    ) -> Result<(Group<VerifiedRevision>, Installed)> {
        let tickets = group.sources().filter_map(|f| f.bytes.clone()).collect();
        let mut proofs = self.dest.archive.verify_seals(tickets, self.stop, |_id, _n| {
            #[cfg(test)]
            if let Some(observe) = &self.options.readback_progress {
                observe(_id, _n);
            }
        })?;
        let mut valid = Group::new();
        let mut outputs = Vec::new();
        for (mut file, mut input) in group.0 {
            let mut targets = Vec::new();
            input.references.retain(|r| {
                if let Some(t) = &r.target
                    && let Some(info) = &t.bytes
                    && proofs.get(&info.id).is_some_and(|proof| proof.is_err())
                {
                    let chunks = proofs.remove(&info.id).unwrap().unwrap_err();
                    targets.push((r.key.clone(), t.source.id.clone(), chunks));
                    false
                } else {
                    true
                }
            });
            match input.map_payload(&mut |_, info| {
                proofs.remove(&info.id).expect("private readback result")
            }) {
                Ok(input) => {
                    if !targets.is_empty()
                        && let Some(scan) = &mut file.scan
                    {
                        // The lane reduction assumed these reference targets were saved.
                        scan.summary = None;
                    }
                    for (key, id, chunks) in targets {
                        let reference = file
                            .scan
                            .iter()
                            .flat_map(|s| &s.report.references)
                            .find(|r| crate::archive::reference_key(r).is_ok_and(|k| k == key))
                            .ok_or_else(|| {
                                Error::Integrity("missing reference for rejected target".into())
                            })?
                            .clone();
                        file.damaged_targets.push(
                            crate::capture::batch_references::DamagedTarget {
                                reference,
                                id,
                                chunks,
                            },
                        );
                    }
                    valid.0.push((file, input));
                }
                Err(chunks) => outputs.push((file.ordinal, Prepared::Damaged(chunks), None)),
            }
        }
        Ok((valid, Installed { outputs }))
    }

    pub(super) fn complete(
        &self,
        id: usize,
        group: Group<VerifiedRevision>,
        events: &Sender<Event>,
        rejected: Installed,
    ) -> Result<Committed> {
        let Destination { archive, root, .. } = self.dest;
        self.stop.check().map_err(|_| Error::Cancelled)?;
        let fence: Vec<_> = group
            .sources()
            .filter(|f| f.bytes.is_some())
            .map(|f| (f.source.id.clone(), f.source.kind == "transcript", f.previous))
            .collect();
        if !fence.is_empty() {
            let fence = archive.store.read(Db::AgentHistoryEvidence, move |tx| {
                let mut heads =
                    tx.prepare("SELECT latest_revision_id FROM ah_sources WHERE id=?1")?;
                for (id, _, expected) in &fence {
                    if heads.query_one([id.as_str()], |r| Ok(r.get::<Option<i64>>(0)?))?
                        != *expected
                    {
                        return Err(crate::query::operation(Error::SourceChanged(
                            "private seal was superseded".into(),
                        )));
                    }
                }
                Ok(fence.into_iter().map(|(id, affects, _)| (id, affects)).collect())
            })?;
            archive.fence_new_files(fence, self.stop)?;
        }
        let (files, inputs) = group.split();
        let changed: Vec<_> = inputs.iter().map(|(_, f)| f.bytes.is_some()).collect();
        let (ack, committed) = crossbeam_channel::bounded(1);
        events
            .send(Event::Complete(id, inputs, ack))
            .map_err(|_| Error::Integrity("Evidence writer disconnected".into()))?;
        let saved = committed
            .recv()
            .map_err(|_| Error::Integrity("completion receipt disconnected".into()))?;
        if let Some(notices) = self.notices {
            for (file, changed) in files.iter().zip(changed) {
                let Some(revision) = saved.revisions.get(&file.ordinal) else { continue };
                if changed {
                    notices.committed(root.harness, revision);
                }
                for (target, unchanged, harness) in
                    saved.references.get(&revision.id).into_iter().flat_map(|r| &r.targets)
                {
                    if !unchanged {
                        notices.committed(*harness, target);
                    }
                }
            }
        }
        #[cfg(test)]
        if !saved.revisions.is_empty()
            && let Some(hook) = &self.options.after_group_save
        {
            hook(saved.revisions.len());
        }
        if saved.revisions.is_empty() {
            return Err(Error::Integrity("completion returned no committed revisions".into()));
        }
        Ok(Committed { files, saved, rejected })
    }

    pub(super) fn install(&self, committed: Committed) -> Result<Installed> {
        let Destination { archive, root, root_id, .. } = self.dest;
        let Committed { files, mut saved, rejected } = committed;
        #[cfg(test)]
        if let Some(hook) = &self.options.before_group_install {
            hook(files[0].ordinal);
        }
        let mut work = Vec::with_capacity(files.len());
        let mut media = Vec::new();
        let mut completed = Vec::new();
        for mut file in files {
            let Some(revision) = saved.revisions.remove(&file.ordinal) else { continue };
            let references = saved.references.remove(&revision.id);
            if let Some(receipt) = references {
                media.push((revision.id, receipt.clone()));
                file.scan.as_mut().expect("referring transcript").receipt = Some(receipt);
            }
            work.push(model::ModelFile::prepare(
                root,
                &self.files[file.ordinal],
                &file.source,
                &revision,
                file.scan.as_deref_mut(),
                saved.facts.remove(&revision.id),
            )?);
            completed.push((file, revision));
        }
        let models =
            model::install(archive, self.parser.clone(), self.options, work.into(), media)?;
        let mut members = Vec::new();
        let mut outputs = rejected.outputs;
        outputs.reserve(completed.len());
        for ((file, info), model) in completed.into_iter().zip(models) {
            let File { ordinal, source, mut scan, damaged_targets } = file;
            let raw = matches!(model, model::Installed::Raw);
            let retry = matches!(model, model::Installed::Retry);
            let revision = info.id;
            let member_id = match model {
                model::Installed::Member { id, child, attempt } => {
                    let scan = scan.as_mut().expect("published transcript");
                    if let Some(summary) = scan.summary.take() {
                        archive.run_files.lock().expect("run files").keep_summary(attempt, summary);
                    }
                    let membership = member(root, root_id, &self.files[ordinal], id, child, scan);
                    members.push((revision, membership));
                    Some(revision)
                }
                model::Installed::Raw => None,
                model::Installed::Retry => None,
                model::Installed::Staged(attempt) => {
                    if let Some(scan) = &mut scan {
                        scan.staged = attempt;
                    }
                    None
                }
            };
            let references = scan.as_mut().and_then(|s| s.receipt.take());
            if retry {
                scan = None;
            }
            let mut captured = Box::new(writer::Captured::new_head(info, source, scan));
            captured.references = references;
            if !damaged_targets.is_empty() {
                captured.references.get_or_insert_with(Default::default);
                captured.damaged_targets = damaged_targets;
            }
            captured.evidence_notified = true;
            captured.unchanged = self.files[ordinal].work.retained();
            let prepared = if member_id.is_some() || raw {
                Prepared::Published(captured, Default::default())
            } else {
                Prepared::Committed(captured)
            };
            outputs.push((ordinal, prepared, member_id));
        }
        self.members.finish(members);
        Ok(Installed { outputs })
    }
}

pub(super) struct Committed {
    files: Vec<File>,
    saved: EvidenceBatch,
    rejected: Installed,
}

pub(super) struct Installed {
    pub(super) outputs: Vec<(usize, Prepared, Option<i64>)>,
}

fn member(
    root: &SourceRoot,
    root_id: &str,
    file: &PlannedFile,
    id: String,
    child: bool,
    scan: &crate::capture::projection::Scan,
) -> crate::archive::BatchMember {
    let mut diagnostics = scan.report.diagnostics.clone();
    if let Some(receipt) = &scan.receipt {
        crate::capture::batch_references::issues(receipt, &mut diagnostics);
    }
    diagnostics.retain(|d| !d.save_warning() && !d.omission());
    crate::archive::BatchMember {
        source: file.id.clone().expect("planned source"),
        id,
        child,
        changed: !file.work.retained(),
        notes: (!diagnostics.is_empty()).then(|| crate::archive::MemberNotes {
            tool: root.harness,
            root: root_id.to_owned(),
            path: file.artifact.relative_path.clone(),
            notes: diagnostics,
        }),
    }
}
