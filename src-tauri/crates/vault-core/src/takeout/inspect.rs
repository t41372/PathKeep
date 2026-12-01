//! Takeout inspection and quarantine helpers.
//!
//! ## Responsibilities
//! - Inspect candidate Takeout sources without mutating the archive.
//! - Parse recognized payload files into preview rows.
//! - Quarantine unsupported files so the user can review what was skipped.
//!
//! ## Not responsible for
//! - Writing canonical archive rows.
//! - Updating import batches or audit artifacts.
//! - Managing post-import source-evidence persistence.
//!
//! ## Dependencies
//! - Filesystem helpers from `std::fs`.
//! - Takeout payload recognition/parsing from `browser_history_parser::takeout`.
//!
//! ## Performance notes
//! - Preview streams each file and ZIP entry and retains only its capped preview rows.

use super::*;
use browser_history_parser::{
    HistoryBatchConsumer, ParsedUrl, ParsedVisit, StreamHistoryError,
    takeout::{
        TakeoutSourceEvidenceChunk, TakeoutSourceEvidenceConsumer, TakeoutStreamOptions,
        stream_payload_reader_with_sink,
    },
};

/// Inspects a Takeout source and builds a preview-only import report.
pub fn inspect_takeout(
    _paths: &ProjectPaths,
    request: &TakeoutRequest,
) -> Result<TakeoutInspection> {
    inspect_with_control(request, &vault_store::CancelToken::new())
}

pub(super) fn inspect_with_control(
    request: &TakeoutRequest,
    cancel: &vault_store::CancelToken,
) -> Result<TakeoutInspection> {
    let files = gather_takeout_files(Path::new(&request.source_path))?;
    let mut inspection = TakeoutInspection {
        source_path: request.source_path.clone(),
        dry_run: request.dry_run,
        ..TakeoutInspection::default()
    };
    let mut found_importable_payload = false;

    let source_root = Path::new(&request.source_path);
    for file in files {
        cancel.check()?;
        let classified_file = classify_takeout_file(source_root, &file)?;
        merge_detected_locale(&mut inspection.detected_locale, classified_file.path_match.locale);

        if classified_file.path_match.disposition == TakeoutPathDisposition::NeedsReview {
            inspection.quarantined_files.push(file_report_from_match(
                classified_file,
                "needs-review",
                0,
                None,
            ));
            continue;
        }

        let Some(kind) = classified_file.import_kind() else {
            inspection.recognized_files.push(file_report_from_match(
                classified_file,
                "ignored",
                0,
                None,
            ));
            continue;
        };

        found_importable_payload = true;
        let limit = PREVIEW_LIMIT.saturating_sub(inspection.preview_entries.len());
        let preview = super::source_reader::with_reader(source_root, &file, cancel, |reader| {
            preview_payload_stream(&file.path, kind, reader, limit)
        });
        cancel.check()?;
        match preview {
            Ok(payload) => {
                let report = payload_file_report(
                    classified_file,
                    payload.record_count,
                    payload.skipped_missing_url,
                    payload.skipped_missing_visit_time,
                    payload.withheld_data,
                    payload.out_of_order,
                );
                inspection.candidate_items += payload.candidate_items;
                let mut preview_range = PreviewRangeSummary {
                    start: inspection.preview_range_start.take(),
                    end: inspection.preview_range_end.take(),
                };
                merge_preview_range(
                    &mut preview_range,
                    payload.earliest_visit_iso.as_deref(),
                    payload.latest_visit_iso.as_deref(),
                );
                inspection.preview_range_start = preview_range.start;
                inspection.preview_range_end = preview_range.end;
                for record in payload.records {
                    inspection.preview_entries.push(preview_entry(&record, "candidate"));
                }
                record_payload_report(&mut inspection, report);
            }
            Err(error) => {
                let mut report = file_report_from_match(
                    classified_file,
                    "parse-error",
                    0,
                    Some(error.to_string()),
                );
                report.classification = "parse-error".to_string();
                report.reason_code = Some("parse-error".to_string());
                inspection.push_note(payload_parse_failed_note(&file.path, &error));
                inspection.recognized_files.push(report);
            }
        }
    }

    if !found_importable_payload {
        inspection.push_note(TakeoutNote::new(
            "no-importable-files",
            "No directly importable history files were detected. Dry-run still captured the archive structure.",
        ));
    }

    Ok(inspection)
}

