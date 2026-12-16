//! Conversation exports follow a published reader line. Original files come from retained
//! revisions, including child conversations. HTML is drawn like the reader (`export_html.rs`).
//! Destination choice and atomic install are the caller's.
use super::{
    WindowQuery,
    reader::{Anchor, View},
};
use crate::{
    Archive, Error, Result,
    export::ExportFormat,
    read_model::{JobControl, ReaderPublication},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    io::{Read, Write},
    path::Path,
};

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ConversationFormat {
    Markdown,
    Html,
    Jsonl,
    Originals,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConversationExport {
    pub locale: Option<super::export_html::ExportLocale>,
    /// The IANA zone the window shows times in, so the HTML writes the times
    /// the reader shows; without it, this computer's zone.
    pub time_zone: Option<String>,
    pub id: String,
    pub format: ConversationFormat,
    pub publication: Option<String>,
    pub branch: Option<String>,
    pub leaf: Option<u64>,
}
impl ConversationFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Markdown => "md",
            Self::Html => "html",
            Self::Jsonl => "jsonl",
            Self::Originals => "tar",
        }
    }
}
impl Archive {
    pub fn export_conversation(
        &self,
        q: &ConversationExport,
        out: &mut dyn Write,
        collapse_tools: bool,
        show_thinking: bool,
    ) -> Result<()> {
        self.export_conversation_with_job(
            q,
            out,
            collapse_tools,
            show_thinking,
            &JobControl::default(),
        )
    }
    /// The window can stop an archive read between writes, including native frame replay.
    pub fn export_conversation_with_job(
        &self,
        q: &ConversationExport,
        out: &mut dyn Write,
        collapse_tools: bool,
        show_thinking: bool,
        job: &JobControl,
    ) -> Result<()> {
        job.cancel.check()?;
        let h = self.screen_head(&q.id, q.publication.as_deref())?;
        match q.format {
            ConversationFormat::Originals => self.export_originals(&h, out, job)?,
            ConversationFormat::Jsonl => {
                self.write_normalized_with_job(&q.id, ExportFormat::Jsonl, out, job)?;
            }
            ConversationFormat::Html => {
                self.export_html(q, &h, out, collapse_tools, show_thinking, job)?;
            }
            ConversationFormat::Markdown => {
                let header = self.chat_header(&q.id)?;
                let title = header["summary"]["title"].as_str().unwrap_or("");
                let locale = q.locale.unwrap_or_default();
                let display = self.insight_preferences()?;
                writeln!(out, "# {title}\n")?;
                let mut query = WindowQuery {
                    from_evidence: true,
                    id: q.id.clone(),
                    publication: Some(h.publication.0.clone()),
                    branch: q.branch.clone(),
                    leaf: q.leaf,
                    view: View::Visible,
                    anchor: Anchor::Start,
                    before: None,
                    limit: Some(32),
                    request_id: None,
                    show_cost: Some(display.show_cost),
                    estimate_cost: Some(display.estimate_cost),
                };
                loop {
                    let page = self.chat_window(&query, job)?;
                    for row in page["rows"].as_array().expect("reader window rows") {
                        let role = row["role"].as_str().or(row["kind"].as_str()).unwrap_or("");
                        writeln!(out, "## {}\n", locale.label(role))?;
                        let full;
                        let parts = if row["truncated"] == true {
                            full = self.full_export_parts(&h, row, job)?;
                            &full
                        } else {
                            &row["parts"]
                        };
                        for p in parts.as_array().into_iter().flatten() {
                            let kind = p["kind"].as_str().unwrap_or("text");
                            let text = p["text"].as_str().unwrap_or("");
                            if kind == "thinking" && !show_thinking {
                                continue;
                            }
                            if matches!(kind, "callInput" | "callResult" | "thinking") {
                                let label = if kind == "callInput" {
                                    text.lines().next().unwrap_or(kind)
                                } else {
                                    locale.label(kind)
                                };
                                if kind == "thinking" {
                                    writeln!(out, "{text}\n")?;
                                } else {
                                    writeln!(out, "- {label}")?;
                                }
                            } else {
                                writeln!(out, "{text}\n")?;
                            }
                        }
                        for chip in row["attachments"].as_array().into_iter().flatten() {
                            let label = chip["name"]
                                .as_str()
                                .or(chip["kind"].as_str())
                                .unwrap_or("attachment");
                            writeln!(out, "[{label}]")?;
                        }
                    }
                    let Some(rank) = page["next"].as_u64() else { break };
                    query.anchor = Anchor::Rank { rank };
                }
            }
        }
        // Leave the staged output cancellable after progress reaches the window, even for a
        // single short conversation. Each export pays the test delay only once.
        #[cfg(debug_assertions)]
        crate::debug_delay::wait(
            crate::debug_delay::configured("PATHKEEP_TEST_AGENT_EXPORT_DELAY_US"),
            &job.cancel,
        )?;
        self.screen_head(&q.id, Some(&h.publication.0))?;
        Ok(())
    }

    fn full_export_parts(
        &self,
        h: &ReaderPublication,
        row: &Value,
        job: &JobControl,
    ) -> Result<Value> {
        let source = row["sourceId"].as_str().unwrap_or_default();
        let ordinal = row["ordinal"]
            .as_u64()
            .ok_or_else(|| Error::Integrity("missing row ordinal".into()))?;
        self.full_parts(h, source, ordinal, job)
    }

