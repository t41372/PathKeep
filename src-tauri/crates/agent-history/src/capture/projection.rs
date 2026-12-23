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
    pub references: Option<Vec<super::batch_references::Plan>>,
    pub receipt: Option<crate::archive::ReferenceReceipt>,
    pub gaps: Option<crate::archive::parse_gaps::PreparedGaps>,
    pub summary: Option<crate::chats::NativeSummary>,
    pub encoded: Option<crate::archive::EncodedReport>,
    pub key: Option<crate::adapters::identity::ConversationKey>,
    first: Option<(String, serde_json::Value)>,
    pub report_saved: bool,
    pub(super) occurrences: Vec<(u64, Vec<crate::Reference>)>,
    pub first_line_complete: bool,
    pub report: ParseReport,
    max_frame: Option<u64>,
    pub(super) pages: Option<crate::read_model::publication::BuiltPages>,
    pub(super) staged: Option<ProjectionAttempt>,
}

impl Scan {
    pub(super) fn from_report(report: ParseReport) -> Self {
        Self {
            references: None,
            receipt: None,
            gaps: None,
            summary: None,
            encoded: None,
            key: None,
            first: None,
            report_saved: true,
            occurrences: Vec::new(),
            first_line_complete: false,
            report,
            max_frame: None,
            pages: None,
            staged: None,
        }
    }
}

pub(super) enum Mode {
    Capture(Option<Box<Scan>>),
    Reparse(i64, Option<Box<Scan>>),
}

struct DecodedStream<R> {
    reader: R,
    digest: Option<sha2::Sha256>,
    first: crate::archive::FirstRecord,
}

impl<R: io::Read> io::Read for DecodedStream<R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        use sha2::Digest;
        let n = self.reader.read(bytes)?;
        self.first.observe(&bytes[..n]);
        if let Some(hash) = &mut self.digest {
            hash.update(&bytes[..n]);
        }
        Ok(n)
    }
}

struct ReaderVisitors<'v, 'a> {
    visit: &'v mut crate::read_model::RecordVisitor<'a>,
    frame: &'v mut dyn FnMut(crate::read_model::TransportFrame) -> Result<()>,
}

fn scan_input(
    raw: impl io::Read,
    harness: crate::Harness,
    context: &ParseContext,
    options: &BackupOptions,
    references: &mut dyn FnMut(u64, Vec<crate::Reference>) -> Result<()>,
    observe: &mut dyn FnMut(crate::adapters::interpretation::RecordInterpretation) -> Result<()>,
    replay: &mut crate::adapters::interpretation::Replay<'_>,
    visitors: Option<ReaderVisitors<'_, '_>>,
) -> Result<Scan> {
    let restart = Cell::new(None);
    let job = crate::read_model::JobControl {
        cancel: options.cancel.clone(),
        max_decoded_bytes: options.max_decoded_bytes,
        progress: None,
    };
    let mut decoded = crate::read_model::transport::Decoded::new(
        Box::new(BufReader::new(raw)),
        crate::read_model::Transport::from_path(&context.relative_path),
        &restart,
        &job,
        crate::read_model::ReadPhase::Framing,
    )?;
    let feed = visitors.map(|visitors| {
        decoded.on_frame = Some(Box::new(visitors.frame));
        crate::adapters::interpretation::ReaderFeed { restart: &restart, visit: visitors.visit }
    });
    use sha2::Digest;
    let stream = DecodedStream {
        reader: decoded,
        first: Default::default(),
        digest: (harness == crate::Harness::Codex).then(sha2::Sha256::new),
    };
    let mut input = BufReader::with_capacity(64 * 1024, stream);
    let mut report = if let Some(feed) = feed {
        crate::adapters::parse_for_pages(
            harness, &mut input, context, references, observe, feed, replay,
        )?
    } else if harness == crate::Harness::Codex {
        crate::adapters::codex::parse_rollout(
            &mut input,
            context,
            crate::adapters::codex::RolloutSink::Capture(references),
            observe,
            None,
            replay,
        )?
    } else {
        adapter(harness).parse_for_capture(&mut input, context, references, observe)?
    };
    // An encrypted body is kept as it is; nothing in it is read or framed.
    let (max_frame, first_line_complete, first) = if report.unknown_suffix.is_none()
        && report.identified_gap().is_none()
    {
        io::copy(&mut input, &mut io::sink())?;
        let stream = input.into_inner();
        report.decoded_digest = stream.digest.map(|hash| hex::encode(hash.finalize()));
        (Some(stream.reader.max_frame_bytes), stream.first.complete, Some(stream.first.finish()))
    } else {
        (None, false, None)
    };
    Ok(Scan {
        references: None,
        receipt: None,
        summary: None,
        gaps: None,
        encoded: None,
        key: None,
        first,
        report,
        max_frame,
        report_saved: false,
        occurrences: Vec::new(),
        first_line_complete,
        pages: None,
        staged: None,
    })
}

