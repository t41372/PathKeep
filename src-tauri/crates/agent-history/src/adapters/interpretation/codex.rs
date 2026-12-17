//! Resolve model-input provenance against native user events within a turn.
//! Repeated prompts are paired by occurrence, never deduplicated by term.
use super::*;
use crate::Result;
use crate::adapters::codex::user_content::{InputLabels, InputPart, image_envelope, injected};
use AuthoredClass::{Agent, Cold, Thinking, User};

mod pairing;
pub(super) mod replay;
mod user_images;
mod user_inputs;
use user_images::Images;
pub(super) use user_inputs::{Producer, UserInputs};

fn content(row: &mut RecordInterpretation, v: &Value, role: AuthoredClass, model: bool) {
    let Some(blocks) = v.as_array() else { return row.invalid(0) };
    if role == User {
        let text_types: &[&str] = if model { &["input_text"] } else { &["Text", "text"] };
        // Native image delimiters are structural. A lone literal tag is still user text.
        let content = blocks.iter().enumerate().filter_map(|(n, block)| {
            let delimiter = model
                && block["type"] == "input_text"
                && (image_envelope(&blocks[n..]) || (n >= 2 && image_envelope(&blocks[n - 2..])));
            (!delimiter).then_some(block)
        });
        row.media_only_prompt = only_media(
            content,
            &["image", "input_image", "local_image", "input_audio", "local_audio", "audio"],
            text_types,
        );
    }
    let mut n = 0;
    while n < blocks.len() {
        if model && role == User && image_envelope(&blocks[n..]) {
            for part in n..n + 3 {
                row.cold(part);
            }
            n += 3;
            continue;
        }
        let b = &blocks[n];
        match b["type"].as_str() {
            Some("input_text") if model && role == User => row.text(n, role, &b["text"]),
            Some("output_text") if model && role == Agent => row.text(n, role, &b["text"]),
            Some("Text" | "text") if !model => row.text(n, role, &b["text"]),
            Some(
                "input_image" | "image" | "local_image" | "input_audio" | "local_audio" | "mention"
                | "skill",
            ) => row.cold(n),
            Some(_) => row.unknown(n),
            None => row.invalid(n),
        }
        n += 1;
    }
}

fn reasoning(row: &mut RecordInterpretation, item: &Value, completed: bool) {
    let mut n = 0;
    for (field, block_type) in if completed {
        [("summary_text", "summary_text"), ("raw_content", "reasoning_text")]
    } else {
        [("summary", "summary_text"), ("content", "reasoning_text")]
    } {
        if let Some(blocks) = item[field].as_array() {
            for b in blocks {
                if completed && b.is_string() {
                    row.text(n, Thinking, b)
                } else if b["type"] == block_type {
                    row.text(n, Thinking, &b["text"])
                } else {
                    row.unknown(n)
                }
                n += 1;
            }
        } else if completed && item[field].is_string() {
            row.text(n, Thinking, &item[field]);
            n += 1;
        } else if !item[field].is_null() {
            row.invalid(n);
            n += 1;
        }
    }
    if item.get("encrypted_content").is_some() {
        row.cold(n);
    }
}

