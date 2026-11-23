//! Claude message and content-block envelopes, including embedded reminder spans.
use super::*;
use AuthoredClass::{Agent, Thinking, User};

fn user_span(row: &mut RecordInterpretation, n: usize, mut text: &str) {
    let trimmed = text.trim();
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

pub(super) fn classify(row: &mut RecordInterpretation, v: &Value, path: &str) {
    row.native_id = string(&v["uuid"]);
    row.parent_id = string(&v["parentUuid"]);
    let message = &v["message"];
    let kind = v["type"].as_str();
    let assistant = match kind {
        Some("user") => false,
        Some("assistant") => true,
        Some("system") => {
            return match v["subtype"].as_str() {
                None
                | Some(
                    "init" | "compact_boundary" | "turn_duration" | "stop_hook_summary"
                    | "local_command" | "away_summary" | "informational" | "api_error" | "status",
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
                    | "directory",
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
            | "attribution-snapshot",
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
    if assistant {
        row.response_id = string(&message["id"]);
        row.meter(crate::adapters::claude::usage(&message["usage"]), false);
    }
    let suppressed = v["isMeta"] == true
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
                | "web_search_tool_result",
            ) => row.cold(n),
            Some(_) => row.unknown(n),
            None => row.invalid(n),
        }
    }
}
