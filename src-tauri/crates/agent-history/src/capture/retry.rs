//! Retry a moving physical file once at the end of its root, including the
//! references waiting for it. Publication and file verification stay with their owners.
use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Retries {
    pub waiting: BTreeMap<String, Retry>,
    pub finished: BTreeMap<String, Target>,
}

pub(super) struct Retry {
    pub source: SourceRoot,
    pub artifact: Artifact,
    pub kind: RetryKind,
    pub chunks: Vec<String>,
    pub bindings: Vec<Binding>,
}

pub(super) enum RetryKind {
    Reference,
    DevinMember,
    File,
    Store { store: SharedStore, earlier_copy_kept: bool },
}

pub(super) struct Binding {
    pub owner: String,
    pub owner_path: String,
    pub parent: i64,
    pub reference: crate::Reference,
}

#[derive(Clone, Copy)]
pub(super) enum Target {
    Saved(i64),
    Changing,
    Unavailable(&'static str),
}
impl From<&raw::Raw> for Target {
    fn from(raw: &raw::Raw) -> Self {
        match raw {
            raw::Raw::Saved(file) => Self::Saved(file.revision_id),
            raw::Raw::Changing => Self::Changing,
            raw::Raw::Repair(_) => Self::Unavailable("damaged"),
            raw::Raw::Unavailable(reason) => Self::Unavailable(reason),
        }
    }
}

impl Retries {
    pub fn queue(&mut self, id: String, source: &SourceRoot, file: &Artifact) -> &mut Retry {
        self.waiting.entry(id).or_insert_with(|| Retry {
            source: source.clone(),
            artifact: file.clone(),
            kind: RetryKind::Reference,
            chunks: vec![],
            bindings: Vec::new(),
        })
    }
}

impl RootCapture<'_> {
    pub(super) fn drain_retries(
        &mut self,
        discovery: &Discovery,
        pending: &publication_timer::Publisher<'_>,
    ) -> Result<()> {
        let options = self.options;
        while let Some((id, task)) = self.retries.waiting.pop_first() {
            check_cancel(options)?;
            if !discovery.still_selected() {
                break;
            }
            let harness = task.source.harness;
            if let RetryKind::Store { store, earlier_copy_kept } = task.kind {
                self.capture_store(store, &task.artifact, Some(earlier_copy_kept))?;
            } else if matches!(task.kind, RetryKind::DevinMember) {
                let mut issues = Vec::new();
                if let StoreAttempt::Changing { .. } =
                    self.capture_devin(&task.artifact, &mut issues, Some((&id, &task.chunks)))?
                {
                    self.outcome.changing = true;
                    defer_file(
                        self.archive,
                        self.report,
                        self.declaring,
                        &self.root_id,
                        &id,
                        &task.artifact,
                    )?;
                }
                self.record_issues(Some(&task.artifact.relative_path), issues)?;
            } else {
                self.retry_file(&id, task)?;
            }
            pending.finish(harness, &id);
            pending.schedule()?;
        }
        Ok(())
    }

    fn retry_file(&mut self, id: &str, task: Retry) -> Result<()> {
        let archive = self.archive;
        let options = self.options;
        let discovered = matches!(task.kind, RetryKind::File);
        let earlier = std::mem::take(&mut self.report.issues);
        let file = &task.artifact;
        let raw = if options.validate_root(&task.source.root).is_err() {
            issue(&mut self.report.issues, "root_changed", task.source.root.to_str());
            raw::Raw::Unavailable("authority_unavailable")
        } else {
            let input = if !task.chunks.is_empty() {
                writer::Input::Repair { chunks: task.chunks, reference: !discovered }
            } else if discovered {
                writer::Input::Discovered(None)
            } else {
                writer::Input::Reference
            };
            match self.capture_raw(id, &task.source, file, input, true)? {
                // A moving file may first reach stored verification on its second visit.
                raw::Raw::Repair(chunks) => self.capture_raw(
                    id,
                    &task.source,
                    file,
                    writer::Input::Repair { chunks, reference: !discovered },
                    true,
                )?,
                result => result,
            }
        };
        if !discovered
            && file.kind != ArtifactKind::Transcript
            && let raw::Raw::Saved(saved) = &raw
        {
            archive.set_coverage(id, saved.complete)?;
        }
        let target = Target::from(&raw);
        self.retries.finished.insert(id.to_owned(), target);
        if matches!(target, Target::Changing) {
            self.outcome.changing = true;
        }
        if discovered {
            match raw {
                raw::Raw::Saved(saved) => {
                    let role = archive.cowork_audit_role(&task.source, file, self.report.run_id)?;
                    if let Some(event) =
                        self.publish_artifact(&task.source, file, id, role, saved)?
                    {
                        notify_phase(options, event, Some(task.source.harness));
                    }
                }
                raw::Raw::Changing => {
                    defer_file(archive, self.report, self.declaring, &self.root_id, id, file)?;
                }
                raw::Raw::Unavailable(_) => {}
                raw::Raw::Repair(_) => unreachable!("readback retries are bounded"),
            }
        }
        let mut raw_issues = std::mem::replace(&mut self.report.issues, earlier);
        if discovered {
            self.record_issues(Some(&file.relative_path), std::mem::take(&mut raw_issues))?;
        }
        for binding in task.bindings {
            let earlier = std::mem::replace(&mut self.report.issues, raw_issues.clone());
            let changed =
                self.finish_reference(self.declaring, binding.parent, &binding.reference, target)?;
            let issues = std::mem::replace(&mut self.report.issues, earlier);
            self.record_issues(Some(&binding.owner_path), issues)?;
            if changed && let Some(projection) = archive.current_projection_id(&binding.owner)? {
                archive.refresh_attachment_counter(&binding.owner, projection)?;
            }
        }
        Ok(())
    }
}

pub(super) fn defer_file(
    archive: &Archive,
    report: &mut BackupReport,
    source: &SourceRoot,
    root: &str,
    id: &str,
    file: &Artifact,
) -> Result<()> {
    let kept = archive.latest_revision(id)?.is_some_and(|r| r.bytes_retained);
    defer(archive, report, source, root, id, "file", Some(file.relative_path.clone()), kept)
}

pub(super) fn defer(
    archive: &Archive,
    report: &mut BackupReport,
    source: &SourceRoot,
    root: &str,
    key: &str,
    subject: &'static str,
    path: Option<String>,
    kept: bool,
) -> Result<()> {
    let item = diagnostics::DeferredItem {
        code: "source_changed_during_capture",
        subject,
        path: path.clone(),
        tool: source.harness,
        root_id: root.into(),
        earlier_copy_kept: kept,
    };
    let detail = serde_json::json!({"subject":subject,"earlierCopyKept":kept});
    let issue = Diagnostic {
        omitted_warnings: Vec::new(),
        code: item.code.into(),
        path,
        ordinal: None,
        detail: Some(detail.to_string()),
    };
    let (added, _) = archive.record_capture_notes(
        report.run_id,
        root,
        source.harness,
        Some(key),
        vec![issue],
    )?;
    if added > 0 {
        report.capture_outcome.as_mut().expect("backup outcome").defer(item);
    }
    Ok(())
}
