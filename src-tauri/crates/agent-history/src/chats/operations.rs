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
    /// What the tool changed, as its own record says (Devin's `chisel/file_operations` under the
    /// result, Codex's `FileChange`). Turn facts key edits by call, so it replaces what the
    /// call's arguments suggested; the reader shows the change in the result's text. Pages store
    /// operations with postcard, so a new kind goes last (`stored_operations_keep_their_bytes`).
    Edit {
        id: Option<String>,
        edit: Edit,
    },
    /// A command Codex ran (`CommandExecution`), drawn as a step of its own with its result in
    /// the same record. It isn't a call the agent made: turn facts count neither it nor its
    /// failure, and the reader's count of tool calls leaves it out.
    Command {
        id: Option<String>,
    },
}
/// The name a command Codex ran has in a record's parts and operations. The reader and the
/// HTML export show it in the person's language.
pub(crate) const COMMAND: &str = "command";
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
            Self::Edit { id, edit } => json!({"kind":"edit","callId":id,"edit":edit.wire()}),
            Self::Command { id } => {
                json!({"kind":"call","name":COMMAND,"callId":id,"command":true})
            }
        }
    }
}
/// How long a command ran, in milliseconds: Codex writes `duration` as `{secs, nanos}`.
/// How Codex answers a patch it could not apply. It records no FileChange for one, so these
/// words are all a rollout says about it.
const PATCH_REFUSED: &str = "apply_patch verification failed";