    /// Every part of a record the reader window cut short, read from the backup.
    pub(super) fn full_parts(
        &self,
        h: &ReaderPublication,
        source: &str,
        ordinal: u64,
        job: &JobControl,
    ) -> Result<Value> {
        let (version, _) = self.member_version(h, source)?;
        let mut record = self.evidence_record(&version, ordinal, job)?;
        self.filter_fallback_parts(&version, std::iter::once((ordinal, &mut record.parts)), job)?;
        Ok(json!(record.parts.into_iter().map(|p|{
            use crate::read_model::PartKind::*;
            json!({"kind":match p.kind { Text=>"text",Thinking=>"thinking",CallInput=>"callInput",CallResult=>"callResult"},"text":p.text})
        }).collect::<Vec<_>>()))
    }

    fn export_originals(
        &self,
        head: &ReaderPublication,
        out: &mut dyn Write,
        job: &JobControl,
    ) -> Result<()> {
        let mut tar = tar::Builder::new(out);
        let mut pending = vec![head.clone()];
        let mut seen = HashSet::new();
        while let Some(h) = pending.pop() {
            job.cancel.check()?;
            if !seen.insert(h.conversation_id.clone()) {
                continue;
            }
            let mut cascade = None;
            let mut after = None;
            loop {
                let members = self.reader_sources(&h, after.as_deref(), 64)?;
                if members.is_empty() {
                    break;
                }
                after = members.last().map(|m| m.source_id.clone());
                for m in members {
                    use sha2::{Digest, Sha256};
                    let directory =
                        Path::new(&m.harness).join(hex::encode(Sha256::digest(m.root.as_bytes())));
                    let mut name = directory.join(&m.relative_path);
                    if crate::adapters::adapter(m.harness.parse()?)
                        .sqlite_transcript(&m.relative_path)
                        .is_some()
                    {
                        name.as_mut_os_string()
                            .push(format!(".{}.jsonl", crate::sqlite::SQLITE_EVIDENCE_FORMAT));
                    }
                    self.append_original(&mut tar, &name, m.revision, m.bytes, job)?;
                    if m.harness == "antigravity" {
                        cascade = Some(m.native_id);
                    }
                }
            }
            if let Some(id) = cascade {
                self.export_cascade_files(&mut tar, &id, job)?;
            }
            let mut after = None;
            loop {
                let children = self.reader_children(&h, after.as_deref(), 64)?;
                if children.is_empty() {
                    break;
                }
                after = children.last().cloned();
                for id in children {
                    pending.push(self.reader_header(&id)?);
                }
            }
        }
        tar.finish()?;
        Ok(())
    }
    fn append_original(
        &self,
        tar: &mut tar::Builder<&mut dyn Write>,
        path: &Path,
        revision: i64,
        size: u64,
        job: &JobControl,
    ) -> Result<()> {
        let mut header = tar::Header::new_gnu();
        header.set_size(size);
        header.set_mode(0o600);
        let mut reader = self.raw_reader(revision)?.with_scan_control(job);
        tar.append_data(&mut header, path, &mut reader)?;
        if reader.read(&mut [0])? != 0 {
            return Err(Error::Integrity("original file exceeds its published size".into()));
        }
        Ok(())
    }

    fn export_cascade_files(
        &self,
        tar: &mut tar::Builder<&mut dyn Write>,
        id: &str,
        job: &JobControl,
    ) -> Result<()> {
        use sha2::{Digest, Sha256};
        use vault_store::{Db, params};
        // A migration copy may still own files after its body has been deleted.
        let roots = self.store.read(Db::AgentHistoryEvidence, |tx| {
            tx.query("SELECT DISTINCT root FROM ah_sources WHERE harness='antigravity'", (), |r| {
                Ok(r.get::<String>(0)?)
            })
        })?;
        for root in roots {
            let directory =
                Path::new("antigravity").join(hex::encode(Sha256::digest(root.as_bytes())));
            for prefix in [
                format!("brain/{id}/"),
                format!("browser_recordings/{id}/"),
                format!("annotations/{id}.pbtxt"),
            ] {
                let mut after = String::new();
                loop {
                    job.cancel.check()?;
                    let (root, lower, upper, cursor) = (
                        root.clone(),
                        prefix.clone(),
                        format!("{prefix}{}", char::MAX),
                        after.clone(),
                    );
                    let rows=self.store.read(Db::AgentHistoryEvidence,move|tx|tx.query(
                        "SELECT s.relative_path,r.id,r.byte_len FROM ah_sources s JOIN ah_revisions r ON r.id=s.latest_revision_id
                         WHERE s.harness='antigravity' AND s.root=?1 AND s.relative_path>=?2 AND s.relative_path<?3
                         AND s.relative_path>?4 ORDER BY s.relative_path LIMIT 128",
                        params![root,lower,upper,cursor],|r|Ok((r.get::<String>(0)?,r.get::<i64>(1)?,r.get::<i64>(2)? as u64))))?;
                    if rows.is_empty() {
                        break;
                    }
                    for (path, revision, bytes) in rows {
                        self.append_original(tar, &directory.join(&path), revision, bytes, job)?;
                        after = path;
                    }
                }
            }
        }
        Ok(())
    }
}