pub(super) fn payload_file_report(
    file: ClassifiedTakeoutFile<'_>,
    records: usize,
    missing_url: usize,
    missing_time: usize,
    withheld: bool,
    out_of_order: bool,
) -> TakeoutFileReport {
    let skipped = missing_url > 0 || missing_time > 0 || withheld;
    let status = if skipped { "previewed-with-skips" } else { "previewed" };
    let mut report = file_report_from_match(file, status, records, None);
    for (code, count) in
        [("skipped-missing-url", missing_url), ("skipped-missing-timestamp", missing_time)]
    {
        if count > 0 {
            report.skipped_by_reason.insert(code.into(), count);
        }
    }
    if withheld {
        report.reason_code = Some("takeout-data-withheld".into());
    } else if out_of_order {
        // A withheld file has no records to be out of order.
        report.reason_code = Some("takeout-out-of-order".into());
    }
    report
}

/// Preview and execution report the same per-file reasons. An encryption marker has no visit count.
pub(super) fn record_payload_report(inspection: &mut TakeoutInspection, file: TakeoutFileReport) {
    for (code, &count) in &file.skipped_by_reason {
        *inspection.skipped_by_reason.entry(code.clone()).or_default() += count;
        let note = if code == "skipped-missing-timestamp" {
            skipped_missing_visit_time_note(count, &file.path)
        } else {
            TakeoutNote::new(
                code,
                format!(
                    "Skipped {count} records from {} because they had no readable URL.",
                    file.path
                ),
            )
            .with_count(count)
            .with_source(&file.path)
        };
        inspection.push_note(note);
    }
    if file.reason_code.as_deref() == Some("takeout-data-withheld") {
        inspection.push_note(
            TakeoutNote::new(
                "takeout-data-withheld",
                format!("Google withheld encrypted browsing history from {}.", file.path),
            )
            .with_source(&file.path),
        );
    }
    if file.reason_code.as_deref() == Some("takeout-out-of-order") {
        inspection.push_note(
            TakeoutNote::new(
                "takeout-out-of-order",
                format!(
                    "{} is not listed newest first, so records of one page at the same instant \
                     that are not next to each other may have been counted as one visit.",
                    file.path
                ),
            )
            .with_source(&file.path),
        );
    }
    inspection.recognized_files.push(file);
}

/// Builds the coded note for records the parser skipped for a missing timestamp.
///
/// Shared by inspect and import so both flows emit the same code/params pair.
pub(super) fn skipped_missing_visit_time_note(skipped: usize, source_path: &str) -> TakeoutNote {
    TakeoutNote::new(
        "skipped-missing-timestamp",
        format!(
            "Skipped {} records from {} because they were missing a visit timestamp.",
            skipped, source_path
        ),
    )
    .with_count(skipped)
    .with_source(source_path)
}

/// Builds the coded note for a recognized payload that failed to parse.
///
/// The error chain stays in `diagnostic` because it is evidence, not copy.
pub(super) fn payload_parse_failed_note(source_path: &str, error: &anyhow::Error) -> TakeoutNote {
    TakeoutNote::new("parse-failed", format!("Could not parse {}: {}", source_path, error))
        .with_source(source_path)
        .with_diagnostic(error.to_string())
}

/// Converts one parsed record into the shared preview/read-model shape.
fn preview_entry(record: &ParsedTakeoutRecord, status: &str) -> TakeoutPreviewEntry {
    TakeoutPreviewEntry {
        source_path: record.source_path.clone(),
        url: record.url.clone(),
        title: record.title.clone(),
        visited_at: record.visited_at.clone(),
        source_visit_id: record.source_visit_id,
        status: status.to_string(),
    }
}

