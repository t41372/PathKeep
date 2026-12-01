//! Responsibilities: resolve a physical node row and its native graph, authored blocks and owned files.
//! Not responsible for filesystem reads or reconstructing conversation history from model input.
use super::node_key;
use crate::{
    NativeEvent, Reference,
    adapters::{
        common,
        interpretation::{AuthoredClass, RecordInterpretation},
    },
    read_model::{PartKind, RecordPart, parts},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Persist the column positions with the locator so point reads use the same layout as the scan.
#[derive(Clone, Debug, Eq, PartialEq, Default, Serialize, Deserialize)]
pub struct NodeColumns([Option<usize>; 5]);

impl NodeColumns {
    pub(crate) fn from_columns(columns: &[String]) -> Self {
        Self(
            ["session_id", "node_id", "parent_node_id", "created_at", "chat_message"]
                .map(|k| columns.iter().position(|c| c == k)),
        )
    }
    pub(crate) fn event(&self, row: &Value, ordinal: u64) -> NativeEvent {
        let [session, node, parent, created, message] = self.0;
        let field = |position: Option<usize>| {
            position.and_then(|i| row["values"].get(i)).unwrap_or(&Value::Null)
        };
        let id = field(session).as_str();
        let key =
            |position| id.zip(field(position)["value"].as_i64()).map(|(sid, n)| node_key(sid, n));
        let mut e = NativeEvent {
            ordinal,
            native_id: key(node),
            parent_id: key(parent),
            timestamp: field(created)["value"].as_i64().and_then(|s| s.checked_mul(1000)),
            role: None,
            kind: "unknown_record".into(),
            text: String::new(),
            payload: json!({"kind":"unknown_record"}),
            references: vec![],
        };
        let Some(mut msg) =
            field(message).as_str().and_then(|s| serde_json::from_str::<Value>(s).ok())
        else {
            return e;
        };
        let (Some(role), Some(source), Some(body)) = (
            msg["role"].as_str(),
            msg.pointer("/metadata/telemetry/source").and_then(Value::as_str),
            msg["content"].as_str(),
        ) else {
            return e;
        };
        let known = matches!(
            (role, source),
            ("assistant", "assistant")
                | ("tool", "tool_result")
                | ("user", "user" | "subagent_task")
                | (
                    "system",
                    "system"
                        | "footer"
                        | "sysprompt"
                        | "rules"
                        | "skills"
                        | "subagent_completion"
                        | "compaction"
                        | "response_interrupted",
                )
        );
        if !known
            || e.native_id.is_none()
            || (e.parent_id.is_none() && field(parent)["type"] != "null")
        {
            return e;
        }
        let mut blocks = vec![];
        let user =
            source == "user" && msg.pointer("/metadata/is_user_input") != Some(&Value::Bool(false));
        e.role = Some(role.to_owned());
        e.kind = source.to_owned();
        e.text = body.to_owned();
        e.timestamp =
            msg.pointer("/metadata/created_at").and_then(common::timestamp).or(e.timestamp);
        let ext = &msg["metadata"]["extensions"];
        if role == "system"
            && let Some(name) = history_file(source, body)
        {
            e.references.push(Reference {
                kind: "attachment".into(),
                target: format!("summaries/{name}"),
                end_byte_offset: None,
                end_ordinal_exclusive: None,
            });
        }
        if let Some(thinking) =
            msg.pointer("/thinking/thinking").and_then(Value::as_str).filter(|s| !s.is_empty())
        {
            blocks.push(json!({"type":"thinking","thinking":thinking}));
        }
        if role == "tool" {
            blocks.push(json!({
                "type":"tool_result","tool_use_id":msg["tool_call_id"],"content":body,
                "is_error":ext["chisel/tool_result_meta"]["success"]==false
            }));
        } else if !body.is_empty() {
            blocks.push(json!({"type":"text","text":body}));
        }
        if let Some(calls) = msg["tool_calls"].as_array() {
            for c in calls {
                blocks.push(
                    json!({"type":"tool_use","id":c["id"],"name":c["name"],"input":c["arguments"]}),
                );
            }
        }
        if let Some(images) = msg.get_mut("images").and_then(Value::as_array_mut) {
            for image in images {
                let Some(data) =
                    image.get_mut("base64_data").filter(|v| v.is_string()).map(Value::take)
                else {
                    blocks.push(json!({"type":"unread"}));
                    continue;
                };
                blocks.push(json!({"type":"image","mimeType":image["mime_type"],"data":data}));
            }
        }
        e.payload = json!({
            "kind":e.kind,"nodeId":e.native_id,"parentNodeId":e.parent_id,"humanInput":user,
            "message":{"id":msg["message_id"],"role":e.role,"model":msg["metadata"]["generation_model"],"content":blocks},
            "subagentId":msg["metadata"]["extensions"]["subagent/agent_id"]
        });
        if e.role.as_deref() == Some("tool")
            && let Some(ops) = msg.pointer_mut("/metadata/extensions/chisel~1file_operations")
        {
            e.payload["fileOperations"] = ops.take();
        }
        e
    }
}

fn history_file<'a>(source: &str, text: &'a str) -> Option<&'a str> {
    let name = match source {
        "system" => {
            text.rsplit_once("Note, the full conversation will be saved to a history file (")?
                .1
                .split_once("). The full path will be provided")?
                .0
        }
        "compaction" => {
            let mut lines = text.lines();
            if lines.next()?
                != "You are continuing work from a previous conversation thread. Below is a summary of the previous conversation thread:"
            {
                return None;
            }
            let path = lines
                .next()?
                .strip_prefix("Full conversation history saved at ")?
                .strip_suffix('.')?;
            if lines.next()? != "Summary:" {
                return None;
            }
            path.rsplit_once("/summaries/").or_else(|| path.rsplit_once("\\summaries\\"))?.1
        }
        _ => return None,
    };
    let hex = name.strip_prefix("history_")?.strip_suffix(".md")?;
    (hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(name)
}

