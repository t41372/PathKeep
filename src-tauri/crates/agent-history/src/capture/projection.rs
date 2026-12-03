//! Responsibilities: interpret retained bytes through bounded parser and write batches.
//! Not responsible for: discovering sources, reading attachments or publishing search.
use super::{BackupOptions, check_cancel};
use crate::{
    Archive, Artifact, Diagnostic, Error, ParseContext, ParseReport, Result, SourceRoot,
    adapters::{adapter, common},
    archive::{ProjectionAttempt, RetainedInput, projection::ReaderStage},
};
use std::{
    cell::{Cell, RefCell},
    io::{self, BufReader},
    rc::Rc,
};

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

pub(super) struct Scan {
    pub report_saved: bool,
    pub first_line_complete: bool,
    pub report: ParseReport,
    max_frame: Option<u64>,
}

pub(super) enum Mode {
    Capture(Option<Box<Scan>>),
    Reparse(i64),
}

struct DecodedStream<R> {
    reader: R,
    digest: Option<sha2::Sha256>,
    first_line_complete: bool,
}

impl<R: io::Read> io::Read for DecodedStream<R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        use sha2::Digest;
        let n = self.reader.read(bytes)?;
        if !self.first_line_complete {
            self.first_line_complete = bytes[..n].contains(&b'\n');
        }
        if let Some(hash) = &mut self.digest {
            hash.update(&bytes[..n]);
        }
        Ok(n)
    }
}

/// Shared framing, parser and EOF semantics for speculative and retained input.
/// The caller owns reference/gap sinks and distinguishes their failures.
pub(super) fn scan(
    raw: impl io::Read,
    harness: crate::Harness,
    context: &ParseContext,
    options: &BackupOptions,
    decode_limit: u64,
    references: &mut dyn FnMut(u64, Vec<crate::Reference>) -> Result<()>,
    observe: &mut dyn FnMut(crate::adapters::interpretation::RecordInterpretation) -> Result<()>,
) -> Result<Scan> {
    let restart = Cell::new(None);
    let job = crate::read_model::JobControl {
        cancel: options.cancel.clone(),
        max_decoded_bytes: decode_limit,
        progress: None,
    };
    let decoded = crate::read_model::transport::Decoded::new(
        Box::new(BufReader::new(raw)),
        crate::read_model::Transport::from_path(&context.relative_path),
        &restart,
        &job,
        crate::read_model::ReadPhase::Framing,
    )?;
    use sha2::Digest;
    let stream = DecodedStream {
        reader: decoded,
        first_line_complete: false,
        digest: (harness == crate::Harness::Codex).then(sha2::Sha256::new),
    };
    let mut input = BufReader::with_capacity(64 * 1024, stream);
    let mut report =
        adapter(harness).parse_for_capture(&mut input, context, references, observe)?;
    // An encrypted body is kept as it is; nothing in it is read or framed.
    let (max_frame, first_line_complete) =
        if report.unknown_suffix.is_none() && report.identified_gap().is_none() {
            io::copy(&mut input, &mut io::sink())?;
            let stream = input.into_inner();
            report.decoded_digest = stream.digest.map(|hash| hex::encode(hash.finalize()));
            (Some(stream.reader.max_frame_bytes), stream.first_line_complete)
        } else {
            (None, false)
        };
    Ok(Scan { report, max_frame, report_saved: false, first_line_complete })
}

pub(super) fn parser_version(
    harness: crate::Harness,
    record: u64,
    decoded: u64,
    supplement: Option<&str>,
) -> String {
    let parser = match harness {
        crate::Harness::Codex => 13,
        crate::Harness::Antigravity => 9,
        crate::Harness::ClaudeCode => 8,
        _ if crate::adapters::interpretation::supported(harness) => 7,
        _ => 4,
    };
    let mut generation = format!("agent-history-parser/{parser}");
    if let Some(digest) = supplement {
        generation.push('/');
        generation.push_str(digest);
    }
    format!("{generation}:record={record}:decoded={decoded}")
}