fn command_ms(item: &Value) -> Value {
    let time = &item["duration"];
    match time["secs"].as_u64() {
        Some(secs) => json!(
            secs.saturating_mul(1000)
                .saturating_add(time["nanos"].as_u64().unwrap_or(0) / 1_000_000)
        ),
        None => item["duration_ms"].clone(),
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
    if kind == "event_msg.item_completed.FileChange"
        && item["status"] == "completed"
        && let Some(edit) = file_change(&item["changes"])
    {
        ops.push(Operation::Edit { id: item["id"].as_str().map(str::to_owned), edit });
    }
    if kind == "event_msg.item_completed.CommandExecution" {
        // Codex names a command by the ID of the tool call that ran it: the agent's own call
        // when it called `exec_command`, or one Codex makes up (`exec-…`) for each command its
        // exec tool runs, which no record of the agent's has. The record doesn't say which, so
        // every command is a step of its own, under an ID no native call has.
        let item = &p["item"];
        let exit = item["exit_code"].as_i64();
        let status = match item["status"].as_str() {
            Some("declined") => Some(Status::Denied),
            Some("failed") => Some(Status::Error),
            _ => exit.map(|n| if n == 0 { Status::Ok } else { Status::Error }),
        };
        let id = item["id"].as_str().map(|id| format!("{id}/{COMMAND}"));
        ops.push(Operation::Command { id: id.clone() });
        ops.push(Operation::Result {
            id,
            status,
            duration: Milliseconds::read(&command_ms(item)),
            show_duration: true,
            child: None,
            failed: false,
        });
    }
    let native_edit = v["fileOperations"].as_array().and_then(|ops| file_operations(ops));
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
        if let Some(edit) = native_edit.clone().filter(|_| !failed) {
            ops.push(Operation::Edit { id: id.as_str().map(str::to_owned), edit });
        }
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
        let refused = p["output"].as_str().is_some_and(|o| o.starts_with(PATCH_REFUSED));
        result(&p["call_id"], refused.then_some(Status::Error), None, refused);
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

/// The files and lines a tool's own record of its file operations says it changed (Devin's
/// `chisel/file_operations`: create with the contents, edit with the old and new contents,
/// delete with the old contents). The result already shows the change, so no diff is kept here.
fn file_operations(ops: &[Value]) -> Option<Edit> {
    use similar::{ChangeTag, TextDiff};
    let lines = |text: &str| text.lines().count() as i64;
    let mut files = BTreeSet::new();
    let (mut added, mut removed) = (Some(0_i64), Some(0_i64));
    for op in ops {
        let Some(path) = op["file_path"].as_str() else { continue };
        let (old, new) = (op["prev_contents"].as_str(), op["new_contents"].as_str());
        let (plus, minus) = match op["operation"].as_str() {
            Some("create") => (op["contents"].as_str().map(lines), Some(0)),
            Some("delete") => (Some(0), old.map(lines)),
            Some("edit") => match old.zip(new) {
                // A rewrite of a large file is diffed once per publication; past the deadline
                // the diff is coarser but still counts every line it changed.
                Some((old, new)) => {
                    let diff = TextDiff::configure()
                        .timeout(std::time::Duration::from_millis(500))
                        .diff_lines(old, new);
                    let (mut plus, mut minus) = (0, 0);
                    for change in diff.iter_all_changes() {
                        match change.tag() {
                            ChangeTag::Insert => plus += 1,
                            ChangeTag::Delete => minus += 1,
                            ChangeTag::Equal => {}
                        }
                    }
                    (Some(plus), Some(minus))
                }
                None => (None, None),
            },
            _ => continue,
        };
        files.insert(path.to_owned());
        added = added.zip(plus).map(|(a, b)| a + b);
        removed = removed.zip(minus).map(|(a, b)| a + b);
    }
    (!files.is_empty()).then_some(Edit { files, added, removed, diff: None, truncated: false })
}

/// The files and lines Codex's own record of a patch it applied says it changed (`FileChange`,
/// keyed by path: an update with its unified diff, an add or a delete with the file's
/// contents). A patch the agent ran through code mode's exec tool has no call of its own, so the
/// record is all there is of it; for an `apply_patch` call it replaces what the call's patch
/// suggests. The reader draws neither from it, so no diff is kept here.
fn file_change(changes: &Value) -> Option<Edit> {
    let lines = |text: &str| text.lines().count() as i64;
    let mut files = BTreeSet::new();
    let (mut added, mut removed) = (0_i64, 0_i64);
    for (path, change) in changes.as_object()? {
        match change["type"].as_str() {
            Some("update") => {
                // Lines before the first hunk are headers; inside one, "--- x" is a removed
                // line that read "-- x".
                let diff = change["unified_diff"].as_str().unwrap_or_default();
                let hunks = diff.lines().skip_while(|line| !line.starts_with("@@"));
                for line in hunks {
                    match line.as_bytes().first() {
                        Some(b'+') => added += 1,
                        Some(b'-') => removed += 1,
                        _ => {}
                    }
                }
            }
            Some("add") => added += change["content"].as_str().map_or(0, lines),
            Some("delete") => removed += change["content"].as_str().map_or(0, lines),
            _ => continue,
        }
        files.insert(path.clone());
    }
    (!files.is_empty()).then_some(Edit {
        files,
        added: Some(added),
        removed: Some(removed),
        diff: None,
        truncated: false,
    })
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
    /// Read-model pages store operations with postcard, which writes fields in order and without
    /// names: a field added to a stored variant shifts the bytes of every page already written,
    /// and those pages no longer decode (2026-12-13, an `edit` added to `Result`). These are the
    /// bytes the pages written so far hold; a new kind of operation goes at the end of the enum.
    fn stored_operations_keep_their_bytes() {
        let call = Operation::Call { name: "Edit".into(), id: None, edit: None };
        assert_eq!(postcard::to_allocvec(&call).unwrap(), [0, 4, b'E', b'd', b'i', b't', 0, 0]);
        let result = Operation::Result {
            id: Some("c".into()),
            status: Some(Status::Ok),
            duration: None,
            show_duration: false,
            child: None,
            failed: false,
        };
        assert_eq!(postcard::to_allocvec(&result).unwrap(), [1, 1, 1, b'c', 1, 0, 0, 0, 0, 0]);
        assert_eq!(postcard::to_allocvec(&Operation::Thinking(5)).unwrap(), [2, 10]);
        assert_eq!(postcard::to_allocvec(&Operation::Command { id: None }).unwrap(), [4, 0]);
    }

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
