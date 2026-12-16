//! Responsibilities: map native steps to existing message, tool and attachment representations.
//! Not responsible for: opening references or assigning child prompt ownership.

use super::{proto::*, *};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

pub(super) fn kind(n: i32) -> String {
    let known = match n {
        5 => "CODE_ACTION",
        7 => "GREP_SEARCH",
        8 => "VIEW_FILE",
        9 => "LIST_DIRECTORY",
        14 => "USER_INPUT",
        15 => "PLANNER_RESPONSE",
        17 => "ERROR_MESSAGE",
        21 => "RUN_COMMAND",
        23 => "CHECKPOINT",
        31 => "READ_URL_CONTENT",
        33 => "SEARCH_WEB",
        90 => "EPHEMERAL_MESSAGE",
        98 => "CONVERSATION_HISTORY",
        101 => "SYSTEM_MESSAGE",
        127 => "INVOKE_SUBAGENT",
        132 => "GENERIC",
        138 => "ASK_QUESTION",
        _ => return format!("unknown_step_{n}"),
    };
    known.into()
}

fn reference(refs: &mut Vec<Reference>, kind: &str, target: &str) {
    if !target.is_empty() {
        refs.push(Reference {
            kind: kind.into(),
            target: target.into(),
            end_byte_offset: None,
            end_ordinal_exclusive: None,
        });
    }
}
fn media_block(mime: String, data: String) -> Value {
    let family = mime.split('/').next().unwrap_or_default();
    let kind = if family.eq_ignore_ascii_case("image") {
        "image"
    } else if family.eq_ignore_ascii_case("audio") {
        "audio"
    } else if family.eq_ignore_ascii_case("video") {
        "video"
    } else {
        "file"
    };
    json!({"type":kind,"mimeType":mime,"data":data})
}
fn media(m: Media, blocks: &mut Vec<Value>, refs: &mut Vec<Reference>) {
    reference(refs, "attachment", &m.uri);
    if !m.data.is_empty() {
        blocks.push(media_block(m.mime, STANDARD.encode(m.data)));
    }
}
fn image(m: Image, blocks: &mut Vec<Value>, refs: &mut Vec<Reference>) {
    reference(refs, "attachment", &m.uri);
    if !m.data.is_empty() {
        blocks.push(media_block(m.mime, m.data));
    }
}
fn first(a: String, b: String) -> String {
    if a.is_empty() { b } else { a }
}
fn text_block(blocks: &mut Vec<Value>, text: &str) {
    if !text.is_empty() {
        blocks.push(json!({"type":"text","text":text}));
    }
}

fn document_text(d: Document, blocks: &mut Vec<Value>, refs: &mut Vec<Reference>) -> String {
    if let Some(m) = d.image {
        image(m, blocks, refs);
    }
    if let Some(m) = d.media {
        media(m, blocks, refs);
    }
    nonempty(d.text)
        .or_else(|| nonempty(d.summary))
        .unwrap_or_else(|| d.chunks.into_iter().map(|c| c.text).collect::<Vec<_>>().join("\n"))
}

