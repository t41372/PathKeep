//! Pi's versioned JSONL entries retain branch identity separately from authorship.
use super::*;
use AuthoredClass::{Agent, Thinking, User};

pub(super) fn classify(row: &mut RecordInterpretation, v: &Value) {
    let RecordContext::Pi { version, .. } = &row.context else { unreachable!() };
    row.native_id = string(&v["id"]);
    row.parent_id = string(&v["parentId"]);
    if matches!(version, Some(2 | 3))
        && v["type"] != "session"
        && (row.native_id.is_none()
            || !v.get("parentId").is_some_and(|p| p.is_null() || p.is_string()))
    {
        row.outcome = Outcome::Malformed;
    }
    if !matches!(version, Some(1..=3)) {
        return row.unknown(0);
    }
    match v["type"].as_str() {
        Some("message") => {}
        Some(
            "session"
            | "model_change"
            | "thinking_level_change"
            | "usage"
            | "compaction"
            | "branch_summary"
            | "context_edit"
            | "custom"
            | "custom_message"
            | "label"
            | "session_info",
        ) => return row.cold(0),
        Some(_) => return row.unknown(0),
        None => return row.invalid(0),
    }
    let m = &v["message"];
    let role = match m["role"].as_str() {
        Some("user") => User,
        Some("assistant") => Agent,
        Some("bashExecution") => {
            row.text(0, User, &m["command"]);
            return row.cold(1);
        }
        Some(
            "system" | "toolResult" | "custom" | "hookMessage" | "branchSummary"
            | "compactionSummary",
        ) => return row.cold_content(&m["content"]),
        _ => return row.ambiguous_content(&m["content"]),
    };
    if role == Agent {
        row.meter(crate::adapters::pi::usage(&m["usage"]), false);
    }
    let c = &m["content"];
    if c.is_string() && role == User {
        return row.text(0, role, c);
    }
    let Some(blocks) = c.as_array() else { return row.invalid(0) };
    row.media_only_prompt = role == User && only_media(blocks, &["image"], &["text"]);
    for (n, b) in blocks.iter().enumerate() {
        match b["type"].as_str() {
            Some("text") => row.text(n, role, &b["text"]),
            Some("thinking") if role == Agent => row.text(n, Thinking, &b["thinking"]),
            Some("toolCall") if role == Agent && b["name"] == "bash" => {
                command(row, n, &b["arguments"], "command", false)
            }
            Some("image" | "toolCall") => row.cold(n),
            Some(_) => row.unknown(n),
            None => row.invalid(n),
        }
    }
}
