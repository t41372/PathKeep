//! Responsibilities: interpret retained bytes through bounded parser and write batches.
//! Not responsible for: discovering sources, reading attachments or publishing search.
use super::{BackupOptions, check_cancel};
use crate::{
    Archive, Artifact, Diagnostic, Error, NativeEvent, ParseContext, ParseReport, Result,
    SourceRoot,
    adapters::{adapter, common},
    archive::{ProjectionAttempt, RetainedInput, projection::ReaderStage},
};
use std::{
    cell::{Cell, RefCell},
    io::{self, BufReader, Write},
    rc::Rc,
};

const BATCH_RECORDS: usize = 128;
const BATCH_BYTES: usize = 4 * 1024 * 1024;

pub(super) enum Preparation {
    Ready(Box<Prepared>),
    Writing,
    /// Framed input retains its identity-less report. A document decoder can
    /// fail before it has a report to return.
    Unreadable(Option<Box<ParseReport>>),
}

pub(super) struct Prepared {
    pub report: ParseReport,
    pub attempt: Option<(ProjectionAttempt, ReaderStage)>,
}

pub(super) fn prepare(
    archive: &Archive,
    source: &SourceRoot,
    artifact: &Artifact,
    source_id: &str,
    revision: i64,
    options: &BackupOptions,
    issues: &mut Vec<Diagnostic>,
    reparse_at_head: Option<i64>,
) -> Result<Preparation> {
    let force = reparse_at_head.is_some();
    check_cancel(options)?;
    if adapter(source.harness).needs_first_line_end() {
        match super::readiness::first_record(archive, artifact, revision, options)? {
            super::readiness::Readiness::Whole | super::readiness::Readiness::Unreadable => {}
            super::readiness::Readiness::Writing => {
                failure(issues, artifact, "first_record_in_progress");
                return Ok(Preparation::Writing);
            }
        }
    }
    // Revisit cached pre-contract reports even when the raw digest is unchanged.
    let framed = crate::adapters::interpretation::supported(source.harness);
    let parser = match source.harness {
        crate::Harness::ClaudeCode | crate::Harness::Codex => 8,
        _ if framed => 7,
        _ => 4,
    };
    let parser_version = format!(
        "agent-history-parser/{parser}:record={}:decoded={}",
        options.max_record_bytes, options.max_decoded_bytes,
    );
    let cached = if force {
        None
    } else {
        archive.load_versioned_parse_report(revision, &parser_version)?
    };
    // Old identity-less reports lack the physical count. Reparse only those
    // revisions to distinguish a wholly unread file from a mixed one.
    let cached = cached.filter(|r| {
        !framed
            || r.session.as_ref().is_some_and(|s| !s.native_id.is_empty())
            || r.physical_records.is_some()
    });
    if framed
        && cached
            .as_ref()
            .is_some_and(|r| r.session.as_ref().is_none_or(|s| s.native_id.is_empty()))
    {
        return Ok(Preparation::Unreadable(cached.map(Box::new)));
    }
    let mut attempt = archive.prepare_projection(source_id, revision, &parser_version, force)?;
    if attempt.is_none() {
        if let Some(report) = cached {
            return Ok(Preparation::Ready(Box::new(Prepared { report, attempt: None })));
        }
        // Publication may have survived a crash before its interpretation report
        // was saved. Rebuild under a fresh generation without exposing staged rows.
        attempt = archive.prepare_projection(source_id, revision, &parser_version, true)?;
    }
    let read_error = Rc::new(RefCell::new(None));
    let raw = RetainedInput { reader: archive.raw_reader(revision)?, error: read_error.clone() };
    let restart = Cell::new(None);
    let job = crate::read_model::JobControl {
        cancel: options.cancel.clone(),
        max_decoded_bytes: options.max_decoded_bytes,
        progress: None,
    };
    let decoded = crate::read_model::transport::Decoded::new(
        Box::new(BufReader::new(raw)),
        crate::read_model::Transport::from_path(&artifact.relative_path),
        &restart,
        &job,
        crate::read_model::ReadPhase::Framing,
    )?;
    let mut input = BufReader::with_capacity(64 * 1024, decoded);
    let context = ParseContext {
        relative_path: artifact.relative_path.clone(),
        project_hint: artifact.project_hint.clone(),
        max_record_bytes: options.max_record_bytes,
    };
    let mut batch = EventBatch::new(archive, attempt.as_ref());
    let mut gaps = crate::archive::parse_gaps::UnreadBatch::new(archive, attempt.as_ref());
    let mut parsed = adapter(source.harness).parse_with_records(
        &mut input,
        &context,
        &mut |event| {
            check_cancel(options)?;
            batch.push(event)
        },
        &mut |row| {
            check_cancel(options)?;
            gaps.observe(&row)
        },
    );
    if parsed.as_ref().is_ok_and(|r| r.unknown_suffix.is_none())
        && let Err(error) = io::copy(&mut input, &mut io::sink())
    {
        parsed = Err(error.into());
    }
    if let Some(error) = batch.destination_error.take() {
        return Err(error);
    }
    if let Some(error) = read_error.borrow_mut().take() {
        return Err(error.into());
    }
    check_cancel(options)?;
    let mut report = match parsed {
        Ok(report) => report,
        Err(error) => {
            // The four framed adapters already returned native decode limits in
            // their reports. Any remaining failure came from the reader or sink.
            if framed || matches!(error, Error::Store(_) | Error::Integrity(_)) {
                return Err(error);
            }
            let code = if matches!(error, Error::LimitExceeded(_)) {
                "decoded_byte_limit"
            } else {
                "source_interpretation_failed"
            };
            failure(issues, artifact, code);
            return Ok(Preparation::Unreadable(None));
        }
    };
    if let Err(error) = batch.flush() {
        return Err(batch.destination_error.take().unwrap_or(error));
    }
    gaps.flush()?;
    // The independent identity reader has a fixed budget. A skipped native
    // header can still prove the same ID that a later full parse will publish.
    if framed
        && source.harness != crate::Harness::ClaudeCode
        && report.session.is_none()
        && report.diagnostics.iter().any(|d| d.ordinal == Some(0) && d.code == "record_too_large")
    {
        let mut metadata = crate::SessionMetadata::default();
        let key = archive.conversation_key(source_id, revision, &metadata)?;
        if !key.native_id.is_empty() {
            metadata.native_id = key.native_id;
            report.session = Some(metadata);
        }
    }
    if !framed && report.session.is_none() {
        report.session = Some(crate::SessionMetadata::default());
        report.complete = false;
        failure(&mut report.diagnostics, artifact, "session_metadata_unavailable");
    }
    if framed && report.session.as_ref().is_none_or(|s| s.native_id.is_empty()) {
        report.complete = false;
        failure(&mut report.diagnostics, artifact, "session_metadata_unavailable");
        archive.save_versioned_parse_report(revision, &parser_version, &report)?;
        if let Some(attempt) = &attempt {
            archive.discard_unpublished(attempt)?;
        }
        return Ok(Preparation::Unreadable(Some(Box::new(report))));
    }
    let staged = if let Some(attempt) = attempt {
        archive.save_projection_gaps(&attempt, &report)?;
        archive.save_versioned_parse_report(revision, &parser_version, &report)?;
        let job = crate::read_model::JobControl {
            cancel: options.cancel.clone(),
            max_decoded_bytes: options.max_decoded_bytes,
            progress: None,
        };
        // The parser already drained this decoder on a complete transport. Pass
        // its measured extent to the outline scan so ordinary builds skip display pages.
        let max_frame = report.unknown_suffix.is_none().then_some(input.get_ref().max_frame_bytes);
        let reader = if let Some(head) = reparse_at_head {
            // Explicit reparse must report a failure to rebuild the requested source.
            archive.stage_reader_at_head(&attempt, &context, &job, head, max_frame)?;
            ReaderStage::Ready
        } else {
            archive.stage_capture_reader(&attempt, &context, &job, revision, max_frame)?
        };
        Some((attempt, reader))
    } else {
        None
    };
    Ok(Preparation::Ready(Box::new(Prepared { report, attempt: staged })))
}