pub(crate) fn event(step: Step, ordinal: u64) -> NativeEvent {
    let name = kind(step.kind);
    let meta = step.metadata.unwrap_or_default();
    let mut blocks = Vec::new();
    let mut refs = Vec::new();
    let mut native_id = None;
    let mut text = String::new();
    let mut role = "system";
    let call_id = meta.call.as_ref().map(|c| c.id.as_str());
    match step.kind {
        14 => {
            let u = step.user.unwrap_or_default();
            role = if meta.source == 4 { "user" } else { "system" };
            native_id = nonempty(u.id);
            let mut pieces: Vec<_> = u.items.into_iter().filter_map(|v| nonempty(v.text)).collect();
            if pieces.is_empty()
                && let Some(s) = nonempty(first(u.response, u.query))
            {
                pieces.push(s);
            }
            for c in u.comments {
                if !c.comment.is_empty() {
                    pieces.push(c.comment);
                }
                reference(&mut refs, "attachment", &c.uri);
            }
            text = pieces.join("\n");
            for p in pieces {
                text_block(&mut blocks, &p);
            }
            for m in u.media {
                media(m, &mut blocks, &mut refs);
            }
            for m in u.images {
                image(m, &mut blocks, &mut refs);
            }
        }
        15 => {
            let r = step.response.unwrap_or_default();
            role = "assistant";
            native_id = nonempty(r.id);
            if !r.thinking.is_empty() {
                blocks.push(json!({"type":"thinking","thinking":r.thinking}));
            }
            text = first(r.modified, r.text);
            text_block(&mut blocks, &text);
            for c in r.calls {
                blocks.push(json!({"type":"tool_use","id":c.id,"name":c.name,"input":c.arguments}));
            }
            for m in r.media {
                media(m, &mut blocks, &mut refs);
            }
        }
        17 => {
            if let Some(e) = step.error_message.and_then(|m| m.error).or(step.error) {
                text = first(e.user, first(e.short, e.full));
            }
            text_block(&mut blocks, &text);
        }
        23 => {
            let c = step.checkpoint.unwrap_or_default();
            text = first(c.summary, c.intent);
            text_block(&mut blocks, &text);
            for a in c.artifacts {
                reference(&mut refs, "attachment", &a.uri);
            }
        }
        90 | 98 | 101 => {
            if let Some(e) = step.ephemeral {
                text = e.text;
                for m in e.media.into_iter().chain(e.attachments) {
                    media(m, &mut blocks, &mut refs);
                }
            } else if let Some(m) = step.history {
                text = m.text;
            } else if let Some(m) = step.system {
                text = m.text;
                for item in m.media {
                    media(item, &mut blocks, &mut refs);
                }
            }
            text_block(&mut blocks, &text);
        }
        5 | 7 | 8 | 9 | 21 | 31 | 33 | 127 | 132 | 138 => {
            role = "tool";
            text = if let Some(v) = step.generic.and_then(|v| v.result) {
                reference(&mut refs, "tool-output", &v.output_uri);
                for m in v.media {
                    media(m, &mut blocks, &mut refs);
                }
                nonempty(v.text).unwrap_or_else(|| {
                    v.value
                        .map(|v| v.json())
                        .or_else(|| v.object.map(|o| o.json()))
                        .map(|v| v.to_string())
                        .unwrap_or_default()
                })
            } else if let Some(v) = step.command {
                v.combined.map(|v| first(v.full, v.truncated)).unwrap_or_else(|| {
                    [v.stdout, v.stderr]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n")
                })
            } else if let Some(v) = step.view {
                if let Some(m) = v.media {
                    media(m, &mut blocks, &mut refs);
                }
                if let Some(m) = v.image {
                    image(m, &mut blocks, &mut refs);
                }
                v.content
            } else if let Some(v) = step.list {
                if v.entries.is_empty() {
                    v.children.join("\n")
                } else {
                    v.entries.into_iter().map(|e| e.name).collect::<Vec<_>>().join("\n")
                }
            } else if let Some(v) = step.grep {
                first(
                    v.output,
                    v.matches.into_iter().map(|m| m.content).collect::<Vec<_>>().join("\n"),
                )
            } else if let Some(v) = step.edit {
                v.description
            } else if let Some(v) = step.web {
                let docs = v
                    .documents
                    .into_iter()
                    .map(|d| document_text(d, &mut blocks, &mut refs))
                    .collect::<Vec<_>>();
                first(v.summary, docs.join("\n"))
            } else if let Some(v) = step.url {
                reference(&mut refs, "tool-output", &v.content_path);
                v.document.map(|d| document_text(d, &mut blocks, &mut refs)).unwrap_or_default()
            } else if let Some(v) = step.ask {
                v.questions.into_iter().map(|q| q.text).collect::<Vec<_>>().join("\n")
            } else {
                String::new()
            };
            text = first(text, meta.tool_summary);
            blocks.push(json!({"type":"tool_result","tool_use_id":call_id,"content":text,"is_error":step.status==7}));
        }
        _ => {}
    }
    let usage=meta.usage.as_ref().map(|u|json!({"input":u.input,"output":u.output,"cacheRead":u.cache_read,"cacheWrite":u.cache_write}));
    let model = meta.usage.map(|u| u.model).filter(|m| *m != 0).unwrap_or(meta.model);
    let model = meta
        .model_info
        .and_then(|m| nonempty(m.name))
        .or_else(|| (model != 0).then(|| model.to_string()));
    let has_media_reference = refs.iter().any(|r| r.kind == "attachment");
    NativeEvent {
        ordinal,
        kind: name.clone(),
        role: Some(role.into()),
        timestamp: meta.created.and_then(|t| t.millis()),
        native_id: native_id.clone(),
        parent_id: None,
        text,
        references: refs,
        payload: json!({"kind":name,"hasMediaReference":has_media_reference,"stepType":step.kind,"status":step.status,"message":{"id":native_id,"role":role,"model":model,"content":blocks,"usage":usage}}),
    }
}

pub(crate) fn from_cell(value: &Value, ordinal: u64) -> NativeEvent {
    match sqlite_transcript::blob(value).and_then(|b| Step::decode(&*b).ok()) {
        Some(step) => event(step, ordinal),
        None => NativeEvent {
            ordinal,
            kind: "unknown_step_payload".into(),
            role: None,
            timestamp: None,
            native_id: None,
            parent_id: None,
            text: String::new(),
            payload: Value::Null,
            references: vec![],
        },
    }
}
