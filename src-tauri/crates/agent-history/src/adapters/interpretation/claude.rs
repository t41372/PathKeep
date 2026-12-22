//! Claude message and content-block envelopes, including embedded reminder spans.
use super::*;
use AuthoredClass::{Agent, Thinking, User};

fn user_span(row: &mut RecordInterpretation, n: usize, mut text: &str) {
    let trimmed = text.trim();
    if let Some(body) = trimmed.strip_prefix("<bash-input>") {
        if let Some((command, _)) = body.split_once("</bash-input>") {
            row.part(n, User, Some(command));
            row.cold(n);
        } else {
            row.outcome = Outcome::Opaque;
            row.cold(n);
        }
        return;
    }
    if trimmed.starts_with("<bash-stdout>") || trimmed.starts_with("<bash-stderr>") {
        return row.cold(n);
    }
    if matches!(
        trimmed,
        "[Request interrupted by user]" | "[Request interrupted by user for tool use]"
    ) || [
        "local-command-caveat",
        "local-command-stdout",
        "local-command-stderr",
        "command-name",
        "command-message",
        "command-args",
        "task-notification",
    ]
    .iter()
    .any(|tag| trimmed.starts_with(&format!("<{tag}>")) && trimmed.contains(&format!("</{tag}>")))
    {
        return row.cold(n);
    }
    while let Some((before, rest)) = text.split_once("<system-reminder>") {
        if !before.is_empty() {
            row.part(n, User, Some(before));
        }
        row.cold(n);
        let Some((_, after)) = rest.split_once("</system-reminder>") else {
            row.outcome = Outcome::Opaque;
            return;
        };
        text = after;
    }
    if !text.is_empty() {
        row.part(n, User, Some(text));
    }
}

/// The native queue records when the person sent the message, before delivery to the agent.
pub(crate) fn queued_prompt(v: &Value) -> Option<&str> {
    let a = &v["attachment"];
    (v["type"] == "attachment"
        && a["type"] == "queued_command"
        && a["commandMode"] == "prompt"
        && matches!(origin(a), None | Some(Attribution::Human)))
    .then(|| a["prompt"].as_str())
    .flatten()
    .filter(|s| !s.is_empty())
}

/// A queued attachment is the only Claude row whose user attribution must wait
/// for a later record. Ordinary messages go straight to the delivery matcher.
pub(super) fn classify_delivery(row: &mut RecordInterpretation, v: &Value, path: &str) -> bool {
    row.native_id = string(&v["uuid"]);
    row.parent_id = string(&v["parentUuid"]);
    let a = &v["attachment"];
    if v["type"] == "attachment" && a["type"] == "queued_command" {
        match a["commandMode"].as_str() {
            Some("prompt") => match origin(a).unwrap_or(Attribution::Human) {
                Attribution::Human => {
                    row.text(0, User, &a["prompt"]);
                    row.cold(0);
                    return a["prompt"].as_str().is_some_and(|s| !s.is_empty());
                }
                Attribution::Cold => row.cold(0),
                Attribution::Unknown => row.ambiguous_content(&a["prompt"]),
            },
            Some("task-notification") => row.cold(0),
            // Without a mode, a meta note from another agent (a coordinator or a peer) is
            // the tools' own; one from a person can't be paired with its delivery.
            None if a["isMeta"] == true || matches!(origin(a), Some(Attribution::Cold)) => {
                row.cold(0)
            }
            _ => row.ambiguous_content(&a["prompt"]),
        }
        return false;
    }
    classify(row, v, path);
    false
}

enum Attribution {
    Human,
    Cold,
    Unknown,
}

/// A supplied origin takes precedence. The native user envelope is the evidence
/// for older records that predate both producer fields.
fn origin(v: &Value) -> Option<Attribution> {
    let origin = v.get("origin")?;
    if let Some(kind) = origin.get("kind") {
        return match kind.as_str() {
            Some("human") => Some(Attribution::Human),
            Some("task-notification" | "coordinator" | "peer" | "auto-continuation") => {
                Some(Attribution::Cold)
            }
            // Names no producer: the older evidence decides, as for a record without an origin.
            Some("unclassified") => None,
            _ => Some(Attribution::Unknown),
        };
    }
    (!origin.is_object() && !origin.is_null()).then_some(Attribution::Unknown)
}

fn producer(v: &Value) -> Attribution {
    if let Some(attribution) = origin(v) {
        return attribution;
    }
    match v.get("promptSource") {
        None => Attribution::Human,
        Some(value) => match value.as_str() {
            // `sdk`: what the person types in Claude's desktop app and editor extensions.
            Some("typed" | "queued" | "suggestion_accepted" | "sdk") => Attribution::Human,
            Some("system") => Attribution::Cold,
            _ => Attribution::Unknown,
        },
    }
}