/// Catalogue content changes are processed by capture. On open the saved digest
/// identifies that supplement without reading any catalogue or body again.
pub(super) fn current_publication(
    harness: crate::Harness,
    stored: &str,
    record: u64,
    decoded: u64,
) -> bool {
    if super::unreadable::published_version(stored) {
        return true;
    }
    let supplement = (harness == crate::Harness::Antigravity)
        .then(|| stored.split(':').next()?.rsplit('/').next())
        .flatten()
        .filter(|digest| digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()));
    stored == parser_version(harness, record, decoded, supplement)
}

pub(super) fn prepare(
    archive: &Archive,
    source: &SourceRoot,
    artifact: &Artifact,
    source_id: &str,
    evidence: crate::archive::RevisionInput<'_>,
    options: &BackupOptions,
    issues: &mut Vec<Diagnostic>,
    mode: Mode,
) -> Result<Preparation> {
    let (reparse_at_head, prepared) = match mode {
        Mode::Capture(parsed) => (None, parsed),
        Mode::Reparse(head) => (Some(head), None),
    };

    let revision = evidence.id;
    let force = reparse_at_head.is_some();
    check_cancel(options)?;
    if adapter(source.harness).needs_first_line_end() {
        match super::readiness::first_record(archive, artifact, evidence, options)? {
            super::readiness::Readiness::Whole | super::readiness::Readiness::Unreadable => {}
            super::readiness::Readiness::Writing => {
                failure(issues, artifact, "first_record_in_progress");
                return Ok(Preparation::Writing);
            }
        }
    }
    // Revisit cached pre-contract reports even when the raw digest is unchanged.
    let framed = crate::adapters::interpretation::supported(source.harness);
    let supplement =
        super::antigravity::supplement(archive, source, &artifact.relative_path, options)?;
    let parser_version = parser_version(
        source.harness,
        options.max_record_bytes as u64,
        options.max_decoded_bytes,
        supplement.as_ref().map(|(_, digest)| digest.as_str()),
    );
    let context = ParseContext {
        relative_path: artifact.relative_path.clone(),
        project_hint: artifact.project_hint.clone(),
        max_record_bytes: options.max_record_bytes,
    };
    let mut prepared = if prepared.is_none()
        && !force
        && matches!(source.harness, crate::Harness::ClaudeCode | crate::Harness::Codex)
        && let Some(bytes) = evidence.verified.filter(|bytes| bytes.len() <= 256 * 1024)
        && evidence.committed.is_some()
    {
        let _permit = archive.jobs.enter_scan(&options.cancel)?;
        super::preparation::scan_complete(bytes, source.harness, &context, options, || {
            options.cancel.check().is_err()
        })
    } else {
        prepared
    };
    if let Some(scan) = &mut prepared
        && evidence.committed.is_some()
        && evidence.verified.is_some_and(|bytes| bytes.len() <= 256 * 1024)
        && scan.report.physical_records.is_some_and(|n| n <= 128)
        && scan.report.complete
        && scan
            .report
            .session
            .as_ref()
            .is_some_and(|m| !m.native_id.is_empty() && m.forked_from_session_id.is_none())
        && let Some(frame) = scan.max_frame.filter(|n| *n <= 256 * 1024)
    {
        let job = crate::read_model::JobControl {
            cancel: options.cancel.clone(),
            max_decoded_bytes: options.max_decoded_bytes,
            progress: None,
        };
        if !scan.report_saved {
            archive.save_versioned_parse_report(revision, &parser_version, &scan.report)?;
            scan.report_saved = true;
        }
        if let Some(attempt) = archive.stage_small_capture(
            source_id,
            &parser_version,
            &context,
            &job,
            evidence,
            frame,
        )? {
            return Ok(Preparation::Ready(Box::new(Prepared {
                report: scan.report.clone(),
                attempt: Some((attempt, ReaderStage::Ready)),
            })));
        }
    }
    let cached = if force || evidence.committed.is_some() {
        None
    } else {
        archive.load_versioned_parse_report(revision, &parser_version)?
    };
    // Earlier parsers kept only a total for warnings past the sample limit.
    // Read those retained bytes again to supply this run's exact reason counts.
    let cached = cached.filter(|r| {
        !r.diagnostics
            .iter()
            .any(|d| d.code == "capture_warnings_omitted" && d.omitted_warnings.is_empty())
    });
    // Old identity-less reports lack the physical count. Reparse only those
    // revisions to distinguish a wholly unread file from a mixed one.
    let cached = cached.filter(|r| {
        !framed
            || r.session.as_ref().is_some_and(|s| !s.native_id.is_empty())
            || r.physical_records.is_some()
    });
    if cached.as_ref().is_some_and(|r| r.identified_gap().is_some())
        || framed
            && cached
                .as_ref()
                .is_some_and(|r| r.session.as_ref().is_none_or(|s| s.native_id.is_empty()))
    {
        return Ok(Preparation::Unreadable(cached.map(Box::new)));
    }
    let mut attempt = archive.prepare_at_input(source_id, evidence, &parser_version, force)?;
    if attempt.is_none() {
        if let Some(report) = cached {
            return Ok(Preparation::Ready(Box::new(Prepared { report, attempt: None })));
        }
        // Publication may have survived a crash before its interpretation report
        // was saved. Rebuild under a fresh generation without exposing staged rows.
        attempt = archive.prepare_projection(source_id, revision, &parser_version, true)?;
    }
    let read_error = Rc::new(RefCell::new(None));
    let mut refs = crate::archive::ReferenceBatch::new(archive, attempt.as_ref());
    let mut destination_error = None;
    let mut gaps = crate::archive::parse_gaps::UnreadBatch::new(archive, attempt.as_ref());
    let parsed = if let Some(prepared) = prepared {
        Ok(*prepared)
    } else {
        let _decoder = if force { Some(archive.jobs.enter_scan(&options.cancel)?) } else { None };
        let raw =
            RetainedInput { reader: evidence.open(archive, None)?, error: read_error.clone() };
        scan(
            raw,
            source.harness,
            &context,
            options,
            options.max_decoded_bytes,
            &mut |ordinal, references| {
                check_cancel(options)?;
                if let Err(error) = refs.observe(ordinal, references) {
                    destination_error = Some(error);
                    return Err(Error::Integrity("reference destination write failed".into()));
                }
                Ok(())
            },
            &mut |row| {
                check_cancel(options)?;
                gaps.observe(&row)
            },
        )
    };
    if let Some(error) = destination_error {
        return Err(error);
    }
    if let Some(error) = read_error.borrow_mut().take() {
        return Err(error.into());
    }
    check_cancel(options)?;
    let Scan { mut report, max_frame, report_saved, .. } = match parsed {
        Ok(result) => result,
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
    crate::adapters::antigravity::catalogue::enrich(
        &mut report,
        supplement.as_ref().map(|(metadata, _)| metadata),
    );
    if report.identified_gap().is_some() {
        archive.save_versioned_parse_report(revision, &parser_version, &report)?;
        if let Some(attempt) = &attempt {
            archive.discard_unpublished(attempt)?;
        }
        return Ok(Preparation::Unreadable(Some(Box::new(report))));
    }
    refs.flush()?;
    gaps.flush()?;
    // The independent identity reader has a fixed budget. A skipped native
    // header can still prove the same ID that a later full parse will publish.
    if framed
        && source.harness != crate::Harness::ClaudeCode
        && report.session.is_none()
        && report.diagnostics.iter().any(|d| d.ordinal == Some(0) && d.code == "record_too_large")
    {
        let mut metadata = crate::SessionMetadata::default();
        let key = archive.conversation_key(source_id, evidence, &metadata)?;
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
        if !report_saved {
            archive.save_versioned_parse_report(revision, &parser_version, &report)?;
        }
        let job = crate::read_model::JobControl {
            cancel: options.cancel.clone(),
            max_decoded_bytes: options.max_decoded_bytes,
            progress: None,
        };
        // The parser already drained this decoder on a complete transport. Pass
        // its measured extent to the outline scan so ordinary builds skip display pages.
        let reader = if let Some(head) = reparse_at_head {
            // Explicit reparse must report a failure to rebuild the requested source.
            archive.stage_reader_at_head(&attempt, &context, &job, head.into(), max_frame)?;
            ReaderStage::Ready
        } else {
            archive.stage_capture_reader(&attempt, &context, &job, evidence, max_frame)?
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
            omitted_warnings: Vec::new(),
            code: code.into(),
            path: Some(artifact.relative_path.clone()),
            ordinal: None,
            detail: None,
        },
    );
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
