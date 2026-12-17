//! Frame counters advance only after a delimiter or an authenticated end of input.
//! Consumer and evidence errors propagate independently of native decoding limits.
use super::*;
use crate::{
    Diagnostic, Harness, ParseContext, Result,
    adapters::common,
    read_model::{DecodedOffset, PhysicalOrdinal, RecordCoverage},
};
use std::io::BufRead;

#[derive(Default)]
pub(crate) struct Stats {
    pub physical_records: u64,
    pub emitted_records: u64,
    pub unread_records: u64,
    pub complete: bool,
    pub understood_object: bool,
    pub unterminated_tail: bool,
    pub unknown_suffix: Option<UnknownSuffix>,
}

pub(crate) fn records(
    harness: Harness,
    input: &mut dyn BufRead,
    context: &ParseContext,
    emit: &mut dyn FnMut(Value, u64) -> Result<()>,
    observe: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    issues: &mut Vec<Diagnostic>,
) -> Result<Stats> {
    capture_records(harness, input, context, emit, observe, issues, None, &mut no_replay)
}

/// Framing supplies a reader row before classification can settle it or an earlier prompt.
pub(crate) struct ReaderFeed<'a, 'v> {
    pub restart: &'a std::cell::Cell<Option<crate::read_model::FrameStart>>,
    pub visit: &'a mut crate::read_model::RecordVisitor<'v>,
}

pub(crate) fn capture_records(
    harness: Harness,
    input: &mut dyn BufRead,
    context: &ParseContext,
    emit: &mut dyn FnMut(Value, u64) -> Result<()>,
    observe: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    issues: &mut Vec<Diagnostic>,
    mut feed: Option<ReaderFeed<'_, '_>>,
    replay: &mut Replay<'_>,
) -> Result<Stats> {
    if context.max_record_bytes == 0 {
        return Err(crate::Error::InvalidInput("record byte limit must be positive".into()));
    }
    let mut stats = Stats { complete: true, ..Default::default() };
    let mut summary = InterpretationSummary::default();
    let mut samples = Vec::new();
    let mut understood_object = false;
    let mut first_opaque = None;
    let mut first_invalid = None;
    let mut first_limited = None;
    let mut visit = |row: RecordInterpretation| {
        summary.observe(&row);
        understood_object |= row.outcome == Outcome::Understood;
        if row.outcome.unread() && row.locator.coverage == RecordCoverage::Object {
            let first = match row.outcome {
                Outcome::ResourceLimited => &mut first_limited,
                Outcome::Malformed => &mut first_invalid,
                _ => &mut first_opaque,
            };
            let (ordinal, count) = first.get_or_insert((row.locator.ordinal.0, 0u64));
            *ordinal = (*ordinal).min(row.locator.ordinal.0);
            *count += 1;
        }
        observe(row)
    };
    let mut version = RecordContext::new(harness);
    let mut offset = 0;
    let mut bytes = Vec::new();
    let mut classifier = Classifier::default();
    loop {
        let start = match &feed {
            Some(feed) => input.fill_buf().map(|_| feed.restart.get()),
            None => Ok(None),
        };
        let mut frame = None;
        let line = match start.and_then(|start| {
            frame = start;
            common::read_line(input, &mut bytes, context.max_record_bytes)
        }) {
            Ok(Some(l)) => l,
            Ok(None) => break,
            Err(io) => {
                let cause = crate::read_model::transport::read_error(io);
                let Some(suffix) =
                    UnknownSuffix::from_error(&cause, offset, stats.physical_records)
                else {
                    return Err(cause);
                };
                stats.unknown_suffix = Some(suffix);
                common::record_issue(issues, context, stats.physical_records, suffix.diagnostic());
                break;
            }
        };
        let n = stats.physical_records;
        stats.physical_records += 1;
        stats.unterminated_tail = !line.terminated;
        let (value, coverage) = match line.object(&bytes, n) {
            Ok(Some(v)) => (Some(v), RecordCoverage::Object),
            Ok(None) => (None, RecordCoverage::Blank),
            Err(code) => {
                common::record_issue(&mut samples, context, n, code);
                let coverage = RecordCoverage::from_issue(code);
                (None, coverage)
            }
        };
        if let Some(v) = &value {
            version.header(v, PhysicalOrdinal(n), stats.emitted_records == 0);
        }
        let locator = RecordLocator {
            owner: None,
            start: DecodedOffset(offset),
            length: line.length,
            ordinal: PhysicalOrdinal(n),
            frame,
            coverage,
        };
        offset += line.length;
        if let Some(feed) = &mut feed {
            (feed.visit)(locator.clone(), &version, value.as_ref())?;
        }
        classifier.record_with_replay(
            locator,
            &version,
            value.as_ref(),
            &context.relative_path,
            replay,
            &mut visit,
        )?;
        if let Some(v) = value {
            version.advance(&v, PhysicalOrdinal(n));
            emit(v, n)?;
            stats.emitted_records += 1;
        }
    }
    classifier.finish(stats.unknown_suffix.is_none(), &mut visit)?;
    for (first, code) in [
        (first_invalid, "record-invalid"),
        (first_opaque, "record-unrecognized"),
        (first_limited, "provenance_byte_limit"),
    ] {
        if let Some((ordinal, count)) = first {
            common::push_diagnostic(
                issues,
                Diagnostic {
                    omitted_warnings: Vec::new(),
                    code: code.into(),
                    path: Some(context.relative_path.clone()),
                    ordinal: Some(ordinal),
                    detail: Some(count.to_string()),
                },
            );
        }
    }
    for issue in samples {
        common::push_diagnostic(issues, issue);
    }
    stats.understood_object = understood_object;
    stats.unread_records = summary.unread_records;
    stats.complete = summary.unread_records == 0 && stats.unknown_suffix.is_none();
    Ok(stats)
}