fn classify(row: &mut RecordInterpretation, v: &Value, path: &str) {
    let message = &v["message"];
    let kind = v["type"].as_str();
    let assistant = match kind {
        Some(
            "atis-latch"
            | "bridge-session"
            | "started"
            | "frame-link"
            | "artifact-autoreact-ledger"
            | "tools-used"
            | "artifact-comment-monitor",
        ) => {
            row.outcome = Outcome::KnownIgnorable;
            return row.cold(0);
        }
        Some("user") => false,
        Some("assistant") => true,
        Some("system") => {
            return match v["subtype"].as_str() {
                None
                | Some(
                    "init"
                    | "compact_boundary"
                    | "turn_duration"
                    | "stop_hook_summary"
                    | "local_command"
                    | "away_summary"
                    | "informational"
                    | "api_error"
                    | "status"
                    | "scheduled_task_fire"
                    | "bridge_status"
                    | "model_refusal_fallback"
                    | "model_refusal_no_fallback"
                    | "agents_killed",
                ) => row.cold(0),
                Some(_) => row.unknown(0),
            };
        }
        Some("attachment") => {
            return match v["attachment"]["type"].as_str() {
                Some(
                    "file"
                    | "compact_file_reference"
                    | "task_status"
                    | "selected_lines_in_ide"
                    | "nested_memory"
                    | "todo_reminder"
                    | "edited_text_file"
                    | "hook_additional_context"
                    | "hook_success"
                    | "skill_listing"
                    | "directory"
                    | "deferred_tools_delta"
                    | "task_reminder"
                    | "deferred_tools_record"
                    | "total_tokens_reminder"
                    | "environment"
                    | "mcp_instructions_delta"
                    | "agent_listing_delta"
                    | "auto_mode"
                    | "silent_turn_reminder"
                    | "prompt_snapshot"
                    | "date_change"
                    | "date"
                    | "model"
                    | "instructions"
                    | "session_context"
                    | "credential_org"
                    | "advisor_tool"
                    | "command_permissions"
                    | "plan_mode"
                    | "plan_mode_exit"
                    | "plan_file_reference"
                    | "thinking_drop"
                    | "invoked_skills"
                    | "plan_mode_reentry"
                    | "batching_reminder_sent"
                    | "bash_output_audience_note"
                    | "critical_system_reminder"
                    | "read_truncation_notice"
                    | "remote_session_change"
                    | "opened_file_in_ide"
                    | "structured_output"
                    | "diagnostics"
                    | "thinking_stripped"
                    | "session_cron_carry"
                    | "ultra_effort_enter"
                    | "ultra_effort_exit"
                    | "already_read_file"
                    | "inlined_image_paths"
                    | "hook_system_message"
                    | "auto_mode_exit"
                    | "goal_status"
                    | "fork_briefing"
                    | "hook_cancelled"
                    | "hook_non_blocking_error",
                ) => row.cold(0),
                Some(_) => row.unknown(0),
                None => row.invalid(0),
            };
        }
        Some(
            "progress"
            | "summary"
            | "file-history-snapshot"
            | "queue-operation"
            | "custom-title"
            | "ai-title"
            | "session-owner"
            | "api-request"
            | "api-request-shape"
            | "file-history-delta"
            | "cost-state"
            | "api-request-blob"
            | "last-prompt"
            | "agent-name"
            | "agent-color"
            | "pr-link"
            | "permission-mode"
            | "result"
            | "rate_limit_event"
            | "command_lifecycle"
            | "saved_hook_context"
            | "mode"
            | "bridge-status"
            | "attribution-snapshot"
            | "data-flow-records"
            | "data-flow-incomplete"
            | "api-request-route"
            | "relocated"
            | "worktree-state"
            | "call-started"
            | "launched"
            | "failed"
            | "derived-from"
            | "fork-context-ref"
            | "continued-in",
        ) => return row.cold(0),
        Some(_) => return row.unknown(0),
        None => return row.invalid(0),
    };
    if ["isMeta", "isCompactSummary", "isApiErrorMessage", "isSidechain"]
        .iter()
        .any(|key| v.get(key).is_some_and(|flag| !flag.is_boolean()))
    {
        return row.ambiguous_content(&message["content"]);
    }
    if message.get("role").is_some() && message["role"].as_str() != kind {
        return row.ambiguous_content(&message["content"]);
    }
    let nonhuman_input = !assistant
        && match producer(v) {
            Attribution::Human => false,
            Attribution::Cold => true,
            Attribution::Unknown => return row.ambiguous_content(&message["content"]),
        };
    if assistant {
        row.response_id = string(&message["id"]);
        row.meter(crate::adapters::claude::usage(&message["usage"], |_, _| {}), false);
    }
    let suppressed = nonhuman_input
        || v["isMeta"] == true
        || v["isCompactSummary"] == true
        || v["isApiErrorMessage"] == true
        || message["model"] == "<synthetic>"
        || (!assistant
            && (v["isSidechain"] == true
                || v["sourceToolUseID"].is_string()
                || v["sourceToolAssistantUUID"].is_string()
                || path.split('/').any(|p| p == "subagents")));
    let content = &message["content"];
    if let Some(text) = content.as_str() {
        if suppressed {
            row.cold(0)
        } else if assistant {
            row.ambiguous_content(content)
        } else {
            user_span(row, 0, text)
        }
        return;
    }
    let Some(blocks) = content.as_array() else { return row.invalid(0) };
    row.media_only_prompt =
        !assistant && !suppressed && only_media(blocks, &["image", "document"], &["text"]);
    for (n, b) in blocks.iter().enumerate() {
        match b["type"].as_str() {
            Some("text") if suppressed => row.cold(n),
            Some("text") if assistant => row.text(n, Agent, &b["text"]),
            Some("text") => match b["text"].as_str() {
                Some(s) => user_span(row, n, s),
                None => row.invalid(n),
            },
            Some("thinking") if assistant && !suppressed => {
                row.text(n, Thinking, &b["thinking"]);
                if b.get("signature").is_some() {
                    row.cold(n);
                }
            }
            Some("tool_use") if assistant && !suppressed && b["name"] == "Bash" => {
                command(row, n, &b["input"], "command", false)
            }
            Some(
                "tool_use"
                | "tool_result"
                | "redacted_thinking"
                | "image"
                | "document"
                | "thinking"
                | "tool_addition"
                | "tool_removal"
                | "server_tool_use"
                | "advisor_tool_result"
                | "web_search_tool_result"
                // A notice that the reply switched models.
                | "fallback",
            ) => row.cold(n),
            Some(_) => row.unknown(n),
            None => row.invalid(n),
        }
    }
}