/// Streams one payload into capped preview rows without accumulating source evidence.
fn preview_payload_stream(
    source_path: &str,
    kind: &str,
    reader: &mut dyn std::io::Read,
    preview_limit: usize,
) -> Result<PreviewPayload> {
    let mut consumer = TakeoutPreviewCollector {
        source_path: source_path.to_string(),
        preview_limit,
        records: Vec::new(),
        candidate_items: 0,
        earliest_visit_iso: None,
        latest_visit_iso: None,
    };
    let report = stream_payload_reader_with_sink(
        source_path,
        kind,
        reader,
        PREVIEW_LIMIT,
        TakeoutStreamOptions {
            collect_source_evidence: false,
            retain_report_source_evidence: false,
        },
        &mut consumer,
    )
    .map_err(|error| match error {
        StreamHistoryError::Parse(error) => anyhow::Error::new(error),
        StreamHistoryError::Consumer(error) => match error {},
    })
    .with_context(|| format!("parsing Takeout payload {source_path} ({kind})"))?;
    Ok(PreviewPayload {
        records: consumer.records,
        candidate_items: consumer.candidate_items,
        record_count: report.record_count,
        skipped_missing_visit_time: report.skipped_missing_visit_time,
        skipped_missing_url: report.skipped_missing_url,
        withheld_data: report.withheld_data,
        out_of_order: report.out_of_order,
        earliest_visit_iso: report.earliest_visit_iso,
        latest_visit_iso: report.latest_visit_iso,
    })
}

#[derive(Debug)]
struct PreviewPayload {
    records: Vec<ParsedTakeoutRecord>,
    candidate_items: usize,
    record_count: usize,
    skipped_missing_visit_time: usize,
    skipped_missing_url: usize,
    withheld_data: bool,
    out_of_order: bool,
    earliest_visit_iso: Option<String>,
    latest_visit_iso: Option<String>,
}

#[derive(Debug)]
struct TakeoutPreviewCollector {
    source_path: String,
    preview_limit: usize,
    records: Vec<ParsedTakeoutRecord>,
    candidate_items: usize,
    earliest_visit_iso: Option<String>,
    latest_visit_iso: Option<String>,
}

impl TakeoutSourceEvidenceConsumer<std::convert::Infallible> for TakeoutPreviewCollector {
    fn source_evidence(
        &mut self,
        _: TakeoutSourceEvidenceChunk,
    ) -> Result<(), std::convert::Infallible> {
        Ok(())
    }
}

impl HistoryBatchConsumer for TakeoutPreviewCollector {
    type Error = std::convert::Infallible;

    fn urls(&mut self, _batch: Vec<ParsedUrl>) -> Result<(), Self::Error> {
        Ok(())
    }

    fn visits(&mut self, batch: Vec<ParsedVisit>) -> Result<(), Self::Error> {
        self.candidate_items += batch.len();
        for visit in batch {
            let should_update_start = self
                .earliest_visit_iso
                .as_deref()
                .is_none_or(|current| visit.visit_time_iso.as_str() < current);
            if should_update_start {
                self.earliest_visit_iso = Some(visit.visit_time_iso.clone());
            }
            let should_update_end = self
                .latest_visit_iso
                .as_deref()
                .is_none_or(|current| visit.visit_time_iso.as_str() > current);
            if should_update_end {
                self.latest_visit_iso = Some(visit.visit_time_iso.clone());
            }
            if self.records.len() < self.preview_limit {
                self.records.push(ParsedTakeoutRecord {
                    source_path: self.source_path.clone(),
                    url: visit.url,
                    title: visit.title,
                    visited_at: visit.visit_time_iso,
                    source_visit_id: visit.source_visit_id,
                });
            }
        }
        Ok(())
    }
}

