//! Read an attachment by its issued conversation record and binding. Display
//! paths are labels; expansion uses only the archive.
use crate::{Archive, Error, Result, read_model::JobControl};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Read;
use vault_store::{Db, OptionalRow, params};

/// Attach records that preceded the first turn to that turn, or to their own record.
pub(super) fn place_leading(
    tx: &vault_store::Session<'_>,
    publication: &str,
    source: &str,
) -> vault_store::Result<()> {
    let first: Option<i64> = tx.query_one(
        "SELECT min(ordinal) FROM ah_chat_turn WHERE publication=?1 AND source=?2",
        params![publication, source],
        |r| Ok(r.get(0)?),
    )?;
    loop {
        let rows = tx.query("SELECT rowid,ordinal FROM ah_chat_attachment WHERE publication=?1 AND source=?2 AND display_ordinal=-1 LIMIT 128",
            params![publication, source], |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)))?;
        if rows.is_empty() {
            return Ok(());
        }
        for (row, ordinal) in rows {
            tx.execute(
                "UPDATE ah_chat_attachment SET display_ordinal=?1 WHERE rowid=?2",
                params![first.unwrap_or(ordinal), row],
            )?;
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttachmentQuery {
    pub request_id: Option<String>,
    pub id: String,
    pub publication: String,
    pub source_id: String,
    pub ordinal: u64,
    pub key: String,
    pub offset: u64,
    pub limit: usize,
}

pub(crate) struct InlineAttachment<'a> {
    key: String,
    tool_call_id: Option<&'a str>,
    display: bool,
    data: &'a str,
    mime: Option<&'a str>,
}
#[derive(Default, Debug, PartialEq, Clone, serde::Serialize, Deserialize)]
pub(crate) struct Descriptor {
    pub(crate) tool_call_id: Option<String>,
    pub(crate) key: String,
    pub(crate) mime: Option<String>,
    bytes: u64,
}
impl Descriptor {
    pub(crate) fn wire(&self) -> Value {
        let mut chip = json!({"kind":"attachment","availability":"inline","key":self.key,"mimeType":self.mime,"bytes":self.bytes});
        if let Some(id) = &self.tool_call_id {
            chip["toolCallId"] = json!(id);
        }
        chip
    }
}
impl InlineAttachment<'_> {
    pub(crate) fn display_descriptor(&self) -> Option<Descriptor> {
        self.display.then(|| Descriptor {
            key: self.key.clone(),
            tool_call_id: self.tool_call_id.map(str::to_owned),
            mime: self.mime.map(str::to_owned),
            bytes: self.size() as u64,
        })
    }
    fn size(&self) -> usize {
        (self.data.len() / 4) * 3
            - self
                .data
                .bytes()
                .rev()
                .take_while(|b| *b == b'=')
                .take(2)
                .count()
                .min(self.data.len() / 4 * 3)
    }
}
fn image_data(block: &Value) -> Option<(&str, Option<&str>)> {
    if let Some(data) = block["data"].as_str().or_else(|| block.pointer("/source/data")?.as_str()) {
        let mime =
            block["mimeType"].as_str().or_else(|| block.pointer("/source/media_type")?.as_str());
        return Some((data, mime));
    }
    let url = match block["type"].as_str() {
        Some("inputImage") => &block["imageUrl"],
        Some("inputAudio") => &block["audioUrl"],
        _ => &block["image_url"],
    }
    .as_str()?
    .strip_prefix("data:")?;
    let (header, data) = url.split_once(',')?;
    let media_type = header.strip_suffix(";base64")?.split(';').next().filter(|s| !s.is_empty());
    Some((data, media_type))
}

