//! Payload-dependent observations for replaying one native record. Ownership,
//! turn boundaries, inherited meter baselines and prices belong to the reducer.
use super::{
    facts::{PullRequest, Tokens},
    operations::{self, Operation},
};
use crate::read_model::{BoundaryKind, RecordContext, usage::Counter};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Detail {
    Commit,
    Effort,
    Permission,
    LaunchCall,
    LaunchAssistant,
    AgentType,
    AgentId,
}
impl Detail {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Commit => "startCommit",
            Self::Effort => "effort",
            Self::Permission => "permissionMode",
            Self::LaunchCall => "launchCallId",
            Self::LaunchAssistant => "launchAssistantId",
            Self::AgentType => "agentType",
            Self::AgentId => "agentId",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Notice {
    Interrupted,
    ApiError,
    Retry,
}
impl Notice {
    pub(crate) fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Interrupted => ("interrupted", "warning"),
            Self::ApiError => ("apiError", "error"),
            Self::Retry => ("retry", "info"),
        }
    }
}
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Checkpoint {
    pub total: Option<Tokens>,
    pub reasoning: Option<i64>,
    last: Option<Tokens>,
    last_reasoning: Option<i64>,
}
impl Checkpoint {
    pub(crate) fn read(info: &Value) -> Self {
        use crate::adapters::codex::counter;
        let total = &info["total_token_usage"];
        let last = &info["last_token_usage"];
        Self {
            total: counter(total),
            reasoning: total["reasoning_output_tokens"].as_i64(),
            last: counter(last),
            last_reasoning: last["reasoning_output_tokens"].as_i64(),
        }
    }
    pub(super) fn apply(&self, c: &mut Counter) -> (Option<Tokens>, Option<i64>) {
        let Some(next) = self.total else { return (None, None) };
        let delta = match c.tokens.replace(next) {
            Some(old) if old == next => None,
            Some(old) => next.difference(old),
            None if c.from_start => Some(next),
            None => self.last,
        };
        let reasoning = self.reasoning.and_then(|n| {
            c.reasoning
                .replace(n)
                .and_then(|old| (n >= old).then_some(n - old))
                .or(self.last_reasoning)
        });
        (delta, reasoning)
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Iteration {
    pub model: Option<String>,
    pub tokens: Tokens,
    pub hour_write: i64,
}

fn hour_write(usage: &Value) -> i64 {
    usage.pointer("/cache_creation/ephemeral_1h_input_tokens").and_then(Value::as_i64).unwrap_or(0)
}

/// Claude can deliver the same notification directly or through a queued attachment.
fn claude_wake(v: &Value, role: Option<&str>, text: &str) -> bool {
    let from_agent = |row: &Value| {
        matches!(row["origin"]["kind"].as_str(), Some("task-notification" | "coordinator" | "peer"))
    };
    let attachment = &v["attachment"];
    v["isMeta"] == true
        || v["subtype"] == "scheduled_task_fire"
        || role == Some("user")
            && (from_agent(v) || text.trim_start().starts_with("<task-notification>"))
        || attachment["type"] == "queued_command"
            && (attachment["commandMode"] == "task-notification" || from_agent(attachment))
}

/// Timing evidence survives publication so every reader path replays the same clock.
#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Activity {
    #[default]
    Other,
    Input,
    Work,
    ClosingReply,
    SyntheticClose,
    Wake,
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct RecordFacts {
    pub user_row: bool,
    pub prompt_like: bool,
    pub queued_message: bool,
    pub(crate) program_message: bool,
    pub footer: bool,
    pub interrupted: bool,
    pub completed: bool,
    pub(super) activity: Activity,
    pub duration: Option<i64>,
    /// Codex task completion time (Unix ms) and recorded duration (ms), when supplied together.
    pub codex_task_timing: Option<(i64, i64)>,
    pub set_model: Option<String>,
    pub detail: Vec<(Detail, String)>,
    pub pr: Option<PullRequest>,
    pub deep_version: Option<u64>,
    pub compaction: bool,
    pub notice: Option<Notice>,
    pub retried: Option<bool>,
    pub model: Option<String>,
    pub response: Option<String>,
    pub tokens: Option<Tokens>,
    pub reasoning: Option<i64>,
    pub usd: Option<f64>,
    pub local: bool,
    pub hour_write: i64,
    pub iterations: Vec<Iteration>,
    pub fast: bool,
    pub us: bool,
    pub set_priority: Option<bool>,
    pub response_ms: Option<i64>,
    pub ops: Vec<Operation>,
}
impl RecordFacts {
    /// A native tool result can have an empty body and still occupy a user envelope.
    fn envelope(role: Option<&str>, content: &Value) -> Self {
        let has_block = |kind: &str| {
            content.as_array().is_some_and(|blocks| blocks.iter().any(|b| b["type"] == kind))
        };
        let prompt_like = role == Some("user") && !has_block("tool_result");
        // The display decoder also accepts the hyphenated result block.
        let user_row = prompt_like && !has_block("tool-result");
        Self { user_row, prompt_like, ..Default::default() }
    }

    pub(crate) fn extract(
        harness: &str,
        kind: &str,
        role: Option<&str>,
        text: &str,
        v: &Value,
    ) -> (Self, Option<Checkpoint>) {
        let codex = harness == "codex";
        let deep = harness == "deepseek";
        let p = &v["payload"];
        let m = if deep {
            &v["data"]["message"]
        } else if codex {
            p
        } else {
            &v["message"]
        };
        let content = m.get("content").unwrap_or(&v["content"]);
        let envelope = Self::envelope(role, content);
        let user_input = envelope.prompt_like;
        let prompt_like = user_input
            && match harness {
                "codex" => matches!(
                    kind,
                    "response_item.message"
                        | "event_msg.user_message"
                        | "event_msg.item_completed.UserMessage"
                        | "realtime_item.transcript_segment"
                ),
                "deepseek" => kind == "user/message" && v["data"]["source"]["kind"] == "user",
                "claude-code" => {
                    v["isMeta"] != true && !text.trim_start().starts_with("[Request interrupted")
                }
                _ => true,
            };
        let queued_message =
            harness == "claude-code" && crate::adapters::interpretation::queued_prompt(v).is_some();
        let mut facts = Self {
            prompt_like,
            queued_message,
            program_message: harness == "devin" && user_input && v["humanInput"] != true
                || harness == "claude-code"
                    && (prompt_like || queued_message)
                    && v["entrypoint"] == "sdk-cli",
            footer: role.is_some() && (!text.is_empty() || content.is_array()),
            interrupted: v.pointer("/data/reason/kind").and_then(Value::as_str)
                == Some("interrupted")
                || text.starts_with("[Request interrupted"),
            duration: (v["subtype"] == "turn_duration").then(|| v["durationMs"].as_i64()).flatten(),
            ops: operations::record(kind, v, content, codex, deep, false),
            ..envelope
        };
        if codex && let Some(seconds) = p["completed_at"].as_i64() {
            facts.codex_task_timing = seconds.checked_mul(1000).zip(p["duration_ms"].as_i64());
        }
        if matches!(kind, "session_meta" | "turn_context" | "model_change" | "request/header") {
            facts.set_model = p
                .get("model")
                .or(v.get("modelId"))
                .or(v.pointer("/data/header/config/model"))
                .and_then(Value::as_str)
                .map(str::to_owned);
        }
        for (key, path) in [
            (Detail::Commit, "/payload/git/commit_hash"),
            (Detail::Effort, "/payload/effort"),
            (Detail::Permission, "/permissionMode"),
            (Detail::LaunchCall, "/sourceToolUseID"),
            (Detail::LaunchAssistant, "/sourceToolAssistantUUID"),
            (Detail::AgentType, "/agentType"),
            (Detail::AgentId, "/agentId"),
            (Detail::AgentType, "/subagentType"),
        ] {
            if let Some(s) = v.pointer(path).and_then(Value::as_str) {
                facts.detail.push((key, s.into()));
            }
        }
        if kind == "pr-link" {
            facts.pr = PullRequest::from_record(v);
        }
        if deep {
            if kind == "session" {
                facts.deep_version = v["version"].as_u64();
            }
            facts.compaction = kind == "compaction/summary";
        } else {
            facts.compaction = RecordContext::new(harness.parse().expect("published harness"))
                .boundary(kind, v)
                .is_some_and(|b| b.kind == BoundaryKind::Compaction);
        }
        facts.notice = operations::notice(kind, v);
        if facts.notice == Some(Notice::ApiError) {
            facts.retried =
                v.get("retried").or(v.pointer("/payload/retried")).and_then(Value::as_bool);
        }
        let assistant = role == Some("assistant") && (!deep || kind == "assistant/message");
        if kind == "event_msg.thread_settings_applied" {
            facts.set_priority =
                p["thread_settings"]["service_tier"].as_str().map(|s| s == "priority");
        }
        let checkpoint =
            (codex && kind == "event_msg.token_count").then(|| Checkpoint::read(&p["info"]));
        if assistant || checkpoint.is_some() {
            let stop = m["stopReason"].as_str().or(m["stop_reason"].as_str());
            facts.completed = assistant
                && (matches!(stop, Some("stop" | "end_turn"))
                    || p.pointer("/item/phase").and_then(Value::as_str) == Some("final_answer")
                    || !matches!(stop, Some("toolUse" | "tool_use"))
                        && (content.is_string()
                            || content.as_array().is_some_and(|blocks| {
                                blocks.iter().any(|b| {
                                    matches!(
                                        b["type"].as_str(),
                                        Some("text" | "output_text" | "Text")
                                    )
                                })
                            })));
            facts.model = m
                .get("model")
                .or(m.pointer("/source/model"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            facts.response = m["responseId"].as_str().or(m["id"].as_str()).map(str::to_owned);
            let u = if deep { &v["data"]["usage"] } else { &m["usage"] };
            (facts.tokens, facts.reasoning) = match harness {
                "pi" | "antigravity" => crate::adapters::pi::usage(u),
                "claude-code" => {
                    facts.fast = u["speed"] == "fast";
                    facts.us = u["inference_geo"] == "us";
                    crate::adapters::claude::usage(u, |item, tokens| {
                        facts.iterations.push(Iteration {
                            model: item["model"].as_str().map(str::to_owned),
                            tokens,
                            hour_write: hour_write(item),
                        });
                    })
                }
                "deepseek" => crate::adapters::deepseek::usage(u),
                _ => (None, None),
            };
            if facts.tokens.is_some() || checkpoint.is_some() {
                facts.usd =
                    u.pointer("/cost/total").and_then(Value::as_f64).or(v["costUSD"].as_f64());
                facts.local = matches!(
                    m["provider"]
                        .as_str()
                        .or(m.pointer("/source/provider").and_then(Value::as_str)),
                    Some("ollama" | "local" | "llama.cpp" | "lmstudio")
                );
                facts.hour_write = hour_write(u);
                facts.response_ms = m["durationMs"].as_i64();
            }
        }
        if matches!(harness, "claude-code" | "codex" | "pi") {
            let claude = harness == "claude-code";
            let closes = assistant
                && match harness {
                    "claude-code" => matches!(
                        m["stop_reason"].as_str(),
                        Some("end_turn" | "stop_sequence" | "refusal")
                    ),
                    "pi" => {
                        facts.completed || m["stopReason"].as_str().is_some_and(|r| r != "toolUse")
                    }
                    _ => false,
                };
            facts.activity = if claude && facts.model.as_deref() == Some("<synthetic>") {
                if closes { Activity::SyntheticClose } else { Activity::Other }
            } else if closes {
                Activity::ClosingReply
            } else if assistant
                || facts.ops.iter().any(|op| {
                    matches!(op, Operation::Call { .. } | Operation::Result { id: Some(_), .. })
                })
                || role == Some("tool")
                    && p.get("call_id").or(p["item"].get("call_id")).is_some_and(Value::is_string)
                || checkpoint.as_ref().is_some_and(|s| s.total.is_some() || s.last.is_some())
            {
                Activity::Work
            } else if claude
                && !facts.compaction
                && v["isCompactSummary"] != true
                && !queued_message
                && (facts.interrupted || claude_wake(v, role, text))
            {
                Activity::Wake
            } else if user_input
                || claude
                    && (v["attachment"]["type"] == "queued_command"
                        || v["subtype"] == "scheduled_task_fire")
            {
                Activity::Input
            } else {
                Activity::Other
            };
        }
        (facts, checkpoint)
    }
}
