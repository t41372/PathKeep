//! DeepSeek authorship comes from its producer-tagged, committed message or dispatch.
use super::*;
use crate::adapters::deepseek::records::{KNOWN_EVENTS, valid_record};
use AuthoredClass::{Agent, Thinking, User};

pub(super) fn classify(row: &mut RecordInterpretation, v: &Value) {
    let RecordContext::Deepseek { version } = row.context else { unreachable!() };
    if !matches!(version, Some(1..=4)) {
        return row.unknown(0);
    }
    let Some(kind) = v["type"].as_str() else { return row.invalid(0) };
    let d = &v["data"];
    if kind == "session" {
        row.native_id = string(&v["id"]);
        if version == Some(4) && (!v["isSeeded"].is_boolean() || !v["delegationDepth"].is_u64()) {
            row.outcome = Outcome::Malformed;
        }
        return row.cold(0);
    }
    row.native_id = v["seq"].as_u64().map(|i| i.to_string());
    if !KNOWN_EVENTS.contains(&kind) {
        if v["ignorable"] == true {
            row.outcome = Outcome::KnownIgnorable;
            return row.cold(0);
        }
        return row.unknown(0);
    }
    if version == Some(4) && !valid_record(v, kind) {
        row.outcome = Outcome::Malformed;
    }
    if matches!(kind, "tool/call" | "tool/ptc-dispatch")
        && matches!(d["name"].as_str(), Some("bash" | "pwsh"))
    {
        return command(row, 0, &d["arguments"], "command", false);
    }
    let (m, role) = match kind {
        "tool/result" | "developer/message" | "system/message" => {
            return cold_blocks(row, &d["message"]["content"], version);
        }
        "user/message" => (d, User),
        "assistant/message" => (&d["message"], Agent),
        _ => return row.cold(0),
    };
    if let Some(id) = string(&m["id"]) {
        row.native_id = Some(id);
    }
    let provenance = m["source"]["kind"].as_str();
    if role == User
        && m["role"] == "user"
        && (matches!(
            provenance,
            Some(
                "runtime-context"
                    | "tool"
                    | "system-prompt"
                    | "compact-checkpoint"
                    | "ptc-mode"
                    | "compact-basic"
            )
        ) || (version == Some(3)
            && provenance == Some("plugin")
            && m["source"]["plugin"].is_string())
            || provenance.is_some_and(|p| p.starts_with("plugin:")))
    {
        return cold_blocks(row, &m["content"], version);
    }
    let proven = if role == User {
        m["role"] == "user" && provenance == Some("user")
    } else {
        m["role"] == "assistant"
            && provenance == Some("model")
            && m["source"]["provider"].as_str().is_some_and(|s| !s.is_empty())
            && m["source"]["model"].as_str().is_some_and(|s| !s.is_empty())
    };
    if !proven {
        return row.ambiguous_content(&m["content"]);
    }
    if role == Agent {
        row.meter(crate::adapters::deepseek::usage(&d["usage"]), false);
    }
    let Some(blocks) = m["content"].as_array() else { return row.invalid(0) };
    row.media_only_prompt = role == User && only_media(blocks, &["image", "file"], &["text"]);
    for (n, b) in blocks.iter().enumerate() {
        match b["type"].as_str() {
            Some("text") => row.text(n, role, &b["text"]),
            Some("reasoning") if role == Agent => row.text(n, Thinking, &b["text"]),
            // The dispatched call is the command producer. Keep its proposal cold.
            Some(
                "tool-call" | "tool-result" | "image" | "file" | "tool-addition" | "tool-removal",
            ) => row.cold(n),
            Some(_) => row.unknown(n),
            None => row.invalid(n),
        }
    }
}

fn cold_blocks(row: &mut RecordInterpretation, content: &Value, version: Option<u64>) {
    let Some(blocks) = content.as_array() else { return row.invalid(0) };
    for (n, b) in blocks.iter().enumerate() {
        match b["type"].as_str() {
            Some(
                "text" | "reasoning" | "image" | "file" | "tool-call" | "tool-addition"
                | "tool-removal",
            ) => row.cold(n),
            Some("tool-result") if version.is_some_and(|v| v < 4) => row.cold(n),
            Some(_) => row.unknown(n),
            None => row.invalid(n),
        }
    }
}