fn failure(issues: &mut Vec<Diagnostic>, artifact: &Artifact, code: &str) {
    common::push_diagnostic(
        issues,
        Diagnostic {
            code: code.into(),
            path: Some(artifact.relative_path.clone()),
            ordinal: None,
            detail: None,
        },
    );
}

struct EventBatch<'a> {
    archive: &'a Archive,
    attempt: Option<&'a ProjectionAttempt>,
    events: Vec<NativeEvent>,
    bytes: usize,
    destination_error: Option<Error>,
}

impl<'a> EventBatch<'a> {
    fn new(archive: &'a Archive, attempt: Option<&'a ProjectionAttempt>) -> Self {
        Self {
            archive,
            attempt,
            events: Vec::with_capacity(BATCH_RECORDS),
            bytes: 0,
            destination_error: None,
        }
    }

    fn push(&mut self, event: NativeEvent) -> Result<()> {
        if self.attempt.is_none() {
            return Ok(());
        }
        let mut size = JsonSize(0);
        serde_json::to_writer(&mut size, &event.payload)?;
        let bytes = size.0.saturating_add(event.text.len());
        if !self.events.is_empty()
            && (self.events.len() >= BATCH_RECORDS
                || self.bytes.saturating_add(bytes) > BATCH_BYTES)
        {
            self.flush()?;
        }
        self.bytes = self.bytes.saturating_add(bytes);
        self.events.push(event);
        if self.bytes >= BATCH_BYTES {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        if self.events.is_empty() {
            return Ok(());
        }
        let events = std::mem::replace(&mut self.events, Vec::with_capacity(BATCH_RECORDS));
        self.bytes = 0;
        let Some(attempt) = self.attempt else { return Ok(()) };
        if let Err(error) = self.archive.append_projection_events(attempt, events) {
            self.destination_error = Some(error);
            return Err(Error::Integrity("projection destination write failed".into()));
        }
        Ok(())
    }
}

struct JsonSize(usize);
impl Write for JsonSize {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        self.0 = self.0.saturating_add(input.len());
        Ok(input.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    // Failure mode: std::io stream consumers retry Interrupted forever. A
    // permanently cancelled source must terminate draining, not ask for retry.
    #[test]
    fn permanent_cancellation_is_terminal_for_standard_stream_consumers() {
        let cancel = vault_store::CancelToken::new();
        cancel.cancel();
        let job = crate::read_model::JobControl { cancel, ..Default::default() };
        let restart = Cell::new(None);
        let mut reader = crate::read_model::transport::Decoded::new(
            Box::new(io::Cursor::new(b"unread native bytes")),
            crate::read_model::Transport::Plain,
            &restart,
            &job,
            crate::read_model::ReadPhase::Framing,
        )
        .unwrap();
        let error = reader.read(&mut [0u8; 1]).unwrap_err();
        assert_ne!(error.kind(), io::ErrorKind::Interrupted);
        assert!(io::copy(&mut reader, &mut io::sink()).is_err());
    }
}