pub(crate) fn inline<'a>(
    harness: &str,
    record: &'a Value,
    sqlite_transcript: bool,
) -> Vec<InlineAttachment<'a>> {
    let mut images = Vec::new();
    let (mut top, mut nested) = (0, 0);
    let mut collect = |block: &'a Value, is_nested, tool_call_id, display| {
        if !(matches!(block["type"].as_str(), Some("image" | "input_image"))
            || is_nested
                && matches!(
                    block["type"].as_str(),
                    Some("output_image" | "inputImage" | "inputAudio")
                )
            || sqlite_transcript && crate::read_model::parts::media_block(block))
        {
            return;
        }
        let Some((data, mime)) = image_data(block) else { return };
        let (prefix, index) =
            if is_nested { ("inline-nested", &mut nested) } else { ("inline", &mut top) };
        images.push(InlineAttachment {
            key: format!("{prefix}-{index}"),
            tool_call_id,
            display,
            data,
            mime,
        });
        *index += 1;
    };
    let p = &record["payload"];
    if harness == "codex"
        && record["type"] == "response_item"
        && p["type"] == "message"
        && p["role"] == "user"
        && let Some(labels) = crate::adapters::codex::user_content::InputLabels::read(p)
    {
        // Issue every native key in its original position, including hidden media.
        // Previously published attachment locators must still read the same bytes.
        for (n, block) in p["content"].as_array().into_iter().flatten().enumerate() {
            collect(
                block,
                false,
                None,
                matches!(
                    labels.part(n),
                    crate::adapters::codex::user_content::InputPart::Media
                        | crate::adapters::codex::user_content::InputPart::LegacyMedia
                ),
            );
        }
    } else {
        crate::adapters::media::visit(harness, record, |block, nested, call| {
            collect(block, nested, call, true)
        });
    }
    images
}
impl Archive {
    pub fn chat_attachment(&self, q: &AttachmentQuery, job: &JobControl) -> Result<Value> {
        if !(1..=65_536).contains(&q.limit) {
            return Err(Error::InvalidInput("attachment limit must be 1..65536 bytes".into()));
        }
        let _guard = self.jobs.enter_window(&job.cancel)?;
        let h = self.screen_head(&q.id, Some(&q.publication))?;
        let (version, end) = self.member_version(&h, &q.source_id)?;
        if q.ordinal >= end {
            return Err(Error::NotFound("attachment record".into()));
        }
        let ordinal = q.ordinal as i64;
        let key = q.key.clone();
        let (total, bytes) = if key.starts_with("inline-") {
            let (parsed, sqlite_transcript) = self.attachment_record(&version, q.ordinal, job)?;
            let image = inline(&self.source(&q.source_id)?.harness, &parsed, sqlite_transcript)
                .into_iter()
                .find(|img| img.key == key)
                .ok_or_else(|| Error::NotFound("inline image".into()))?;
            let size = image.size();
            let start = q.offset.min(size as u64) as usize;
            let end = start.saturating_add(q.limit).min(size);
            let decoded = STANDARD
                .decode(&image.data.as_bytes()[start / 3 * 4..end.div_ceil(3) * 4])
                .map_err(|_| Error::InvalidInput("invalid image encoding".into()))?;
            let skip = start % 3;
            (size as u64, decoded.into_iter().skip(skip).take(end - start).collect::<Vec<_>>())
        } else {
            let (attempt, revision) = self.store.read(Db::AgentHistoryReadModel, move |s| {
                s.query_one(
                    "SELECT attempt,revision FROM ah_reader_version WHERE token=?1",
                    [version],
                    |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
                )
            })?;
            let check = key.clone();
            let known=self.store.read(Db::AgentHistoryReadModel,move|s|s.query_one("SELECT EXISTS(SELECT 1 FROM ah_event_references WHERE projection_id=?1 AND ordinal=?2 AND reference_key=?3)",params![attempt,ordinal,check],|r|Ok(r.get::<i64>(0)?!=0)))?;
            if !known {
                return Err(Error::NotFound("record attachment".into()));
            }
            let target=self.store.read(Db::AgentHistoryEvidence,move|s|s.query_one("SELECT target_revision FROM ah_reference_bindings WHERE parent_revision=?1 AND reference_key=?2 ORDER BY id DESC LIMIT 1",params![revision,key],|r|Ok(r.get::<i64>(0)?)).optional())?.ok_or_else(||Error::NotFound("retained attachment".into()))?;
            let info = self.revision(target)?;
            if !info.bytes_retained {
                return Err(Error::NotFound("attachment bytes expired".into()));
            }
            let mut bytes = vec![];
            if q.offset < info.byte_len {
                self.raw_window(&info, q.offset, (q.limit as u64).min(info.byte_len - q.offset))
                    .read_to_end(&mut bytes)?;
            }
            (info.byte_len, bytes)
        };
        self.screen_head(&q.id, Some(&q.publication))?;
        let end = q.offset.saturating_add(bytes.len() as u64);
        Ok(json!({"bytes":bytes,"totalBytes":total,"next":(end<total).then_some(end)}))
    }
}

