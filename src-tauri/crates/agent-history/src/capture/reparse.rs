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

#[derive(Clone, Copy)]
pub(super) enum Mode {
    Manual,
    Maintenance,
    Rebuild { revision: i64, preserve_previous: bool },
}

pub(super) fn native_limitation(error: &Error) -> bool {
    matches!(error, Error::Unsupported(_) | Error::LimitExceeded(_) | Error::NativeTransport(_))
}

impl Archive {
    /// Reinterprets the most recently retained source bytes after a parser or
    /// resource-budget change, even when the native source no longer exists.
    /// Only evidence already bound during capture can satisfy an attachment.
    pub fn reparse_source(&self, source_id: &str, options: &BackupOptions) -> Result<BackupReport> {
        let _job = self.jobs.enter(Some(&options.cancel))?;
        self.reinterpret(source_id, options, Mode::Manual).map(|(report, _)| report)
    }

    // Rebuild stages a fresh reader. It has one search synchronization for the
    // complete generation and never reports a synthetic backup to the user.
    pub(super) fn reinterpret(
        &self,
        source_id: &str,
        options: &BackupOptions,
        mode: Mode,
    ) -> Result<(BackupReport, bool)> {
        self.reinterpret_prepared(source_id, options, mode, None)
    }

    pub(super) fn reinterpret_prepared(
        &self,
        source_id: &str,
        options: &BackupOptions,
        mode: Mode,
        prepared: Option<super::preparation::Prepared>,
    ) -> Result<(BackupReport, bool)> {
        let manual = matches!(mode, Mode::Manual);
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
        let revision = match mode {
            Mode::Rebuild { revision, .. } => revision,
            _ => head,
        };
        let raw = self.revision(revision)?;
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
            if !manual { Some(super::rebuild::budgets(self, raw.id, options)?) } else { None };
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
            project_hint: if !manual { self.retained_project_hint(raw.id)? } else { None },
            generation: None,
            current: true,
        };
        let run_id = if !manual {
            0
        } else {
            self.begin_identity_batch()?;
            self.start_backup_run()?
        };
        let mut report = BackupReport {
            status: "complete".into(),
            captured: 0,
            batch_files: 0,
            batch_bytes: 0,
            batch_transcript_bytes: 0,
            grouped_unchanged_files: 0,
            grouped_unchanged_bytes: 0,
            unchanged_bytes: 0,
            writer_windows: 0,
            writer_groups: 0,
            unchanged: 1,
            bytes: 0,
            run_id,
            issues: Vec::new(),
            capture_outcome: manual.then(Default::default),
            warning_sources: Default::default(),
        };
        let outcome = reparse(
            self,
            &source,
            &artifact,
            RetainedRevision { raw: &raw, expected_head: head, prepared },
            offline_options.as_ref().unwrap_or(options),
            &mut report,
            mode,
        );
        // After publication a stop waits until the evidence names the same conversation as the
        // reader: the two databases can't commit together, and nothing else would look again.
        // Search and cleanup after that stay stoppable.
        let settle = vault_store::CancelToken::new();
        let outcome = outcome.and_then(|observe| {
            if observe && !matches!(mode, Mode::Rebuild { .. }) {
                self.observe_membership(
                    None,
                    source_id,
                    raw.id,
                    false,
                    crate::archive::MembershipInput::Lookup(None),
                    &settle,
                )?;
            }
            if manual {
                self.finish_identity_batch(
                    crate::archive::MembershipRun::Reparse(report.run_id),
                    &settle,
                )?;
                if observe {
                    self.append_lineage_issues(&mut report.issues)?;
                }
                self.synchronize_search_with_cancel(&|| options.cancel.check().is_err())?;
                super::maintenance(self, options)?;
            }
            Ok(observe)
        });
        if matches!(mode, Mode::Maintenance) {
            return outcome.map(|observe| (report, observe));
        }
        let observed = matches!(outcome, Ok(true));
        let finished = self.finish_reader_work(outcome.map(|_| ()), options);
        if !manual {
            return finished.map(|()| (report, observed));
        }
        let finished = finished.and_then(|()| {
            let issues = std::mem::take(&mut report.issues);
            if issues.iter().any(|issue| !issue.missing_attachment()) {
                report.status = "partial".into();
            }
            super::record_diagnostics(
                self,
                &source,
                &super::plan::stored_root_identity(source.harness, &source.root)?,
                Some(&artifact.relative_path),
                &mut report,
                issues,
            )
        });
        finish(self, source_id, report, finished).map(|report| (report, observed))
    }
}

