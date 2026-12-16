//! Responsibilities: publish only successfully captured generation gaps using retained metadata.
//! Not responsible for: inventing an identity for a new undecodable source.
use super::BackupOptions;
use crate::{Archive, Diagnostic, ParseReport, Result, adapters::common};

const PARSER: &str = "agent-history-unreadable/1";

pub(super) fn published_version(version: &str) -> bool {
    version == PARSER || version.strip_prefix(PARSER).is_some_and(|suffix| suffix.starts_with('/'))
}

pub(super) fn publish(
    archive: &Archive,
    source_id: &str,
    revision: i64,
    expected_head: i64,
    options: &BackupOptions,
    report: Option<&ParseReport>,
) -> Result<bool> {
    super::check_cancel(options)?;
    archive.publish_generation_gap(
        source_id,
        revision,
        PARSER,
        report.and_then(ParseReport::identified_gap),
        expected_head,
        &crate::read_model::JobControl { cancel: options.cancel.clone(), ..Default::default() },
    )
}

/// Replay file conditions even when the parse report came from a previous
/// backup. Return whether the run should classify the file as unknown-format.
/// Generation gaps and native decoder failures keep their existing classification.
pub(super) fn record_notes(
    issues: &mut Vec<Diagnostic>,
    report: Option<Box<ParseReport>>,
    path: &str,
    identified: bool,
) -> bool {
    let Some(report) = report else { return true };
    let encrypted = report.identified_gap().is_some();
    let unsupported = !identified && report.physical_records == Some(report.unread_records);
    if unsupported {
        // Reserve the file-level condition before bounded record samples.
        super::issue(issues, Diagnostic::UNSUPPORTED_FORMAT, Some(path));
    }
    for issue in report.diagnostics {
        common::push_diagnostic(issues, issue);
    }
    !encrypted && (identified || unsupported)
}
