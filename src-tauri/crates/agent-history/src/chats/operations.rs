//! Native calls and results, attached to their original records. Only structured
//! edit operations supply changed paths or line counts.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Edit {
    files: BTreeSet<String>,
    added: Option<i64>,
    removed: Option<i64>,
    #[serde(skip)]
    pub diff: Option<String>,
    #[serde(skip)]
    pub truncated: bool,
}
impl Edit {
    fn wire(&self) -> Value {
        json!({"files":self.files,"addedLines":self.added,"removedLines":self.removed})
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Status {
    Ok,
    Error,
    Denied,
}
impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
            Self::Denied => "denied",
        }
    }
}
/// Preserve the native numeric representation in the result annotation. Call
/// summaries separately accept only integer millisecond counts.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Milliseconds {
    Integer(i64),
    Unsigned(u64),
    Fraction(f64),
}
impl Milliseconds {
    fn read(v: &Value) -> Option<Self> {
        v.as_i64()
            .map(Self::Integer)
            .or_else(|| v.as_u64().map(Self::Unsigned))
            .or_else(|| v.as_f64().map(Self::Fraction))
    }
    fn wire(self) -> Value {
        match self {
            Self::Integer(n) => json!(n),
            Self::Unsigned(n) => json!(n),
            Self::Fraction(n) => json!(n),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Operation {
    Call {
        name: String,
        id: Option<String>,
        edit: Option<Edit>,
    },
    Result {
        id: Option<String>,
        status: Option<Status>,
        duration: Option<Milliseconds>,
        show_duration: bool,
        child: Option<String>,
        failed: bool,
    },
    Thinking(i64),
}
impl Operation {
    pub fn wire(&self) -> Value {
        match self {
            Self::Call { name, id, edit } => {
                let mut op = json!({"kind":"call","name":name,"callId":id});
                if let Some(e) = edit {
                    op["edit"] = e.wire();
                }
                op
            }
            Self::Result { id, status, duration, show_duration, child, .. } => {
                let mut op =
                    json!({"kind":"result","callId":id,"status":status.map(Status::label)});
                if *show_duration {
                    op["durationMs"] = duration.map(Milliseconds::wire).unwrap_or(Value::Null);
                }
                if let Some(child) = child {
                    op["agentId"] = json!(child);
                }
                op
            }
            Self::Thinking(ms) => json!({"kind":"thinking","durationMs":ms}),
        }
    }
}
pub(crate) fn record(
    kind: &str,
    v: &Value,
    content: &Value,
    codex: bool,
    deep: bool,
    include_diff: bool,
) -> Vec<Operation> {
    let p = &v["payload"];
    let mut ops = Vec::new();
    let mut call = |name: &str, id: Option<&str>, args: &Value| {
        ops.push(Operation::Call {
            name: name.into(),
            id: id.map(str::to_owned),
            edit: edit(name, args, include_diff),
        });
    };
    if !deep && let Some(blocks) = content.as_array() {
        for b in blocks {
            if matches!(b["type"].as_str(), Some("tool_use" | "toolCall"))
                && let Some(name) = b["name"].as_str()
            {
                call(name, b["id"].as_str(), b.get("input").unwrap_or(&b["arguments"]));
            }
        }
    }
    if deep && kind == "tool/call" {
        if let Some(name) = v["data"]["name"].as_str() {
            let args = &v["data"]["arguments"];
            let parsed = args.as_str().and_then(|s| serde_json::from_str::<Value>(s).ok());
            call(name, v["data"]["callId"].as_str(), parsed.as_ref().unwrap_or(args));
        }
    } else if codex
        && matches!(kind, "response_item.function_call" | "response_item.custom_tool_call")
        && let Some(name) = p["name"].as_str()
    {
        let args = p["arguments"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok());
        call(name, p["call_id"].as_str(), args.as_ref().unwrap_or(&p["input"]));
    }
    if kind == "response_item.tool_search_call" {
        call("tool_search", p["call_id"].as_str(), &p["arguments"]);
    }
    let item = &p["item"];
    if kind == "event_msg.item_completed.DynamicToolCall"
        && let Some(name) = item["tool"].as_str()
    {
        call(name, item["id"].as_str(), &item["arguments"]);
    }
    let mut result = |id: &Value,
                      status: Option<Status>,
                      duration: Option<&Value>,
                      failed: bool| {
        let override_ms = &v["toolUseResult"]["durationMs"];
        let duration = if override_ms.is_null() { duration } else { Some(override_ms) };
        ops.push(Operation::Result {
            id: id.as_str().map(str::to_owned),
            status,
            duration: duration.and_then(Milliseconds::read),
            show_duration: duration.is_some(),
            child: v.pointer("/toolUseResult/agentId").and_then(Value::as_str).map(str::to_owned),
            failed,
        });
    };
    if let Some(blocks) = content.as_array() {
        for b in blocks.iter().filter(|b| b["type"] == "tool_result") {
            let denied = b["status"] == "denied" || v["toolUseResult"]["status"] == "denied";
            let failed = denied || b["is_error"] == true;
            result(
                &b["tool_use_id"],
                Some(if denied {
                    Status::Denied
                } else if failed {
                    Status::Error
                } else {
                    Status::Ok
                }),
                None,
                failed,
            );
        }
    }
    if v["message"]["role"] == "toolResult" {
        let failed = v["message"]["isError"] == true;
        result(
            &v["message"]["toolCallId"],
            Some(if failed { Status::Error } else { Status::Ok }),
            None,
            failed,
        );
    }
    if matches!(
        kind,
        "response_item.function_call_output"
            | "response_item.custom_tool_call_output"
            | "response_item.tool_search_output"
    ) {
        result(&p["call_id"], None, None, false);
    }
    if kind == "event_msg.item_completed.DynamicToolCall" {
        let ok = item["success"].as_bool();
        result(
            &item["id"],
            ok.map(|ok| if ok { Status::Ok } else { Status::Error }),
            None,
            ok == Some(false),
        );
    }
    if deep && kind == "tool/result" {
        let m = &v["data"]["message"];
        let failed = m["isError"].as_bool();
        result(
            &m["toolCallId"],
            failed.map(|f| if f { Status::Error } else { Status::Ok }),
            None,
            failed == Some(true),
        );
    }
    if kind == "event_msg.item_completed.CommandExecution" {
        let item = &p["item"];
        let exit = item["exit_code"].as_i64();
        result(
            item.get("call_id").unwrap_or(&item["id"]),
            exit.map(|n| if n == 0 { Status::Ok } else { Status::Error }),
            Some(&item["duration_ms"]),
            exit.is_some_and(|n| n != 0),
        );
    }
    if kind == "event_msg.patch_apply_end" {
        result(
            &p["call_id"],
            p["success"].as_bool().map(|ok| if ok { Status::Ok } else { Status::Error }),
            None,
            false,
        );
    }
    if let Some(blocks) = content.as_array() {
        for b in
            blocks.iter().filter(|b| matches!(b["type"].as_str(), Some("thinking" | "reasoning")))
        {
            if let Some(ms) = b.get("durationMs").or(b.get("duration_ms")).and_then(Value::as_i64) {
                ops.push(Operation::Thinking(ms));
            }
        }
    }
    ops
}

/// Only explicit lifecycle records produce a banner. Native message text
/// stays with the record and the front end translates the category.
pub(super) fn notice(kind: &str, v: &Value) -> Option<super::record_facts::Notice> {
    match (kind, v["subtype"].as_str()) {
        ("event_msg.turn_aborted" | "turn/abort", _) => {
            Some(super::record_facts::Notice::Interrupted)
        }
        ("turn/end", _)
            if v.pointer("/data/reason/kind").and_then(Value::as_str) == Some("interrupted") =>
        {
            Some(super::record_facts::Notice::Interrupted)
        }
        ("event_msg.error" | "request/error" | "ERROR_MESSAGE", _) | (_, Some("api_error")) => {
            Some(super::record_facts::Notice::ApiError)
        }
        ("request/retry" | "event_msg.stream_error", _) | (_, Some("api_retry")) => {
            Some(super::record_facts::Notice::Retry)
        }
        ("user", _)
            if v.pointer("/message/content")
                .and_then(Value::as_str)
                .is_some_and(|s| s.starts_with("[Request interrupted")) =>
        {
            Some(super::record_facts::Notice::Interrupted)
        }
        _ => None,
    }
}

/// A bounded patch excerpt accompanies the call. Counting consumes all changed
/// lines even when the display preview is clipped.
fn edit(name: &str, args: &Value, include_diff: bool) -> Option<Edit> {
    use similar::{ChangeTag, TextDiff};
    let mut files = std::collections::BTreeSet::new();
    let mut preview = String::new();
    let mut truncated = false;
    let mut line = |prefix: char, s: &str| {
        if !include_diff {
            return;
        }
        if preview.len() >= 8192 {
            truncated = true;
            return;
        }
        preview.push(prefix);
        for c in s.chars() {
            if preview.len() + c.len_utf8() > 8192 {
                truncated = true;
                break;
            }
            preview.push(c);
        }
        if !preview.ends_with('\n') {
            preview.push('\n');
        }
    };
    let (mut added, mut removed) = (0_i64, 0_i64);
    if name == "apply_patch" {
        for s in args.as_str()?.lines() {
            for prefix in ["*** Update File: ", "*** Add File: ", "*** Delete File: "] {
                if let Some(path) = s.strip_prefix(prefix) {
                    files.insert(path.to_owned());
                }
            }
            if let Some(s) = s.strip_prefix('+') {
                added += 1;
                line('+', s);
            }
            if let Some(s) = s.strip_prefix('-') {
                removed += 1;
                line('-', s);
            }
        }
    } else if matches!(name, "Edit" | "edit" | "Write" | "write" | "write_file" | "replace_in_file")
    {
        let path = args["file_path"].as_str().or(args["path"].as_str())?;
        files.insert(path.to_owned());
        let old = args["old_string"].as_str().or(args["oldText"].as_str());
        let new = args["new_string"].as_str().or(args["newText"].as_str());
        if let Some((old, new)) = old.zip(new) {
            let diff = TextDiff::from_lines(old, new);
            for change in diff.iter_all_changes() {
                match change.tag() {
                    ChangeTag::Delete => {
                        removed += 1;
                        line('-', change.value())
                    }
                    ChangeTag::Insert => {
                        added += 1;
                        line('+', change.value())
                    }
                    ChangeTag::Equal => {}
                }
            }
        } else {
            // A write can replace a pre-existing file of unknown length.
            return Some(Edit { files, added: None, removed: None, diff: None, truncated: false });
        }
    } else {
        return None;
    }
    Some(Edit {
        files,
        added: Some(added),
        removed: Some(removed),
        diff: include_diff.then_some(preview),
        truncated,
    })
}

/// Diff text accompanies only an evidence read. An operation index also
/// distinguishes unnamed calls and repeated tool names in the same record.
pub(crate) fn evidence_diffs(
    ctx: &crate::read_model::RecordContext,
    event: &crate::NativeEvent,
) -> Vec<(usize, String, bool)> {
    use crate::read_model::RecordContext;
    let v = &event.payload;
    let (codex, deep) =
        (matches!(ctx, RecordContext::Codex), matches!(ctx, RecordContext::Deepseek { .. }));
    let m = if deep {
        &v["data"]["message"]
    } else if codex {
        &v["payload"]
    } else {
        &v["message"]
    };
    record(&event.kind, v, m.get("content").unwrap_or(&v["content"]), codex, deep, true)
        .into_iter()
        .enumerate()
        .filter_map(|(i, op)| match op {
            Operation::Call { edit: Some(e), .. } => e.diff.map(|text| (i, text, e.truncated)),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_result_duration_preserves_native_numbers() {
        for duration in [json!(45), json!(12.75), json!(u64::MAX)] {
            let event =
                json!({"payload":{"call_id":"edit"},"toolUseResult":{"durationMs":duration}});
            let ops = record("event_msg.patch_apply_end", &event, &Value::Null, true, false, false);
            let bytes = postcard::to_allocvec(&ops).unwrap();
            let from_page: Vec<Operation> = postcard::from_bytes(&bytes).unwrap();
            assert_eq!(from_page[0].wire()["durationMs"], duration);
        }
    }
}
