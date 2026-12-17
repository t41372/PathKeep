//! Resolve Codex media under the selected grants while the source is in its lane.
//! Admission still checks the file witnesses and the current archive roles.
use super::{
    BackupOptions,
    files::FileSnapshot,
    lanes::OutputBudget,
    preparation::{self, PlannedFile, PreparedSlices, Work},
    references,
};
use crate::archive::{BatchFile, NativeBytes, NativeEvidence, SliceCodec};
use crate::{Archive, Artifact, Error, Reference, Result, SourceRoot};

pub(super) struct DamagedTarget {
    pub reference: Reference,
    pub id: String,
    pub chunks: Vec<String>,
}

pub(super) struct Plan {
    pub key: String,
    pub reason: Option<String>,
    pub local: Option<Local>,
}

pub(super) struct Local {
    pub root: SourceRoot,
    pub file: Artifact,
    pub source: String,
    pub snapshot: FileSnapshot,
    pub slices: PreparedSlices,
}

impl Local {
    pub fn bytes(&self) -> usize {
        match &self.slices {
            PreparedSlices::Buffered(parts) => parts.items.iter().map(|p| p.bytes()).sum(),
            PreparedSlices::Staged(chunks) => chunks.pending_bytes(),
        }
    }

    pub fn into_file(self) -> Result<BatchFile> {
        let codec = SliceCodec::for_path(&self.file.relative_path);
        let chunks = self.slices.into_chunks(&self.source, codec);
        Ok(BatchFile {
            new_reservation: false,
            source: crate::archive::descriptor(&self.source, &self.root, &self.file)?,
            previous: None,
            prepare_head: false,
            launch: None,
            references: vec![],
            bytes: Some(NativeBytes {
                chunks,
                digest: self.snapshot.digest,
                length: self.snapshot.byte_len,
            }),
            evidence: NativeEvidence { prefix: None, report: None, facts: self.snapshot.facts },
        })
    }
}

pub(super) fn prepare(
    stages: &preparation::Stages,
    archive: &Archive,
    source: &SourceRoot,
    roots: &[SourceRoot],
    refs: &[Reference],
    options: &BackupOptions,
    budget: &OutputBudget,
    stop: &vault_store::CancelToken,
) -> Result<Option<Vec<Plan>>> {
    let mut plans = Vec::new();
    for reference in refs.iter().filter(|r| r.kind != "lineage") {
        super::check_cancel(options)?;
        let mut plan =
            Plan { key: crate::archive::reference_key(reference)?, reason: None, local: None };
        if reference.kind == "remote" {
            plan.reason = Some("remote".into());
        } else {
            match references::resolve(source, roots, reference)? {
                references::Resolution::Inline => {}
                references::Resolution::Unresolved(issue) => plan.reason = issue.detail,
                references::Resolution::Local { source: root, artifact: file } => {
                    let id = super::source_identity(&root, &file)?;
                    let planned = PlannedFile {
                        id: Some(id.clone()),
                        artifact: file,
                        work: Work::Native(None),
                        prior_facts: None,
                    };
                    let native = match preparation::prepare(
                        stages, archive, &root, &planned, options, stop, None, budget,
                    ) {
                        Ok(native) => native,
                        Err(
                            Error::LimitExceeded(_)
                            | Error::InvalidInput(_)
                            | Error::SourceChanged(_)
                            | Error::Io(_),
                        ) => return Ok(None),
                        Err(error) => return Err(error),
                    };
                    plan.local = Some(Local {
                        source: id,
                        root,
                        file: planned.artifact,
                        snapshot: native.snapshot,
                        slices: native.payloads.expect("prepared reference slices"),
                    });
                }
            }
        }
        plans.push(plan);
    }
    Ok(Some(plans))
}

/// Prepare attachment chips on the same lane as their physical records. If an
/// earlier retained binding changes an outcome, publication uses the saved pages.
pub(super) fn reduce(
    scan: &mut super::projection::Scan,
    root: &SourceRoot,
    source: &str,
    options: &BackupOptions,
    budget: &OutputBudget,
) -> Result<()> {
    let (Some(plans), Some(key), Some(metadata), Some(pages)) =
        (&scan.references, &scan.key, &scan.report.session, &mut scan.pages)
    else {
        return Ok(());
    };
    if key.relation.base_native_id.is_some()
        || key.relation.forked_from_native_id.is_some()
        || key.relation.fork_path.is_some()
    {
        return Ok(());
    }
    let Some(rows) = pages.summary_rows() else {
        return Ok(());
    };
    let reasons: std::collections::HashMap<_, _> =
        plans.iter().map(|r| (r.key.as_str(), &r.reason)).collect();
    let mut display = std::collections::BTreeMap::new();
    for (ordinal, refs) in &scan.occurrences {
        let rows = crate::archive::Occurrence::at(*ordinal, refs.clone())?;
        display.insert(
            *ordinal,
            rows.iter()
                .map(|r| r.for_display(reasons.get(r.key()).and_then(|reason| (*reason).clone())))
                .collect(),
        );
    }
    match crate::chats::NativeSummary::prepare(
        root.harness,
        source,
        metadata,
        key,
        rows.with_references(display),
        scan.gaps.as_ref().map_or(0, |g| g.unread_objects()),
        &options.cancel,
    ) {
        Ok(summary) => {
            budget.charge(summary.bytes())?;
            scan.summary = Some(summary);
        }
        Err(Error::Unsupported(_) | Error::LimitExceeded(_)) => {}
        Err(error) => return Err(error),
    }
    Ok(())
}

pub(super) fn issues(receipt: &crate::archive::ReferenceReceipt, out: &mut Vec<crate::Diagnostic>) {
    for (_, reason) in &receipt.outcomes {
        if let Some(reason) = reason {
            super::reference_capture::attachment_issue(out, reason);
        }
    }
}

pub(super) fn account(
    report: &mut super::BackupReport,
    options: &BackupOptions,
    receipt: &crate::archive::ReferenceReceipt,
) {
    for (info, unchanged, harness) in &receipt.targets {
        let mut capture = super::writer::Captured::unchanged(info.id, info.byte_len);
        capture.unchanged = *unchanged;
        capture.evidence_notified = true;
        report.record_saved(options, *harness, &info.source_id, &capture);
        report.record_group(info.byte_len, *unchanged, false);
    }
}