impl Archive {
    pub(super) fn retained_project_hint(&self, revision: i64) -> Result<Option<String>> {
        use vault_store::{Db, OptionalRow};
        Ok(self.store.read(Db::AgentHistoryEvidence,move |s| {
            s.query_one("SELECT json_extract(report_json,'$.session.project_path') FROM ah_parse_reports WHERE revision_id=?1 ORDER BY parser_version DESC LIMIT 1",[revision],|r|Ok(r.get::<Option<String>>(0)?)).optional().map(Option::flatten)
        })?)
    }
}

struct RetainedRevision<'a> {
    raw: &'a RevisionInfo,
    expected_head: i64,
    prepared: Option<super::preparation::Prepared>,
}

fn reparse(
    archive: &Archive,
    source: &SourceRoot,
    artifact: &Artifact,
    revision: RetainedRevision<'_>,
    options: &BackupOptions,
    report: &mut BackupReport,
    mode: Mode,
) -> Result<bool> {
    let RetainedRevision { raw, expected_head, prepared } = revision;
    archive.set_coverage(&raw.source_id, false)?;
    let preserve_previous = match mode {
        Mode::Manual => false,
        Mode::Maintenance => archive.current_projection_id(&raw.source_id)?.is_some(),
        Mode::Rebuild { preserve_previous, .. } => preserve_previous,
    };
    let (verified, parsed) = match prepared {
        Some(super::preparation::Prepared::Retained { revision, bytes, parsed })
            if raw.id == revision =>
        {
            (bytes, parsed)
        }
        _ => (None, None),
    };
    let key = parsed.as_ref().and_then(|s| s.key.clone());
    let input = crate::archive::RevisionInput {
        key: key.as_ref(),
        id: raw.id,
        verified: verified.as_deref(),
        committed: None,
    };
    let prepared = match projection::prepare(
        archive,
        source,
        artifact,
        &raw.source_id,
        input,
        options,
        &mut report.issues,
        projection::Mode::Reparse(expected_head, parsed),
    )? {
        projection::Preparation::Ready(prepared) => prepared,
        projection::Preparation::Writing | projection::Preparation::Unreadable(_)
            if preserve_previous =>
        {
            return Err(Error::Unsupported(
                "retained transcript cannot publish a replacement".into(),
            ));
        }
        projection::Preparation::Writing => return Ok(false),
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
            let published = archive.current_projection(&raw.source_id)? == Some(raw.id);
            let retired = !identified
                && published
                && archive.retire_unidentified_revision(&raw.source_id, raw.id)?;
            // The gap publisher can keep a different generation visible. Only a
            // publication of this revision or an explicit retirement changes membership.
            return Ok(retired || (identified && published));
        }
    };
    if preserve_previous
        && (prepared.report.session.as_ref().is_none_or(|s| s.native_id.is_empty())
            || prepared.report.unknown_suffix.is_some())
    {
        if let Some((attempt, _)) = &prepared.attempt {
            archive.discard_unpublished(attempt)?;
        }
        return Err(Error::Unsupported(
            "retained transcript has an unreadable identity or suffix".into(),
        ));
    }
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
        // The reader has moved. The caller records the membership before honouring a stop.
        return Ok(!metadata.native_id.is_empty());
    }
    check_cancel(options)?;
    Ok(false)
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
        let _permit = archive.jobs.enter_scan(&options.cancel)?;
        let mut reader = archive.raw_reader(retained.id)?;
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            check_cancel(options)?;
            if reader.read(&mut buffer)? == 0 {
                break;
            }
        }
        archive.cache_reference_reason(
            parent_revision,
            crate::archive::reference_key(reference)?,
            None,
        )?;
        return Ok(true);
    }
    if reference.kind == "lineage" {
        common::push_diagnostic(
            issues,
            Diagnostic {
                omitted_warnings: Vec::new(),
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
    archive.cache_reference_reason(
        parent_revision,
        crate::archive::reference_key(reference)?,
        Some(&reason),
    )?;
    Ok(false)
}

fn progress(options: &BackupOptions, phase: &str, raw: &RevisionInfo) {
    if let Some(observer) = &options.progress {
        observer(BackupProgress {
            units: None,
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