pub(crate) fn classify(row: &mut RecordInterpretation, layout: &NodeColumns, value: &Value) {
    // A retained scan supplies the physical row. Publication already decoded it.
    let decoded;
    let v = if value["type"] == "row" {
        decoded = layout.event(value, row.locator.ordinal.0);
        &decoded.payload
    } else {
        value
    };
    if v["kind"] == "unknown_record" {
        row.unknown(0);
        return;
    }
    let m = &v["message"];
    row.native_id = v["nodeId"].as_str().map(str::to_owned);
    row.parent_id = v["parentNodeId"].as_str().map(str::to_owned);
    if m["role"] == "assistant" {
        row.response_id = m["id"].as_str().map(str::to_owned);
    }
    if let Some(blocks) = m["content"].as_array() {
        for (n, b) in blocks.iter().enumerate() {
            match (m["role"].as_str(), b["type"].as_str()) {
                (Some("user"), Some("text")) if v["humanInput"] == true => {
                    row.text(n, AuthoredClass::User, &b["text"])
                }
                (Some("assistant"), Some("text")) => row.text(n, AuthoredClass::Agent, &b["text"]),
                (Some("assistant"), Some("thinking")) => {
                    row.text(n, AuthoredClass::Thinking, &b["thinking"])
                }
                (_, Some("unread")) => row.unknown(n),
                _ => row.cold(n),
            }
        }
    }
}

pub(crate) fn parts(event: &NativeEvent) -> Vec<RecordPart> {
    if event.kind == "unknown_record" {
        return vec![];
    }
    // The reader folds text from a system role and hides/shows thinking separately.
    let mut display = parts::content(&event.payload["message"]["content"], PartKind::Text);
    if let Some(operations) = event.payload["fileOperations"].as_array() {
        for op in operations {
            if let Some(change) = file_change(op) {
                if let Some(result) = display.iter_mut().find(|p| p.kind == PartKind::CallResult) {
                    result.text.push('\n');
                    result.text.push_str(&change);
                } else {
                    display.push(RecordPart::new(PartKind::CallResult, change));
                }
            }
        }
    }
    display
}

fn file_change(op: &Value) -> Option<String> {
    let path = op["file_path"].as_str()?;
    match op["operation"].as_str()? {
        "create" => Some(format!("{path}\n{}", op["contents"].as_str()?)),
        "edit" => Some(
            similar::TextDiff::from_lines(
                op["prev_contents"].as_str()?,
                op["new_contents"].as_str()?,
            )
            .unified_diff()
            .context_radius(3)
            .header(path, path)
            .to_string(),
        ),
        "delete" => Some(format!("Deleted {path}")),
        _ => None,
    }
}
