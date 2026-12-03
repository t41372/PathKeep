//! Visit native media blocks in record order. Capture decides which references
//! are authorized and the reader assigns keys only to decodable inline images.
use serde_json::Value;

fn blocks<'a>(
    value: &'a Value,
    nested: bool,
    call: Option<&'a str>,
    visit: &mut impl FnMut(&'a Value, bool, Option<&'a str>),
) {
    for block in value.as_array().into_iter().flatten() {
        visit(block, nested, call);
    }
}

pub(crate) fn codex<'a>(
    record: &'a Value,
    mut visit: impl FnMut(&'a Value, bool, Option<&'a str>),
) {
    let payload = &record["payload"];
    match record["type"].as_str() {
        Some("response_item") => {
            let call = payload["call_id"].as_str();
            blocks(&payload["content"], false, None, &mut visit);
            blocks(&payload["output"], true, call, &mut visit);
        }
        Some("event_msg") if payload["type"] == "item_completed" => {
            let item = &payload["item"];
            let call = match item["type"].as_str() {
                Some("UserMessage" | "AgentMessage" | "Reasoning") => None,
                _ => item["call_id"].as_str().or(item["id"].as_str()),
            };
            if item["type"] == "DynamicToolCall" {
                blocks(&item["content_items"], true, call, &mut visit);
            }
            blocks(&item["content"], true, call, &mut visit);
            blocks(&item["output"], true, call, &mut visit);
        }
        _ => {}
    }
}

pub(crate) fn visit<'a>(
    harness: &str,
    record: &'a Value,
    mut visit: impl FnMut(&'a Value, bool, Option<&'a str>),
) {
    for pointer in [
        "/message/content",
        "/payload/content",
        "/data/message/content",
        "/data/content",
        "/content",
    ] {
        if harness == "codex" && pointer == "/payload/content" {
            if record["type"] == "response_item" {
                codex(record, &mut visit);
                continue;
            }
            if record["payload"]["type"] == "item_completed" {
                codex(record, &mut visit);
            }
        }
        for block in record.pointer(pointer).and_then(Value::as_array).into_iter().flatten() {
            if harness == "claude-code"
                && pointer == "/message/content"
                && block["type"] == "tool_result"
            {
                blocks(&block["content"], true, block["tool_use_id"].as_str(), &mut visit);
            } else {
                visit(block, false, None);
            }
        }
    }
}
