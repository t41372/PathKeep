//! Resolve model-input provenance against native user events within a turn.
//! Repeated prompts are paired by occurrence, never deduplicated by term.
use super::*;
use crate::Result;
use AuthoredClass::{Agent, Cold, Thinking, User};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Producer {
    Model,
    Ui,
}

pub(crate) fn injected(text: &str) -> bool {
    let s = text.trim_start();
    [
        "environment_context",
        "turn_aborted",
        "external_codex_apps_open_page",
        "recommended_plugins",
        "permissions",
        "permissions instructions",
        "developer_instructions",
        "user_instructions",
        "hook_context",
        "skill",
        "subagent_notification",
    ]
    .iter()
    .any(|tag| s.starts_with(&format!("<{tag}>")) && s.contains(&format!("</{tag}>")))
        || (s.starts_with("<user_action>")
            && s.contains("<context>User initiated a review task")
            && s.contains("<action>review</action>")
            && s.trim_end().ends_with("</user_action>"))
        || (s.starts_with("# AGENTS.md instructions for ")
            && s.contains("\n<INSTRUCTIONS>")
            && s.contains("</INSTRUCTIONS>"))
}

/// A literal tag typed by a person is text. Only the native triple around
/// an actual image block proves these two model-input spans are delimiters.
fn image_envelope(blocks: &[Value]) -> bool {
    let [open, image, close, ..] = blocks else { return false };
    if open["type"] != "input_text"
        || image["type"] != "input_image"
        || close["type"] != "input_text"
        || close["text"].as_str() != Some("</image>")
    {
        return false;
    }
    open["text"].as_str().is_some_and(|s| {
        s == "<image>"
            || s.strip_prefix("<image name=").and_then(|name| name.strip_suffix('>')).is_some()
    })
}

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
                return row.parts.iter().any(|p| p.class == User).then_some(Producer::Model);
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
            return Some(Producer::Ui);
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
                    return Some(Producer::Ui);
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

#[derive(Default)]
pub(super) struct UserInputs {
    pending: Vec<(u64, Producer, RecordInterpretation)>,
    turn: u64,
    bytes: usize,
    limited: bool,
    has_ui: bool,
}

impl UserInputs {
    pub fn push(
        &mut self,
        producer: Producer,
        mut row: RecordInterpretation,
        emit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        self.has_ui |= producer == Producer::Ui;
        // The pending queue owns classified spans, not the rollout's base64 images.
        self.bytes += row.parts.capacity() * std::mem::size_of::<AuthoredPart>()
            + row.parts.iter().filter_map(|p| p.text.as_ref()).map(String::capacity).sum::<usize>();
        if self.bytes > 16 * 1024 * 1024 || self.pending.len() >= 256 {
            self.limited = true;
        }
        if self.limited {
            for (_, p, mut r) in self.pending.drain(..) {
                if p == Producer::Model {
                    withhold(&mut r, true);
                    r.outcome = Outcome::ResourceLimited;
                }
                emit(r)?;
            }
            if producer == Producer::Model {
                withhold(&mut row, true);
                row.outcome = Outcome::ResourceLimited;
            }
            return emit(row);
        }
        self.pending.push((self.turn, producer, row));
        Ok(())
    }
    pub fn next_turn(
        &mut self,
        emit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        self.turn += 1;
        // Until a UI producer is observed, response-only rollouts and a preamble
        // of injected model input are indistinguishable. EOF settles that case.
        if self.has_ui || self.limited {
            let has_ui = self.has_ui;
            self.finish(true, emit)?;
            self.has_ui = has_ui;
        }
        Ok(())
    }

    pub fn finish(
        &mut self,
        complete: bool,
        emit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        let mut turn = std::mem::take(self);
        // Match each native message at most once. The queue has a fixed upper bound.
        let fingerprints: Vec<_> =
            turn.pending.iter().map(|(_, _, row)| fingerprint(row)).collect();
        let mut matched = vec![false; turn.pending.len()];
        for i in 0..turn.pending.len() {
            let (turn_id, producer, model) = &turn.pending[i];
            if *producer != Producer::Model || !model.parts.iter().any(|p| p.class == User) {
                continue;
            }
            let counterpart =
                turn.pending.iter().enumerate().position(|(j, (other_turn, p, _))| {
                    *p == Producer::Ui
                        && turn_id == other_turn
                        && !matched[j]
                        && fingerprints[i] == fingerprints[j]
                });
            if let Some(j) = counterpart {
                matched[j] = true;
                withhold(&mut turn.pending[j].2, false);
            } else if turn.has_ui || !complete {
                withhold(&mut turn.pending[i].2, true);
            }
        }
        for (_, _, row) in turn.pending {
            emit(row)?;
        }
        Ok(())
    }
}

fn withhold(row: &mut RecordInterpretation, uncertain: bool) {
    row.media_only_prompt = false;
    for p in &mut row.parts {
        if p.class == User {
            p.class = Cold;
            p.text = None;
            if uncertain {
                row.outcome = Outcome::Opaque;
            }
        }
    }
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

/// Legacy user_message flattens text inputs with no separator. IDs on the
/// UI and model representations are independently generated.
fn fingerprint(row: &RecordInterpretation) -> Option<[u8; 32]> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut texts = row.parts.iter().filter(|p| p.class == User).filter_map(|p| p.text.as_deref());
    hash.update(texts.next()?.as_bytes());
    for text in texts {
        hash.update(text.as_bytes());
    }
    Some(hash.finalize().into())
}
