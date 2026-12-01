//! Responsibilities: rebuild one interpretation exclusively from retained archive evidence.
//! Not responsible for: source discovery, filesystem reference resolution or native restore.
//! Reparse creates a new projection generation; it never changes a raw revision.

use super::{BackupOptions, BackupProgress, BackupReport, check_cancel, projection};
use crate::{
    Archive, Artifact, ArtifactKind, Diagnostic, Error, Harness, Reference, Result, SourceRoot,
    adapters::{adapter, common},
    archive::RevisionInfo,
};
use std::{io::Read, path::PathBuf};

impl Archive {
    /// Reinterprets the most recently retained source bytes after a parser or
    /// resource-budget change, even when the native source no longer exists.
    /// Only evidence already bound during capture can satisfy an attachment.
    pub fn reparse_source(&self, source_id: &str, options: &BackupOptions) -> Result<BackupReport> {
        let _job = self.jobs.enter(Some(&options.cancel))?;
        self.reinterpret(source_id, options, None)
    }

    // Rebuild stages a fresh reader. It has one search synchronization for the
    // complete generation and never reports a synthetic backup to the user.
    pub(super) fn reinterpret(
        &self,
        source_id: &str,
        options: &BackupOptions,
        recorded_revision: Option<i64>,
    ) -> Result<BackupReport> {
        let rebuild = recorded_revision.is_some();
        check_cancel(options)?;
        if options.max_record_bytes == 0
            || options.max_record_bytes > 64 * 1024 * 1024
            || options.max_decoded_bytes == 0
        {
            return Err(Error::InvalidInput(
                "capture byte budgets are outside supported bounds".into(),
            ));
        }
        let provenance = self.source(source_id)?;
        if provenance.kind != "transcript"
            || self.retired_fallback(&provenance)?
            || !adapter(provenance.harness.parse()?).publishes_transcript(&provenance.relative_path)
        {
            return Err(Error::Unsupported(
                "only native transcript evidence can be reparsed".into(),
            ));
        }
        let head = provenance
            .latest_revision_id
            .ok_or_else(|| Error::NotFound("retained source revision".into()))?;
        let raw = self.revision(recorded_revision.unwrap_or(head))?;
        if raw.source_id != source_id {
            return Err(Error::Integrity("published revision belongs to another source".into()));
        }
        let sqlite =
            adapter(provenance.harness.parse()?).sqlite_transcript(&provenance.relative_path);
        let expected_format =
            if sqlite.is_some() { crate::sqlite::SQLITE_EVIDENCE_FORMAT } else { "native" };
        if raw.capture_format != expected_format {
            return Err(Error::Unsupported(
                "capture format does not match the transcript adapter".into(),
            ));
        }
        let offline_options =
            if rebuild { Some(super::rebuild::budgets(self, raw.id, options)?) } else { None };
        let source = SourceRoot {
            harness: provenance.harness.parse()?,
            root: PathBuf::from(provenance.root),
        };
        // These paths are provenance only. Neither this operation nor the parser
        // checks their existence, canonicalizes them, or opens their contents.
        let artifact = Artifact {
            path: source.root.join(&provenance.relative_path),
            relative_path: provenance.relative_path,
            kind: ArtifactKind::Transcript,
            project_hint: if rebuild {
                use vault_store::{Db, OptionalRow};
                let revision = raw.id;
                self.store.read(Db::AgentHistoryEvidence,move |s| {
                    s.query_one("SELECT json_extract(report_json,'$.session.project_path') FROM ah_parse_reports WHERE revision_id=?1 ORDER BY parser_version DESC LIMIT 1",[revision],|r|Ok(r.get::<Option<String>>(0)?)).optional().map(Option::flatten)
                })?
            } else {
                None
            },
            generation: None,
            current: true,
        };
        let run_id = if rebuild {
            0
        } else {
            self.begin_identity_batch()?;
            self.start_backup_run()?
        };
        let mut report = BackupReport {
            status: "complete".into(),
            captured: 0,
            unchanged: 1,
            bytes: 0,
            run_id,
            issues: Vec::new(),
            capture_outcome: None,
            warning_sources: Default::default(),
        };
        let outcome = reparse(
            self,
            &source,
            &artifact,
            &raw,
            offline_options.as_ref().unwrap_or(options),
            &mut report,
            rebuild,
            head,
        );
        let outcome = outcome.and_then(|()| {
            if !rebuild {
                self.finish_identity_batch(
                    crate::archive::MembershipRun::Reparse(report.run_id),
                    &options.cancel,
                )?;
            }
            Ok(())
        });
        let outcome = self.finish_reader_work(outcome, options);
        if rebuild {
            return outcome.map(|()| report);
        }
        finish(self, source_id, report, outcome)
    }
}