/// Prepare flat reader pages and the evidence report together before an ordered admission.
pub(super) fn scan_pages(
    archive: &Archive,
    source: &SourceRoot,
    file: &Artifact,
    id: &str,
    (raw, replay): (impl io::Read, &mut crate::adapters::interpretation::Replay<'_>),
    options: &BackupOptions,
    budget: &super::lanes::OutputBudget,
    cancelled: &dyn Fn() -> bool,
) -> Result<Box<Scan>> {
    let descriptor = crate::archive::descriptor(id, source, file)?;
    let job = crate::read_model::JobControl {
        cancel: options.cancel.clone(),
        max_decoded_bytes: options.max_decoded_bytes,
        progress: None,
    };
    let context = ParseContext {
        relative_path: file.relative_path.clone(),
        project_hint: file.project_hint.clone(),
        max_record_bytes: options.max_record_bytes,
    };
    let mut scanned = None;
    let mut occurrences = Vec::new();
    let mut unread = Vec::new();
    let mut pages =
        archive.capture_pages(descriptor, &job, budget, |visit, frame, classified| {
            let result = scan_input(
                raw,
                source.harness,
                &context,
                options,
                &mut |ordinal, refs| {
                    if !refs.is_empty() {
                        budget.charge(
                            refs.iter()
                                .map(|r| {
                                    r.kind.len()
                                        + r.target.len()
                                        + std::mem::size_of::<crate::Reference>()
                                })
                                .sum(),
                        )?;
                        occurrences.push((ordinal, refs));
                    }
                    Ok(())
                },
                &mut |row| {
                    if cancelled() {
                        return Err(Error::Cancelled);
                    }
                    if let Some(gap) = crate::archive::parse_gaps::unread(&row) {
                        budget.charge(32)?;
                        unread.push(gap);
                    }
                    classified(row)
                },
                replay,
                Some(ReaderVisitors { visit, frame }),
            )?;
            if result.report.identified_gap().is_some() || result.report.unknown_suffix.is_some() {
                return Err(Error::Unsupported("partial native stream".into()));
            }
            let report = crate::read_model::ScanReport {
                physical_records: result.report.physical_records.unwrap_or_default(),
                max_frame_bytes: result.max_frame.unwrap_or_default(),
                decoded_bytes: 0,
                objects: result.report.event_count,
                coverage: crate::read_model::Coverage::Complete,
            };
            scanned = Some(result);
            Ok(report)
        })?;
    let mut scan = scanned.expect("reader finished the supplied record stream");
    if let (Some(metadata), Some((digest, first))) = (&scan.report.session, scan.first.take()) {
        let mut key = adapter(source.harness).conversation_key(
            metadata,
            id,
            &file.relative_path,
            &digest,
            &first,
        );
        key.first_record_digest = digest;
        if key.relation.base_native_id.is_none()
            && key.relation.forked_from_native_id.is_none()
            && key.relation.fork_path.is_none()
            && scan.report.references.iter().all(|r| r.kind == "lineage")
            && occurrences.iter().all(|(_, refs)| refs.iter().all(|r| r.kind == "lineage"))
            && let Some(rows) = pages.summary_rows()
        {
            match crate::chats::NativeSummary::prepare(
                source.harness,
                id,
                metadata,
                &key,
                rows,
                unread.len(),
                &options.cancel,
            ) {
                Ok(summary) => {
                    budget.charge(summary.bytes())?;
                    scan.summary = Some(summary);
                }
                Err(Error::Unsupported(_) | Error::LimitExceeded(_)) => {}
                Err(error) => return Err(error),
            }
        }
        scan.key = Some(key);
    }
    let parser = parser_version(
        source.harness,
        options.max_record_bytes as u64,
        options.max_decoded_bytes,
        None,
    );
    let report = crate::archive::EncodedReport::new(&parser, &scan.report)?;
    budget.charge(report.bytes())?;
    scan.encoded = Some(report);
    if !scan.report.complete {
        scan.gaps = Some(crate::archive::parse_gaps::PreparedGaps::new(&scan.report, unread));
    }
    pages.collect_pieces();
    scan.pages = Some(pages);
    scan.occurrences = occurrences;
    Ok(Box::new(scan))
}

pub(super) fn parser_version(
    harness: crate::Harness,
    record: u64,
    decoded: u64,
    supplement: Option<&str>,
) -> String {
    let parser = match harness {
        // 15: every command Codex ran is a step of its own, with what it ran, how it went and
        // its time, not a result with no call. 16: a patch Codex could not apply failed and
        // changed no lines. Each time the saved sessions are read again in the background.
        crate::Harness::Codex => 16,
        // 10: a subagent's input steps leave the search index and the semantic passages too.
        // Reading the saved sessions again in the background replaces what an index holds.
        crate::Harness::Antigravity => 10,
        // 9: record kinds Claude Code added (data flow, request routes, reminders and notices,
        // model fallbacks), prompts typed in its desktop app and editor extensions, and other
        // agents' notes queued without a mode are read, not noted as unrecognized (user
        // 2026-12-19: 1,290 files noted). The saved sessions are read again in the background.
        crate::Harness::ClaudeCode => 9,
        // 8: the edits Devin files under a tool's result count. 9: a worker kept inside a
        // session is one more agent at work, and a rewritten node no longer ends a turn early.
        // Each time the saved sessions are read again in the background after the archive opens.
        crate::Harness::Devin => 9,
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
        Mode::Reparse(head, scan) => (Some(head), scan),
    };

    let revision = evidence.id;
    let force = reparse_at_head.is_some();
    check_cancel(options)?;
    if adapter(source.harness).needs_first_line_end()
        && !prepared.as_ref().is_some_and(|p| p.first_line_complete)
    {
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
    let mut prepared = prepared;
    if let Some(scan) = &mut prepared
        && scan.report.session.as_ref().is_some_and(|m| !m.native_id.is_empty())
    {
        let staged = if let Some(attempt) = scan.staged.take() {
            Some(attempt)
        } else if let Some(pages) = scan.pages.take() {
            if !scan.report_saved {
                archive.save_versioned_parse_report(revision, &parser_version, &scan.report)?;
                scan.report_saved = true;
            }
            let job = crate::read_model::JobControl {
                cancel: options.cancel.clone(),
                max_decoded_bytes: options.max_decoded_bytes,
                progress: None,
            };
            match archive.install_capture_pages(
                source_id,
                &parser_version,
                &context,
                &job,
                evidence.revision(archive)?,
                pages,
            ) {
                Ok(attempt) => attempt,
                Err(error)
                    if !force && crate::read_model::publication::can_defer_reader_work(&error) =>
                {
                    let attempt =
                        archive.prepare_at_input(source_id, evidence, &parser_version, false)?;
                    if let Some(token) = attempt {
                        if let Some(gaps) = scan.gaps.take() {
                            archive.save_prepared_gaps(&token, gaps)?;
                        }
                        let mut refs = crate::archive::ReferenceBatch::new(archive, Some(&token));
                        for (n, rows) in scan.occurrences.drain(..) {
                            refs.observe(n, rows)?;
                        }
                        refs.flush()?;
                        return Ok(Preparation::Ready(Box::new(Prepared {
                            report: scan.report.clone(),
                            attempt: Some((token, ReaderStage::AwaitingRebuild)),
                        })));
                    }
                    None
                }
                Err(error) => return Err(error),
            }
        } else {
            None
        };
        if let Some(attempt) = staged {
            if let Some(gaps) = scan.gaps.take() {
                archive.save_prepared_gaps(&attempt, gaps)?;
            }
            let mut refs = crate::archive::ReferenceBatch::new(archive, Some(&attempt));
            for (ordinal, references) in scan.occurrences.drain(..) {
                refs.observe(ordinal, references)?;
            }
            refs.flush()?;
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
        let _decoder = archive.jobs.enter_scan(&options.cancel)?;
        let raw =
            RetainedInput { reader: evidence.open(archive, None)?, error: read_error.clone() };
        scan_input(
            raw,
            source.harness,
            &context,
            options,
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
            &mut |visit| replay_source(evidence.open(archive, None)?, &context, options, visit),
            None,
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

/// Shared by inventory queries whose parse report is joined as p.
pub(super) const INTERPRETED_REPORT: &str = "(json_extract(p.report_json,'$.complete')=1 OR
    (json_extract(p.report_json,'$.unknown_suffix') IS NULL AND json_array_length(p.report_json,'$.diagnostics')>0))";

/// The proof pass uses the same decoder, native limits and cancellation as the consuming pass.
pub(super) fn replay_source(
    raw: impl io::Read,
    context: &ParseContext,
    options: &BackupOptions,
    visit: &mut crate::read_model::RecordVisitor<'_>,
) -> Result<bool> {
    let job = crate::read_model::JobControl {
        cancel: options.cancel.clone(),
        max_decoded_bytes: options.max_decoded_bytes,
        progress: None,
    };
    crate::adapters::interpretation::replay_complete(crate::read_model::scan_records(
        &mut BufReader::new(raw),
        crate::Harness::Codex,
        crate::read_model::Transport::from_path(&context.relative_path),
        context,
        &job,
        visit,
    ))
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