/// Classify either a decoded adapter stream or archive-bound locators. This state
/// belongs to one physical revision and is discarded at EOF.
#[derive(Default)]
pub(crate) struct Classifier {
    users: codex::UserInputs,
    queued: queued_prompts::QueuedPrompts,
    mirror: codex::ResponseMirror,
    next_seq: u64,
    codex_header: Option<codex::RolloutHeader>,
    saw_object: bool,
    codex_turn: Option<String>,
}
impl Classifier {
    pub(crate) fn record(
        &mut self,
        locator: RecordLocator,
        version: &RecordContext,
        value: Option<&Value>,
        path: &str,
        visit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        self.record_with_replay(locator, version, value, path, &mut no_replay, visit)
    }
    pub(crate) fn record_with_replay(
        &mut self,
        locator: RecordLocator,
        version: &RecordContext,
        value: Option<&Value>,
        path: &str,
        replay: &mut Replay<'_>,
        visit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        let outcome = match locator.coverage {
            RecordCoverage::Object => Outcome::Understood,
            RecordCoverage::Blank => Outcome::KnownIgnorable,
            RecordCoverage::Oversized => Outcome::ResourceLimited,
            _ => Outcome::Malformed,
        };
        let mut row = RecordInterpretation::new(locator, version, outcome);
        let mut producer = None;
        if let Some(v) = value {
            match version {
                RecordContext::Codex => {
                    row.codex_input_files =
                        crate::adapters::codex::input_files::InputFile::in_record(v);
                    let p = &v["payload"];
                    if codex::advance_turn(&mut self.codex_turn, v) {
                        self.users.next_turn(visit)?;
                    }
                    row.turn_id = self.codex_turn.clone();
                    let item = if p["type"] == "item_completed" { &p["item"] } else { p };
                    row.native_id = string(&item["id"]);
                    row.parent_id = string(&item["call_id"]);
                    if v["type"] == "session_meta" && self.codex_header.is_none() {
                        self.codex_header = Some(codex::RolloutHeader::read(p));
                    }
                    if self.codex_header.is_some_and(|h| !h.supported) {
                        row.unknown(0);
                    } else {
                        producer = codex::classify(
                            &mut row,
                            v,
                            self.codex_header.is_some_and(|h| h.child),
                        );
                    }
                    self.mirror.observe(&mut row, v);
                }
                RecordContext::Claude => {
                    self.saw_object = true;
                    let queued = claude::classify_delivery(&mut row, v, path);
                    return self.queued.record(row, queued, visit);
                }
                RecordContext::Pi { .. } => {
                    pi::classify(&mut row, v);
                    if self.saw_object && v["type"] == "session" {
                        row.outcome = Outcome::Malformed;
                    }
                }
                RecordContext::Devin(layout) => {
                    crate::adapters::devin::classify(&mut row, layout, v)
                }
                RecordContext::Antigravity => antigravity::classify(&mut row, v),
                RecordContext::Deepseek { version } => {
                    deepseek::classify(&mut row, v);
                    if v["type"] == "session" && row.locator.ordinal.0 != 0 {
                        row.outcome = Outcome::Malformed;
                    }
                    if matches!(version, Some(1..=4)) && v["type"] != "session" {
                        let seq = v["seq"].as_u64();
                        if seq != Some(self.next_seq) {
                            row.outcome = Outcome::Malformed;
                        }
                        self.next_seq = seq.unwrap_or(self.next_seq).saturating_add(1);
                    }
                }
                _ => unreachable!("document adapters own their framing"),
            }
            self.saw_object = true;
        } else if outcome.unread() {
            row.part(0, AuthoredClass::Unread, None);
        }
        if let Some(p) = producer {
            self.users.push(p, row, replay, visit)?;
        } else {
            visit(row)?;
        }
        Ok(())
    }
    pub(crate) fn finish(
        &mut self,
        complete: bool,
        visit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        self.queued.finish(visit)?;
        self.users.finish(complete, visit)
    }
}

impl RecordInterpretation {
    pub(super) fn new(locator: RecordLocator, version: &RecordContext, outcome: Outcome) -> Self {
        Self {
            locator,
            context: version.clone(),
            outcome,
            parts: vec![],
            media_only_prompt: false,
            user_mirror: None,
            codex_input_files: Vec::new(),
            delivers_queued_prompt: false,
            native_id: None,
            parent_id: None,
            response_id: None,
            turn_id: None,
            accounting: None,
        }
    }
}
