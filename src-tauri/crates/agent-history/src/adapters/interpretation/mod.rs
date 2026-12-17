//! Interprets one bounded native record for publication. Only eligible text is
//! materialized here. Display, raw export and search own their separate lifetimes.
mod antigravity;
mod claude;
pub(crate) use claude::queued_prompt;
mod codex;
pub(crate) use crate::adapters::codex::user_content::injected as codex_injected;
pub(crate) use codex::replay::{Replay, unavailable as no_replay};
mod deepseek;
mod pi;
mod queued_prompts;
mod stream;
pub(crate) use stream::{Classifier, ReaderFeed, capture_records, records};

use crate::read_model::{RecordContext, RecordLocator};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Harnesses whose native JSONL formats supply the physical record contract.
pub fn supported(harness: crate::Harness) -> bool {
    matches!(
        harness,
        crate::Harness::ClaudeCode
            | crate::Harness::Codex
            | crate::Harness::Pi
            | crate::Harness::Devin
            | crate::Harness::Antigravity
            | crate::Harness::Deepseek
    )
}

/// Interpretation is orthogonal to storage integrity. Only the last three
/// variants contribute to the unread count of an authenticated source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Understood,
    KnownIgnorable,
    Opaque,
    Malformed,
    ResourceLimited,
}

impl Outcome {
    pub fn unread(self) -> bool {
        matches!(self, Self::Opaque | Self::Malformed | Self::ResourceLimited)
    }
}

/// Authorship of one native span, independent of display visibility.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum AuthoredClass {
    User,
    Agent,
    Thinking,
    Cold,
    Unread,
}

/// The number addresses the original native block. A mixed block can have
/// several spans with the same number. Cold and unread bytes stay in evidence.
#[derive(Debug)]
pub struct AuthoredPart {
    pub number: usize,
    pub class: AuthoredClass,
    pub text: Option<String>,
}

/// First decoded byte for which no complete record boundary could be proven.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct UnknownSuffix {
    pub decoded_offset: u64,
    pub next_ordinal: u64,
    pub resource_limited: bool,
}

impl UnknownSuffix {
    pub(crate) fn from_error(
        error: &crate::Error,
        decoded_offset: u64,
        next_ordinal: u64,
    ) -> Option<Self> {
        let resource_limited = match error {
            crate::Error::LimitExceeded(_) => true,
            crate::Error::NativeTransport(_) => false,
            _ => return None,
        };
        Some(Self { decoded_offset, next_ordinal, resource_limited })
    }
    pub(crate) fn diagnostic(self) -> &'static str {
        if self.resource_limited { "decoded_byte_limit" } else { "source_decompression_failed" }
    }
}

/// Exact record totals for a stream. Diagnostic examples can be discarded
/// independently. An unknown suffix never contributes to either count.
#[derive(Debug, Default)]
pub struct InterpretationSummary {
    pub physical_records: u64,
    pub unread_records: u64,
    pub unknown_suffix: Option<UnknownSuffix>,
}
impl InterpretationSummary {
    pub(crate) fn observe(&mut self, row: &RecordInterpretation) {
        self.physical_records += 1;
        self.unread_records += u64::from(row.outcome.unread());
    }
}

pub use crate::read_model::usage::Tokens;
/// A native meter sample. Codex totals are cumulative within their producing rollout.
#[derive(Debug)]
pub struct Accounting {
    pub tokens: Tokens,
    pub cumulative: bool,
    pub reasoning: Option<i64>,
}

/// A single framed record; its ordinal remains the ordering authority across turns.
#[derive(Debug)]
pub struct RecordInterpretation {
    pub locator: RecordLocator,
    pub context: RecordContext,
    pub outcome: Outcome,
    pub parts: Vec<AuthoredPart>,
    /// A human message made entirely of native media has no authored text span.
    pub(crate) media_only_prompt: bool,
    /// Physical counterpart and indices of inline images needed on its reader row.
    pub(crate) user_mirror: Option<(u64, Vec<usize>)>,
    /// UI path occurrences that still need file resolution after message pairing.
    pub(crate) codex_input_files: Vec<crate::adapters::codex::input_files::InputFile>,
    pub(crate) delivers_queued_prompt: bool,
    pub native_id: Option<String>,
    pub parent_id: Option<String>,
    /// Native response identity when multiple envelopes carry the same usage sample.
    pub response_id: Option<String>,
    pub accounting: Option<Accounting>,
    pub turn_id: Option<String>,
}