pub(super) fn classify(row: &mut RecordInterpretation, v: &Value, child: bool) -> Option<Producer> {
    let p = &v["payload"];
    let outer = v["type"].as_str();
    let kind = p["type"].as_str();
    match (outer, kind) {
        (
            Some(
                "turn_context"
                | "compacted"
                | "token_usage_record"
                | "world_state"
                | "inter_agent_communication_metadata",
            ),
            _,
        ) => row.cold(0),
        (Some("session_meta"), _) => {
            if p["id"].as_str().is_none_or(str::is_empty) {
                row.invalid(0);
            } else if p
                .get("history_mode")
                .is_some_and(|v| !matches!(v.as_str(), Some("paginated" | "legacy")))
            {
                row.unknown(0);
            } else {
                row.cold(0);
            }
        }
        (Some("realtime_item"), Some("realtime_session_started" | "realtime_session_closed")) => {
            row.cold(0)
        }
        (Some("realtime_item"), Some("transcript_segment")) => match p["role"].as_str() {
            Some("user") if child => row.cold(0),
            Some("user") => row.text(0, User, &p["text"]),
            Some("assistant") => row.text(0, Agent, &p["text"]),
            _ => row.unknown(0),
        },
        (Some("response_item"), Some("message")) => match p["role"].as_str() {
            Some("user") if child => row.cold_content(&p["content"]),
            Some("user") if let Some(labels) = InputLabels::read(p) => {
                let Some(blocks) = p["content"].as_array() else {
                    row.invalid(0);
                    return None;
                };
                let mut supplied = false;
                let mut media = false;
                let mut fallback = Vec::new();
                for (n, block) in blocks.iter().enumerate() {
                    match labels.part(n) {
                        InputPart::Text => {
                            supplied = true;
                            row.text(n, User, &block["text"]);
                        }
                        InputPart::LegacyText => {
                            fallback.push(n);
                            row.text(n, User, &block["text"]);
                        }
                        InputPart::Media => {
                            supplied = true;
                            media = true;
                            row.cold(n);
                        }
                        InputPart::LegacyMedia => {
                            media = true;
                            row.cold(n);
                        }
                        InputPart::Context => row.cold(n),
                        InputPart::Unknown => row.unknown(n),
                    }
                }
                row.media_only_prompt = media
                    && !row.parts.iter().any(|p| p.text.as_ref().is_some_and(|s| !s.is_empty()));
                if supplied {
                    let images = if media {
                        Images::prepared(blocks, Some(&labels))
                    } else {
                        Default::default()
                    };
                    return Some(Producer::Labeled { images, fallback, media });
                }
                return (!fallback.is_empty()).then(|| {
                    Producer::Model(if media {
                        Images::prepared(blocks, Some(&labels))
                    } else {
                        Default::default()
                    })
                });
            }
            Some("user") if p.get("source").is_some() || p.get("provenance").is_some() => {
                // These model-item producer fields are outside the supported protocol.
                row.ambiguous_content(&p["content"]);
            }
            Some("user")
                if p["content"].as_array().is_some_and(|blocks| {
                    blocks.iter().any(|b| {
                        b["type"] == "input_text" && b["text"].as_str().is_some_and(injected)
                    })
                }) =>
            {
                row.cold_content(&p["content"]);
            }
            Some("user") => {
                content(row, &p["content"], User, true);
                // Fully injected model records need no corroboration and cannot
                // exhaust the pending-user budget.
                return row.parts.iter().any(|p| p.class == User).then(|| {
                    let blocks =
                        p["content"].as_array().expect("user spans come from a content array");
                    Producer::Model(Images::prepared(blocks, None))
                });
            }
            Some("assistant") => content(row, &p["content"], Agent, true),
            Some("developer" | "system" | "tool") => row.cold_content(&p["content"]),
            _ => row.ambiguous_content(&p["content"]),
        },
        (Some("response_item"), Some("function_call")) => match p["name"].as_str() {
            Some("shell") => command(row, 0, &p["arguments"], "command", true),
            Some("exec_command") => command(row, 0, &p["arguments"], "cmd", false),
            Some(_) => row.cold(0),
            None => row.invalid(0),
        },
        (Some("response_item"), Some("local_shell_call")) => {
            let action = &p["action"];
            if action["type"] == "exec" {
                command(row, 0, action, "command", true)
            } else {
                row.unknown(0)
            }
        }
        (Some("response_item"), Some("agent_message" | "additional_tools")) => {
            row.cold_content(&p["content"])
        }
        (Some("response_item"), Some("reasoning")) => reasoning(row, p, false),
        (
            Some("response_item"),
            Some(
                "function_call_output"
                | "custom_tool_call"
                | "custom_tool_call_output"
                | "tool_search_call"
                | "tool_search_output"
                | "configuration_update"
                | "web_search_call"
                | "image_generation_call"
                | "compaction"
                | "ghost_snapshot",
            ),
        ) => row.cold(0),
        (Some("event_msg"), Some("user_message")) if child => row.cold(0),
        (Some("event_msg"), Some("user_message")) => {
            row.media_only_prompt = p.get("source").is_none()
                && p.get("provenance").is_none()
                && (p["message"].is_null() || p["message"] == "")
                && (["images", "audio", "local_images", "local_audio", "file_ids"].iter().any(
                    |key| {
                        p[key].as_array().is_some_and(|a| {
                            a.iter().any(|v| v.as_str().is_some_and(|s| !s.is_empty()))
                        })
                    },
                ) || p["audio_references"].as_array().is_some_and(|refs| {
                    refs.iter().any(|v| {
                        ["file_id", "audio_url"]
                            .iter()
                            .any(|key| v[key].as_str().is_some_and(|s| !s.is_empty()))
                    })
                }));
            row.text(0, User, &p["message"]);
            return Some(Producer::Ui(Default::default()));
        }
        (Some("event_msg"), Some("agent_message")) => row.text(0, Agent, &p["message"]),
        (Some("event_msg"), Some("agent_reasoning" | "agent_reasoning_raw_content")) => {
            row.text(0, Thinking, &p["text"])
        }
        (Some("event_msg"), Some("item_completed")) => {
            let item = &p["item"];
            match item["type"].as_str() {
                Some("UserMessage") if child => row.cold_content(&item["content"]),
                Some("UserMessage") => {
                    content(row, &item["content"], User, false);
                    row.media_only_prompt &=
                        item.get("source").is_none() && item.get("provenance").is_none();
                    return Some(Producer::Ui(Images::displayed(&item["content"])));
                }
                Some("AgentMessage") => content(row, &item["content"], Agent, false),
                Some("Reasoning") => reasoning(row, item, true),
                Some(
                    "FunctionCallOutput"
                    | "CommandExecution"
                    | "McpToolCall"
                    | "DynamicToolCall"
                    | "EnteredReviewMode"
                    | "ExitedReviewMode"
                    | "Plan"
                    | "WebSearch"
                    | "ImageView"
                    | "ImageGeneration"
                    | "ContextCompaction"
                    | "FileChange"
                    | "Extension"
                    | "SubAgentActivity"
                    | "CollabAgentToolCall",
                ) => row.cold(0),
                Some(_) => row.unknown(0),
                None => row.invalid(0),
            }
        }
        (Some("event_msg"), Some("token_count")) => {
            row.meter(
                (
                    crate::adapters::codex::counter(&p["info"]["total_token_usage"]),
                    p["info"]["total_token_usage"]["reasoning_output_tokens"].as_i64(),
                ),
                true,
            );
            row.cold(0);
        }
        (
            Some("event_msg"),
            Some(
                "thread_settings_applied"
                | "agent_message_delta"
                | "agent_reasoning_delta"
                | "task_started"
                | "task_complete"
                | "turn_started"
                | "turn_complete"
                | "turn_aborted"
                | "context_compacted"
                | "item_started"
                | "exec_command_begin"
                | "exec_command_end"
                | "mcp_tool_call_begin"
                | "mcp_tool_call_end"
                | "image_generation_end"
                | "patch_apply_end"
                | "patch_apply_begin"
                | "warning"
                | "error"
                | "thread_rolled_back",
            ),
        ) => row.cold(0),
        (None, _) | (Some("event_msg" | "response_item"), None) => row.invalid(0),
        _ => row.unknown(0),
    }
    None
}

