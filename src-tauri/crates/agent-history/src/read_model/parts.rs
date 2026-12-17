//! Classifies readable native content for a reader. The public event's legacy
//! searchable text remains the export contract; raw payloads preserve opaque fields.
use super::RecordContext;
use crate::{NativeEvent, adapters::common};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Allows a reader to collapse a call or reasoning without hiding the reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartKind {
    Text,
    Thinking,
    CallInput,
    CallResult,
}
/// One independently displayable piece of a native record, in source order.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecordPart {
    pub omitted: Option<Omitted>,
    /// Native block before the display walk skips empty or opaque siblings.
    #[serde(skip)]
    pub(crate) block: Option<usize>,
    /// Mixed Codex input can contain a legacy block whose authorship is settled later in the rollout.
    #[serde(skip)]
    pub(crate) needs_user_span: bool,
    /// Start of the serialized argument within a call's display text.
    #[serde(skip)]
    pub(crate) arguments: Option<usize>,
    pub kind: PartKind,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Omitted {
    pub bytes: u64,
    pub label: Option<String>,
}

impl RecordPart {
    pub fn new(kind: PartKind, text: String) -> Self {
        Self { kind, text, needs_user_span: false, omitted: None, block: Some(0), arguments: None }
    }
}

/// Inline media share the existing attachment chip and lazy byte reader.
pub(crate) fn media_block(block: &Value) -> bool {
    matches!(block["type"].as_str(), Some("image" | "input_image" | "audio" | "video" | "file"))
}

pub(crate) fn render(context: &RecordContext, event: &NativeEvent) -> Vec<RecordPart> {
    use crate::adapters::{claude, codex, deepseek, pi, session_json};
    match context {
        RecordContext::Devin(_) => crate::adapters::devin::parts(event),
        RecordContext::Antigravity => content(&event.payload["message"]["content"], PartKind::Text),
        RecordContext::Claude => claude::parts(event),
        RecordContext::Codex => codex::parts(event),
        RecordContext::Pi { .. } => pi::parts(event),
        RecordContext::Deepseek { version } => deepseek::parts(event, *version),
        RecordContext::Continue => session_json::parts(event, true),
        RecordContext::Cline | RecordContext::RooCode => session_json::parts(event, false),
    }
}

/// The caller selects a documented native content slot. Opaque metadata never enters this walk.
pub(crate) fn content(value: &Value, default: PartKind) -> Vec<RecordPart> {
    use PartKind::*;
    let mut parts = Vec::new();
    match value {
        Value::Array(blocks) => {
            for (number, block) in blocks.iter().enumerate() {
                let start = parts.len();
                match block["type"].as_str() {
                    Some("tool_use") => call(&mut parts, block, "input"),
                    Some("toolCall" | "tool-call") => call(&mut parts, block, "arguments"),
                    Some("thinking" | "reasoning" | "reasoning_text") => {
                        push(&mut parts, Thinking, common::text(block))
                    }
                    Some("tool_result" | "tool-result") => {
                        push(&mut parts, CallResult, common::text(&block["content"]))
                    }
                    _ => push(&mut parts, default, common::text(block)),
                }
                if let Some(part) = parts.get_mut(start) {
                    part.block = Some(number);
                }
            }
        }
        Value::String(text) => push(&mut parts, default, text.clone()),
        _ => {}
    }
    parts
}

pub(crate) fn single(kind: PartKind, text: &str) -> Vec<RecordPart> {
    let mut parts = Vec::new();
    push(&mut parts, kind, text.into());
    parts
}
pub(crate) fn call(parts: &mut Vec<RecordPart>, value: &Value, field: &str) {
    named_call(parts, value["name"].as_str().unwrap_or_default(), value.get(field));
}
pub(crate) fn named_call(parts: &mut Vec<RecordPart>, name: &str, args: Option<&Value>) {
    let mut text = name.to_owned();
    let mut arguments = None;
    if let Some(args) = args {
        if !text.is_empty() {
            text.push('\n')
        }
        arguments = Some(text.len());
        if let Some(args) = args.as_str() {
            text.push_str(args)
        } else {
            text.push_str(&args.to_string())
        }
    }
    if !text.is_empty() {
        let mut part = RecordPart::new(PartKind::CallInput, text);
        part.arguments = arguments;
        parts.push(part);
    }
}
pub(crate) fn push(parts: &mut Vec<RecordPart>, kind: PartKind, text: String) {
    if !text.is_empty() {
        parts.push(RecordPart::new(kind, text))
    }
}

/// A window or continuation may end only between UTF-8 characters.
pub(crate) fn prefix_len(text: &str, budget: usize) -> usize {
    let mut end = text.len().min(budget);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    end
}