fn reparse(
    archive: &Archive,
    source: &SourceRoot,
    artifact: &Artifact,
    raw: &RevisionInfo,
    options: &BackupOptions,
    report: &mut BackupReport,
    rebuild: bool,
    expected_head: i64,
) -> Result<()> {
    archive.set_coverage(&raw.source_id, false)?;
    let prepared = match projection::prepare(
        archive,
        source,
        artifact,
        &raw.source_id,
        raw.id.into(),
        options,
        &mut report.issues,
        projection::Mode::Reparse(expected_head),
    )? {
        projection::Preparation::Ready(prepared) => prepared,
        projection::Preparation::Writing => return Ok(()),
        projection::Preparation::Unreadable(parsed) => {
            let identified = super::unreadable::publish(
                archive,
                &raw.source_id,
                raw.id,
                expected_head,
                options,
                parsed.as_deref(),
            )?;
            super::unreadable::record_notes(
                &mut report.issues,
                parsed,
                &artifact.relative_path,
                identified,
            );
            let retired =
                !identified && archive.retire_unidentified_revision(&raw.source_id, raw.id)?;
            if !rebuild && (identified || retired) {
                archive.observe_membership(
                    None,
                    &raw.source_id,
                    raw.id,
                    false,
                    None,
                    &options.cancel,
                )?;
            }
            if !rebuild {
                archive.synchronize_search_with_cancel(&|| options.cancel.check().is_err())?;
            }
            return Ok(());
        }
    };
    for diagnostic in &prepared.report.diagnostics {
        if diagnostic.detail.as_deref() != Some("remote") {
            common::push_diagnostic(&mut report.issues, diagnostic.clone());
        }
    }
    let complete = prepared.report.complete;
    for reference in &prepared.report.references {
        check_cancel(options)?;
        retained_reference(
            archive,
            source.harness,
            raw.id,
            reference,
            options,
            &mut report.issues,
        )?;
    }
    if let Some(metadata) = &prepared.report.session {
        let (attempt, reader) = prepared.attempt.as_ref().ok_or_else(|| {
            Error::Integrity("forced reparse did not reserve a generation".into())
        })?;
        progress(options, "projection_staged", raw);
        check_cancel(options)?;
        archive.publish_staged(
            attempt,
            metadata,
            prepared.report.complete,
            complete,
            *reader,
            &crate::read_model::JobControl {
                cancel: options.cancel.clone(),
                max_decoded_bytes: options.max_decoded_bytes,
                ..Default::default()
            },
            expected_head.into(),
        )?;
        progress(options, "projection_published", raw);
    }
    check_cancel(options)?;
    if rebuild {
        return Ok(());
    }
    archive.observe_membership(None, &raw.source_id, raw.id, false, None, &options.cancel)?;
    archive.append_lineage_issues(&mut report.issues)?;
    archive.synchronize_search_with_cancel(&|| options.cancel.check().is_err())?;
    super::maintenance(archive, options)?;
    Ok(())
}

fn retained_reference(
    archive: &Archive,
    harness: Harness,
    parent_revision: i64,
    reference: &Reference,
    options: &BackupOptions,
    issues: &mut Vec<Diagnostic>,
) -> Result<bool> {
    if reference.kind == "lineage" && !adapter(harness).lineage_is_path() {
        return Ok(true);
    }
    if reference.kind == "attachment" && reference.target.starts_with("data:") {
        return Ok(true);
    }
    let binding = archive.bound_reference(parent_revision, reference)?;
    if let Some(retained) = &binding
        && retained.bytes_retained
    {
        let mut reader = archive.raw_reader(retained.id)?;
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            check_cancel(options)?;
            if reader.read(&mut buffer)? == 0 {
                break;
            }
        }
        archive.record_reference_outcome(parent_revision, reference, None)?;
        return Ok(true);
    }
    if reference.kind == "lineage" {
        common::push_diagnostic(
            issues,
            Diagnostic {
                code: "lineage_not_retained".into(),
                path: None,
                ordinal: None,
                detail: Some("provenance_only".into()),
            },
        );
        return Ok(true);
    }
    let reason = if binding.is_some() {
        // The binding proves authority. Only the bound revision's bytes are gone.
        "missing".to_owned()
    } else if reference.kind == "remote" {
        "remote".to_owned()
    } else {
        archive
            .reference_reason(parent_revision, reference)?
            .flatten()
            .unwrap_or_else(|| "authority_unavailable".into())
    };
    super::reference_capture::attachment_issue(issues, &reason);
    archive.record_reference_outcome(parent_revision, reference, Some(&reason))?;
    Ok(false)
}

fn progress(options: &BackupOptions, phase: &str, raw: &RevisionInfo) {
    if let Some(observer) = &options.progress {
        observer(BackupProgress {
            phase: phase.into(),
            harness: None,
            source_id: raw.source_id.clone(),
            revision_id: Some(raw.id),
            bytes: raw.byte_len,
        });
    }
}

fn finish(
    archive: &Archive,
    source_id: &str,
    mut report: BackupReport,
    outcome: Result<()>,
) -> Result<BackupReport> {
    match outcome {
        Ok(()) => {
            if !report.issues.is_empty() {
                report.status = "partial".into();
            }
            let mut saved = serde_json::to_value(&report)?;
            saved["operation"] = serde_json::json!("reparse");
            saved["source_id"] = serde_json::json!(source_id);
            archive.end_backup_run(report.run_id, &report.status, &saved)?;
            Ok(report)
        }
        Err(error) => {
            report.status =
                if matches!(error, Error::Cancelled) { "interrupted" } else { "failed" }.into();
            if let Ok(mut saved) = serde_json::to_value(&report) {
                saved["operation"] = serde_json::json!("reparse");
                saved["source_id"] = serde_json::json!(source_id);
                saved["error_code"] = serde_json::json!(error.code());
                // A second persistence failure must not replace the original error.
                let _ = archive.end_backup_run(report.run_id, &report.status, &saved);
            }
            Err(error)
        }
    }
}