#[cfg(test)]
mod nested_tests {
    use super::*;
    use crate::{Harness, SourceRoot};
    use std::fs;

    #[test]
    fn result_images_keep_their_bytes_keys_and_html_calls() {
        let tmp = tempfile::tempdir().unwrap();
        let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
        let gif = |n: u8| [b"GIF89a".as_slice(), &[n]].concat();
        let data = |n| STANDARD.encode(gif(n));
        let image = |n| json!({"type":"image","source":{"type":"base64","media_type":"image/gif","data":data(n)}});
        let claude = tmp.path().join("Claude");
        let codex = tmp.path().join("Codex");
        let chat = claude.join("projects/one/chat.jsonl");
        let rollout = codex.join("sessions/rollout-codex.jsonl");
        let logs = [
            (
                &chat,
                vec![
                    json!({"type":"user","sessionId":"chat","uuid":"u","message":{"role":"user","content":[{"type":"text","text":"look"},{"type":"output_image","data":data(4)},image(0)]}}),
                    json!({"type":"assistant","sessionId":"chat","uuid":"a","parentUuid":"u","message":{"role":"assistant","content":[
                    {"type":"tool_use","id":"one","name":"ViewFirst","input":{}},{"type":"tool_use","id":"two","name":"ViewSecond","input":{}}]}}),
                    json!({"type":"user","sessionId":"chat","uuid":"r","parentUuid":"a","message":{"role":"user","content":[
                    {"type":"tool_result","tool_use_id":"two","content":[image(2)]},{"type":"tool_result","tool_use_id":"one","content":[image(1)]}]}}),
                ],
            ),
            (
                &rollout,
                vec![
                    json!({"type":"session_meta","payload":{"id":"codex","cwd":"/project"}}),
                    json!({"type":"response_item","payload":{"type":"function_call","call_id":"cx","name":"ViewCodex","arguments":"{}"}}),
                    json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"cx","output":[
                    {"type":"output_image","image_url":format!("data:image/gif;base64,{}",data(3))}]}}),
                ],
            ),
        ];
        for (path, records) in logs {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, records.into_iter().map(|r| format!("{r}\n")).collect::<String>())
                .unwrap();
        }
        archive
            .backup(
                &[
                    SourceRoot { harness: Harness::ClaudeCode, root: claude },
                    SourceRoot { harness: Harness::Codex, root: codex },
                ],
                &Default::default(),
            )
            .unwrap();
        for item in archive.list_sessions(&Default::default()).unwrap().items {
            let h = archive.chat_header(&item.id).unwrap();
            let cases = if item.harness == Harness::Codex {
                vec![(2, "inline-nested-0", 3, "ViewCodex")]
            } else {
                vec![
                    (0, "inline-0", 0, ""),
                    (2, "inline-nested-0", 2, "ViewSecond"),
                    (2, "inline-nested-1", 1, "ViewFirst"),
                ]
            };
            let mut html = Vec::new();
            archive
                .export_conversation(
                    &serde_json::from_value(json!({"id":item.id,"format":"html","locale":"en"}))
                        .unwrap(),
                    &mut html,
                    false,
                    true,
                )
                .unwrap();
            let html = String::from_utf8(html).unwrap();
            for (ordinal, key, n, name) in cases {
                let q = serde_json::from_value(
                    json!({"id":item.id,"publication":h["publication"],"sourceId":item.source_id,
                    "ordinal":ordinal,"key":key,"offset":0,"limit":32}),
                )
                .unwrap();
                let bytes = archive
                    .chat_attachment(&q, &Default::default())
                    .unwrap_or_else(|e| panic!("{key}: {e}"));
                assert_eq!(
                    serde_json::from_value::<Vec<u8>>(bytes["bytes"].clone()).unwrap(),
                    gif(n)
                );
                let src = format!("data:image/gif;base64,{}", data(n));
                assert!(html.contains(&src), "{key} absent from export");
                if !name.is_empty() {
                    let call = html
                        .split("<li><details class=\"call\">")
                        .skip(1)
                        .map(|s| s.split("</li>").next().unwrap())
                        .find(|s| s.contains(name))
                        .unwrap_or_else(|| panic!("missing call {name}"));
                    assert!(call.contains(&src), "image {n} belongs inside {name}");
                }
            }
        }
    }
}