/// Empty text blocks may accompany media. An empty message by itself is not a prompt.
fn only_media<'a>(
    blocks: impl IntoIterator<Item = &'a Value>,
    media_types: &[&str],
    text_types: &[&str],
) -> bool {
    let mut has_media = false;
    for block in blocks {
        let Some(kind) = block["type"].as_str() else { return false };
        if media_types.contains(&kind) {
            has_media = true;
        } else if !(text_types.contains(&kind) && block["text"].as_str() == Some("")) {
            return false;
        }
    }
    has_media
}

impl RecordInterpretation {
    fn part(&mut self, number: usize, class: AuthoredClass, text: Option<&str>) {
        self.parts.push(AuthoredPart { number, class, text: text.map(str::to_owned) });
    }
    pub(crate) fn cold(&mut self, number: usize) {
        self.part(number, AuthoredClass::Cold, None);
    }
    /// Preserve block numbering even when the enclosing producer establishes
    /// that the entire message is injected or belongs to a tool.
    fn cold_content(&mut self, content: &Value) {
        if let Some(blocks) = content.as_array() {
            for n in 0..blocks.len() {
                self.cold(n);
            }
        } else {
            self.cold(0);
        }
    }
    fn ambiguous_content(&mut self, content: &Value) {
        if self.outcome != Outcome::Malformed {
            self.outcome = Outcome::Opaque;
        }
        self.cold_content(content);
    }
    pub(crate) fn unknown(&mut self, number: usize) {
        if self.outcome != Outcome::Malformed {
            self.outcome = Outcome::Opaque;
        }
        self.part(number, AuthoredClass::Unread, None);
    }
    pub(crate) fn text(&mut self, number: usize, class: AuthoredClass, value: &Value) {
        if let Some(s) = value.as_str() {
            self.part(number, class, Some(s));
        } else {
            self.invalid(number);
        }
    }
    fn invalid(&mut self, number: usize) {
        self.outcome = Outcome::Malformed;
        self.part(number, AuthoredClass::Unread, None);
    }
    fn meter(&mut self, (tokens, reasoning): (Option<Tokens>, Option<i64>), cumulative: bool) {
        self.accounting = tokens.map(|tokens| Accounting { tokens, reasoning, cumulative });
    }
}

fn string(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

/// A shell's command and remaining arguments have different authorship. An
/// encoded argument object is decoded only for a recognized native shell call.
fn command(row: &mut RecordInterpretation, n: usize, args: &Value, key: &str, argv: bool) {
    let parsed;
    let args = if let Some(json) = args.as_str() {
        let Ok(value) = serde_json::from_str::<Value>(json) else { return row.invalid(n) };
        parsed = value;
        &parsed
    } else {
        args
    };
    let command = &args[key];
    if let Some(s) = command.as_str() {
        row.part(n, AuthoredClass::Agent, Some(s));
    } else if argv
        && let Some(words) = command.as_array()
        && !words.is_empty()
        && words.iter().all(Value::is_string)
    {
        // For a shell wrapper the script is the command. With direct argv each
        // literal argument remains a separate span; no quoting is invented.
        if let [shell, flag, script] = words.as_slice()
            && matches!(
                shell.as_str().and_then(|s| s.rsplit('/').next()),
                Some("bash" | "sh" | "zsh")
            )
            && matches!(flag.as_str(), Some("-lc" | "-c"))
        {
            row.text(n, AuthoredClass::Agent, script);
        } else {
            for word in words {
                row.text(n, AuthoredClass::Agent, word);
            }
        }
    } else {
        row.invalid(n);
    }
    row.cold(n);
}

pub(crate) fn replay_complete(
    result: crate::Result<crate::read_model::ScanReport>,
) -> crate::Result<bool> {
    match result {
        Ok(_) => Ok(true),
        Err(crate::Error::NativeTransport(_) | crate::Error::LimitExceeded(_)) => Ok(false),
        Err(e) => Err(e),
    }
}
