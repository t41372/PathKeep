//! Responsibilities: account for raw captures and redact reference-only capture failures.
//! Not responsible for: reference authority or publishing parsed conversations.
use super::{BackupOptions, BackupReport, check_cancel, issue, progress, writer};
use crate::{Archive, Artifact, Error, Harness, Result, SourceRoot, adapters::common};

pub(super) enum Raw {
    Saved(writer::Captured),
    Changing,
    Unavailable(&'static str),
}

impl BackupReport {
    pub(super) fn record_saved(
        &mut self,
        options: &BackupOptions,
        harness: Harness,
        id: &str,
        captured: &writer::Captured,
    ) {
        if captured.unchanged {
            self.unchanged = self.unchanged.saturating_add(1);
        } else {
            self.captured = self.captured.saturating_add(1);
            self.bytes = self.bytes.saturating_add(captured.byte_len);
            progress(options, harness, "raw_committed", id, captured);
        }
        for diagnostic in &captured.diagnostics {
            common::push_diagnostic(&mut self.issues, diagnostic.clone());
        }
    }
}

pub(super) fn capture_raw(
    archive: &Archive,
    source_id: &str,
    source: &SourceRoot,
    artifact: &Artifact,
    options: &BackupOptions,
    report: &mut BackupReport,
    input: writer::Input,
    retry: bool,
) -> Result<Raw> {
    let admission = (!retry)
        .then(|| archive.register_observation(source_id, source, artifact, Some(report.run_id)))
        .transpose()?;
    let reference = matches!(input, writer::Input::Reference);
    match writer::capture(
        archive,
        source_id,
        source,
        artifact,
        options,
        report.run_id,
        input,
        admission.as_ref(),
    ) {
        Ok(mut captured) => {
            let sibling = if !captured.unchanged
                && let Some(transcript) =
                    super::publication::subagent_transcript(source.harness, artifact)
            {
                Some(super::source_identity(source, &transcript)?)
            } else {
                None
            };
            if !reference
                && matches!(
                    artifact.kind,
                    crate::ArtifactKind::Attachment | crate::ArtifactKind::Metadata
                )
                && let Some(admission) = &admission
                && admission.source.kind != "transcript"
                && !admission.has_membership
            {
                captured.raw_view_finished =
                    archive.finish_raw_only(source_id, captured.complete, sibling.clone())?;
            }
            if !captured.unchanged {
                if !captured.raw_view_finished
                    && let Some(id) = sibling
                {
                    archive.store.write(
                        vault_store::Db::AgentHistoryReadModel,
                        vault_store::Priority::Batch,
                        move |tx| crate::read_model::publication::refresh(tx, &id, None),
                    )?;
                }
                if source.harness == crate::Harness::ClaudeCode
                    && artifact
                        .relative_path
                        .rsplit('/')
                        .next()
                        .is_some_and(|s| s.starts_with("local_") && s.ends_with(".json"))
                {
                    let key =
                        format!("cowork/{}/{}", source.root.display(), artifact.relative_path);
                    archive.store.write(
                        vault_store::Db::AgentHistoryReadModel,
                        vault_store::Priority::Batch,
                        move |tx| crate::read_model::publication::dirty_dependency(tx, &key),
                    )?;
                }
            }
            report.record_saved(options, source.harness, source_id, &captured);
            if reference {
                archive.reference_coverage_scope(source_id)?;
            }
            Ok(Raw::Saved(captured))
        }
        Err(writer::CaptureFailure::Destination(error)) => Err(error),
        Err(writer::CaptureFailure::Source(error)) => {
            check_cancel(options)?;
            if matches!(error, Error::Cancelled) {
                return Err(error);
            }
            if admission.as_ref().is_some_and(|a| a.facts.is_some()) {
                let id = source_id.to_owned();
                archive.store.write(
                    vault_store::Db::AgentHistoryEvidence,
                    vault_store::Priority::Batch,
                    move |s| s.execute("DELETE FROM ah_file_facts WHERE source_id=?1", [id]),
                )?;
            }
            archive.set_coverage(source_id, false)?;
            if reference {
                archive.reference_coverage_scope(source_id)?;
            }
            if matches!(error, Error::SourceChanged(_)) {
                if retry {
                    archive.file_problem(report.run_id, source_id, "unstable")?;
                }
                return Ok(Raw::Changing);
            }
            let reason = match error {
                Error::Io(e) if e.kind() == std::io::ErrorKind::NotFound => "missing",
                _ => "authority_unavailable",
            };
            if !(reference
                && artifact.kind == crate::ArtifactKind::Attachment
                && reason == "missing")
            {
                archive.file_problem(report.run_id, source_id, "unavailable")?;
            }
            if !reference {
                issue(
                    &mut report.issues,
                    "source_capture_unavailable",
                    Some(&artifact.relative_path),
                );
            }
            Ok(Raw::Unavailable(reason))
        }
    }
}
