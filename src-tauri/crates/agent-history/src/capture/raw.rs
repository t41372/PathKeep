//! Responsibilities: account for raw captures and redact reference-only capture failures.
//! Not responsible for: reference authority or publishing parsed conversations.
use super::{BackupOptions, BackupReport, check_cancel, issue, progress, writer};
use crate::{Archive, Artifact, Error, Result, SourceRoot, adapters::common};

pub(super) fn capture_raw(
    archive: &Archive,
    source_id: &str,
    source: &SourceRoot,
    artifact: &Artifact,
    options: &BackupOptions,
    report: &mut BackupReport,
    reference: Option<&mut Option<String>>,
) -> Result<Option<writer::Captured>> {
    archive.register_source(source_id, source, artifact)?;
    archive.observe_source(report.run_id, source_id, true)?;
    archive.visit_file(report.run_id, source_id)?;
    let candidate = if reference.is_none() {
        crate::adapters::state::StateFormat::candidate(source, artifact)
    } else {
        None
    };
    match writer::capture(archive, source_id, source, artifact, options, report.run_id, candidate) {
        Ok(captured) => {
            if captured.unchanged {
                report.unchanged = report.unchanged.saturating_add(1);
            } else {
                report.captured = report.captured.saturating_add(1);
                report.bytes = report.bytes.saturating_add(captured.byte_len);
                if source.harness == crate::Harness::ClaudeCode
                    && artifact.relative_path.contains("/subagents/")
                    && let Some(stem) = artifact.relative_path.strip_suffix(".meta.json")
                {
                    // Metadata can arrive in a later backup, after the transcript was published.
                    let transcript = crate::Artifact {
                        relative_path: format!("{stem}.jsonl"),
                        ..artifact.clone()
                    };
                    let id = super::source_identity(source, &transcript)?;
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
                progress(options, source.harness, "raw_committed", source_id, &captured);
            }
            for diagnostic in &captured.diagnostics {
                common::push_diagnostic(&mut report.issues, diagnostic.clone());
            }
            if reference.is_some() {
                archive.reference_coverage_scope(source_id)?;
            }
            Ok(Some(captured))
        }
        Err(writer::CaptureFailure::Destination(error)) => Err(error),
        Err(writer::CaptureFailure::Source(error)) => {
            check_cancel(options)?;
            if matches!(error, Error::Cancelled) {
                return Err(error);
            }
            archive.set_coverage(source_id, false)?;
            if reference.is_some() {
                archive.reference_coverage_scope(source_id)?;
            }
            let transient = matches!(error, Error::SourceChanged(_));
            let code = if transient {
                "source_changed_during_capture"
            } else {
                "source_capture_unavailable"
            };
            archive.file_problem(
                report.run_id,
                source_id,
                if transient { "unstable" } else { "unavailable" },
            )?;
            if let Some(reason) = reference {
                *reason = Some(
                    match error {
                        Error::SourceChanged(_) => "changing",
                        Error::Io(error) if error.kind() == std::io::ErrorKind::NotFound => {
                            "missing"
                        }
                        _ => "authority_unavailable",
                    }
                    .into(),
                );
            } else {
                issue(&mut report.issues, code, Some(&artifact.relative_path));
            }
            Ok(None)
        }
    }
}