/// Native response items can be followed by a UI copy. Bind only adjacent
/// observations of the same role, compatible ID and complete authored parts.
#[derive(Default)]
pub(super) struct ResponseMirror {
    next_ordinal: u64,
    id: Option<String>,
    spans: std::collections::VecDeque<[u8; 32]>,
}

impl ResponseMirror {
    pub fn observe(&mut self, row: &mut RecordInterpretation, v: &Value) {
        let native = v["type"] == "response_item"
            && matches!(v["payload"]["type"].as_str(), Some("message" | "reasoning"));
        let ui = v["type"] == "event_msg"
            && self.next_ordinal == row.locator.ordinal.0
            && self.id.as_ref().zip(row.native_id.as_ref()).is_none_or(|(a, b)| a == b);
        if row.outcome != Outcome::Understood || !(native || ui && !self.spans.is_empty()) {
            self.spans.clear();
            return;
        }
        let spans =
            row.parts.iter().filter(|p| matches!(p.class, Agent | Thinking)).filter_map(span_hash);
        if native {
            self.spans.clear();
            self.spans.extend(spans);
            self.id.clone_from(&row.native_id);
        } else {
            let mut count = 0;
            for hash in spans {
                if self.spans.get(count) != Some(&hash) {
                    self.spans.clear();
                    return;
                }
                count += 1;
            }
            if count == 0 {
                self.spans.clear();
                return;
            }
            self.spans.drain(..count);
            for p in &mut row.parts {
                p.class = Cold;
                p.text = None;
            }
        }
        self.next_ordinal = row.locator.ordinal.0 + 1;
    }
}

fn span_hash(p: &AuthoredPart) -> Option<[u8; 32]> {
    use sha2::{Digest, Sha256};
    let text = p.text.as_ref()?;
    let mut hash = Sha256::new();
    hash.update([match p.class {
        User => 1,
        Agent => 2,
        Thinking => 3,
        _ => return None,
    }]);
    hash.update(text.as_bytes());
    Some(hash.finalize().into())
}

#[derive(Clone, Copy)]
pub(super) struct RolloutHeader {
    pub supported: bool,
    pub child: bool,
}
impl RolloutHeader {
    pub fn read(p: &Value) -> Self {
        Self {
            supported: p
                .get("history_mode")
                .is_none_or(|v| matches!(v.as_str(), Some("legacy" | "paginated"))),
            child: p["source"].get("subagent").is_some() || p["parent_thread_id"].is_string(),
        }
    }
}
pub(super) fn advance_turn(current: &mut Option<String>, v: &Value) -> bool {
    let p = &v["payload"];
    let turn = p["turn_id"].as_str().or_else(|| {
        (v["type"] == "response_item" && p["type"] == "message" && p["role"] == "user")
            .then(|| p.pointer("/internal_chat_message_metadata_passthrough/turn_id")?.as_str())
            .flatten()
    });
    let new_turn = match (current.as_deref(), turn) {
        (Some(previous), Some(current)) => previous != current,
        _ => v["type"] == "turn_context",
    };
    let changed = v["type"] == "session_meta" || new_turn;
    if changed || current.is_none() {
        *current = turn.map(str::to_owned);
    }
    changed
}
