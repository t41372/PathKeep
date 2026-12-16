//! Attach capture diagnostics to the source that produced them.
use super::*;

/// Keep the raw CLI samples bounded. Product status and note identities were
/// recorded at file/root scope before different files' samples are merged.
pub(super) fn record_diagnostics(
    archive: &Archive,
    source: &SourceRoot,
    root: &str,
    file: Option<&str>,
    report: &mut BackupReport,
    mut issues: Vec<Diagnostic>,
) -> Result<()> {
    if issues.is_empty() {
        return Ok(());
    }
    for issue in &mut issues {
        if issue.path.is_none()
            && (issue.missing_attachment() || issue.save_warning() && !issue.omission())
        {
            issue.path = file.map(str::to_owned);
        }
    }
    report.capture_outcome.as_mut().expect("backup outcome").observe(
        archive,
        report.run_id,
        root,
        source.harness,
        file,
        &issues,
    )?;
    append_diagnostics(source, root, report, issues);
    Ok(())
}

pub(super) fn append_diagnostics(
    source: &SourceRoot,
    root: &str,
    report: &mut BackupReport,
    issues: Vec<Diagnostic>,
) {
    for diagnostic in issues {
        let sample =
            report.issues.iter().position(Diagnostic::omission).unwrap_or(report.issues.len());
        common::push_diagnostic(&mut report.issues, diagnostic);
        if report.issues.get(sample).is_some_and(|d| !d.omission()) {
            report
                .warning_sources
                .insert(sample, WarningSource { root_id: root.to_owned(), tool: source.harness });
        }
    }
}

/// Counts refer to observed artifacts; diagnostics explain incomplete source coverage.
#[derive(Clone, Debug, Serialize)]
pub struct BackupReport {
    pub status: String,
    pub captured: u64,
    /// Fully installed by the group writers, excluding raw-only staging of transcripts.
    #[serde(skip)]
    pub batch_files: u64,
    #[serde(skip)]
    pub batch_bytes: u64,
    #[serde(skip)]
    pub batch_transcript_bytes: u64,
    #[serde(skip)]
    pub grouped_unchanged_files: u64,
    #[serde(skip)]
    pub grouped_unchanged_bytes: u64,
    #[serde(skip)]
    pub unchanged_bytes: u64,
    #[serde(skip)]
    pub writer_windows: u64,
    #[serde(skip)]
    pub writer_groups: u64,
    pub unchanged: u64,
    pub bytes: u64,
    pub run_id: i64,
    #[serde(rename = "captureOutcome", skip_serializing_if = "Option::is_none")]
    pub capture_outcome: Option<CaptureOutcome>,
    pub issues: Vec<Diagnostic>,
    /// Bounded indices into the native report, with the directory that produced the warning.
    #[serde(
        rename = "warningSources",
        skip_serializing_if = "std::collections::BTreeMap::is_empty"
    )]
    pub warning_sources: std::collections::BTreeMap<usize, WarningSource>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WarningSource {
    pub root_id: String,
    pub tool: crate::Harness,
}

pub(super) fn progress(
    options: &BackupOptions,
    harness: crate::Harness,
    phase: &str,
    source_id: &str,
    captured: &writer::Captured,
) {
    if let Some(observer) = &options.progress {
        observer(BackupProgress {
            units: None,
            phase: phase.into(),
            harness: Some(harness),
            source_id: source_id.into(),
            revision_id: Some(captured.revision_id),
            bytes: captured.byte_len,
        });
    }
}

pub(super) fn issue(issues: &mut Vec<Diagnostic>, code: &str, path: Option<&str>) {
    common::push_diagnostic(
        issues,
        Diagnostic {
            omitted_warnings: Vec::new(),
            code: code.into(),
            path: path.map(str::to_owned),
            ordinal: None,
            detail: None,
        },
    );
}

pub(super) fn notify_phase(options: &BackupOptions, phase: &str, harness: Option<crate::Harness>) {
    if let Some(observer) = &options.progress {
        observer(BackupProgress {
            units: None,
            phase: phase.into(),
            harness,
            source_id: String::new(),
            revision_id: None,
            bytes: 0,
        });
    }
}

impl BackupProgress {
    /// Durable bytes are announced once, on the writer that installed them.
    pub fn committed_bytes(&self) -> u64 {
        if self.phase == "evidence_written" { self.bytes } else { 0 }
    }
}

impl BackupReport {
    pub(super) fn record_group(&mut self, bytes: u64, unchanged: bool, transcript: bool) {
        if unchanged {
            self.grouped_unchanged_files += 1;
            self.grouped_unchanged_bytes += bytes;
        } else {
            self.batch_files += 1;
            self.batch_bytes += bytes;
            if transcript {
                self.batch_transcript_bytes += bytes;
            }
        }
    }
}

impl RootCapture<'_> {
    pub(super) fn account_batch_file(
        &mut self,
        file: &preparation::PlannedFile,
        captured: writer::Captured,
        receipt: crate::archive::MemberReceipt,
    ) {
        let source = self.declaring;
        let options = self.options;
        let artifact = &file.artifact;
        let id = file.id.as_deref().expect("published source");
        self.report.record_group(
            captured.byte_len,
            captured.unchanged,
            artifact.kind == ArtifactKind::Transcript,
        );
        self.report.record_saved(options, source.harness, id, &captured);
        if captured.parsed.is_some() {
            progress(options, source.harness, "projection_published", id, &captured);
        }
        if let Some(media) = &captured.references {
            batch_references::account(self.report, options, media);
        }
        if let Some(mut scan) = captured.parsed {
            if let Some(media) = &captured.references {
                batch_references::issues(media, &mut scan.report.diagnostics);
            }

            let outcome = self.report.capture_outcome.as_mut().expect("backup outcome");
            for note in scan.report.diagnostics.iter_mut().filter(|d| d.missing_attachment()) {
                note.path.get_or_insert_with(|| artifact.relative_path.clone());
            }
            for warning in scan.report.diagnostics.iter_mut().filter(|d| d.save_warning()) {
                warning.path.get_or_insert_with(|| artifact.relative_path.clone());
                outcome.warning(warning, Some((&self.root_id, source.harness)));
            }
            outcome.note_count += receipt.notes.0;
            outcome.new_note_count += receipt.notes.1;
            self.outcome.include(&scan.report.diagnostics);
            append_diagnostics(source, &self.root_id, self.report, scan.report.diagnostics);
        }
    }
}