/// Enumerates all file candidates contained in a Takeout directory or zip source.
pub(super) fn gather_takeout_files(source: &Path) -> Result<Vec<TakeoutFile>> {
    if source.is_dir() {
        // Name order, not the file system's: APFS lists sorted and ext4 in hash order, and
        // an import must do the same thing on every computer.
        let mut files = Vec::new();
        for entry in WalkDir::new(source).sort_by_file_name() {
            let entry = entry?;
            if entry.file_type().is_file()
                && !should_skip_takeout_file(&entry.path().to_string_lossy())
            {
                files.push(TakeoutFile {
                    path: entry.path().display().to_string(),
                    from_zip: false,
                });
            }
        }
        return Ok(files);
    }

    if source.is_file() && !is_zip_source(source) {
        if should_skip_takeout_file(source.to_string_lossy().as_ref()) {
            return Ok(Vec::new());
        }
        return Ok(vec![TakeoutFile { path: source.display().to_string(), from_zip: false }]);
    }

    let file = fs::File::open(source)?;
    let mut archive = ZipArchive::new(file)?;
    let mut files = Vec::new();
    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        let name = entry.name()?;
        if entry.is_file() && !should_skip_takeout_file(&name) {
            files.push(TakeoutFile { path: name.into_owned(), from_zip: true });
        }
    }
    // Name order, as for a folder, not the order the zip was written in.
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

pub(super) fn classify_takeout_file<'a>(
    source_root: &Path,
    file: &'a TakeoutFile,
) -> Result<ClassifiedTakeoutFile<'a>> {
    Ok(ClassifiedTakeoutFile {
        file,
        path_match: classify_takeout_payload_with_sniff(source_root, &file.path, file.from_zip)?,
    })
}

/// Publish a quarantine file only after its source has been read and its ZIP CRC verified.
pub(super) fn quarantine_takeout_file(
    paths: &ProjectPaths,
    source_root: &Path,
    file: &TakeoutFile,
    cancel: &vault_store::CancelToken,
) -> Result<()> {
    let destination = quarantine_destination(paths, source_root, &file.path);
    let parent = destination.parent().expect("quarantine file has a parent");
    fs::create_dir_all(parent)?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    super::source_reader::with_reader(source_root, file, cancel, |reader| {
        Ok(std::io::copy(reader, staged.as_file_mut())?)
    })?;
    staged
        .persist(&destination)
        .with_context(|| format!("publishing {}", destination.display()))?;
    Ok(())
}

/// Computes the destination path for one quarantined payload.
fn quarantine_destination(paths: &ProjectPaths, source_root: &Path, path: &str) -> PathBuf {
    paths
        .quarantine_dir
        .join(quarantine_source_name(source_root))
        .join(quarantine_relative_path(source_root, path))
}

/// Normalizes the root folder name used under the quarantine directory.
fn quarantine_source_name(source_root: &Path) -> &str {
    source_root.file_stem().and_then(|name| name.to_str()).unwrap_or("takeout")
}

/// Produces a safe relative path for a quarantined payload.
fn quarantine_relative_path(source_root: &Path, path: &str) -> PathBuf {
    if source_root.is_file() && !is_zip_source(source_root) {
        return Path::new(path)
            .file_name()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("unknown"));
    }

    let candidate = Path::new(path)
        .strip_prefix(source_root)
        .map(Path::to_path_buf)
        .unwrap_or_else(|_| PathBuf::from(path));
    let sanitized = sanitized_relative_path(&candidate);
    if sanitized.as_os_str().is_empty() { PathBuf::from("unknown") } else { sanitized }
}

/// Removes non-normal path components so quarantine writes cannot escape their root.
fn sanitized_relative_path(path: &Path) -> PathBuf {
    let mut sanitized = PathBuf::new();
    for component in path.components() {
        if let std::path::Component::Normal(part) = component {
            sanitized.push(part);
        }
    }
    sanitized
}

fn should_skip_takeout_file(path: &str) -> bool {
    let normalized = path.replace('\\', "/").to_lowercase();
    let file_name = normalized.rsplit('/').next().unwrap_or(normalized.as_str());
    file_name.starts_with('.') || normalized.split('/').any(|segment| segment == "__macosx")
}

fn is_zip_source(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
}
