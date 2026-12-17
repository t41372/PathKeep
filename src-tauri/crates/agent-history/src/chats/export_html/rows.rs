//! One row of the conversation as the reader draws it (`row-view.tsx`): a rule
//! where the context changed, a prompt in its bubble with what it carried,
//! text the tool added folded to one line, a command the person ran, a thought
//! folded to one line, the reply in Markdown, and after them the subagents the
//! row sent, what the tool noted and, at a turn's end, the turn's line.
//!
//! The reader draws attachments only under a prompt. The file keeps every one
//! PathKeep has, because it is what the person takes away: a message that is
//! only an image stands on its sender's side like a prompt without words, an
//! image a tool returned sits inside its step's group, and any other row's
//! attachments follow the row.
//!
//! Responsibilities: drawing those, and a run of tool-only rows around its
//! group. Not responsible for: which rows join a run (`export_html.rs`), the
//! group and the cards themselves (`tools.rs`).
use super::{
    Page,
    model::{self, Attachment, Joins, Part, Row},
};
use crate::{Result, chats::AttachmentQuery};
use base64::{Engine, engine::general_purpose::STANDARD};

/// Bytes per attachment read: a multiple of three, so each piece encodes to
/// base64 without padding and the pieces join into one data URL.
const ATTACHMENT_PIECE: usize = 65_535;
/// Larger images stay a chip, as in the reader (`attachments.tsx`).
const THUMBNAIL_LIMIT: u64 = 16 * 1024 * 1024;

impl Page<'_> {
    /// A row on its own (`RowView` with place `alone`).
    pub(super) fn row<'r>(&mut self, row: &'r Row, joins: &Joins<'r>) -> Result<()> {
        let special = !row.draws_calls();
        let thinking =
            !special && self.show_thinking && row.parts.iter().any(|p| p.kind == "thinking");
        let calls =
            if special { Vec::new() } else { model::calls(std::slice::from_ref(row), joins) };
        let cards = self.sent_by(row);
        let attached = row.attachments.iter().any(|chip| chip.tool_call_id.is_none());
        let drawn = special
            || thinking
            || attached
            || row.has_text()
            || !calls.is_empty()
            || !cards.is_empty();
        if !drawn && row.notices.is_empty() && row.boundary.is_none() && row.footer.is_none() {
            return Ok(());
        }
        self.enter(row.turn())?;
        self.put("<div class=\"row\">\n")?;
        self.boundary(row)?;
        let parts = if special || thinking || row.has_text() {
            self.parts(row)?
        } else {
            std::borrow::Cow::Borrowed(&row.parts[..])
        };
        if row.prompt() {
            self.prompt(row, &parts)?;
        } else if row.tool_text() {
            self.tool_text(&parts)?;
        } else if row.person_command() {
            self.person_command(row, &parts)?;
        } else {
            if thinking {
                self.thinking(row, &parts)?;
            }
            if row.has_text() {
                if row.role.as_deref() == Some("assistant") {
                    self.put("<div class=\"reply\">")?;
                    super::markdown::markdown(self.out, &model::joined(&parts, "text"))?;
                    self.put("</div>\n")?;
                } else {
                    let role = row.role.as_deref().unwrap_or(&row.kind);
                    self.fold("fold other", None, role)?;
                    self.put("<p class=\"added\">")?;
                    self.text(&model::joined(&parts, "text"))?;
                    self.put("</p></details>\n")?;
                }
            }
            self.group(std::slice::from_ref(row), &calls, false)?;
        }
        if attached && !row.prompt() {
            if matches!(row.sender.as_deref(), Some("person" | "program")) && !row.has_text() {
                self.sent_only_attachments(row)?;
            } else {
                self.attachments(row, "chips start")?;
            }
        }
        self.cards(&cards)?;
        self.notices(row)?;
        self.footer(row)?;
        self.put("</div>\n")
    }

    /// Tool-only rows of one step: the start row draws the group of all their
    /// calls and the subagents they sent; each row then draws its own rule,
    /// notes and turn's line (`RunPlace` start and continued).
    pub(super) fn run<'r>(&mut self, rows: &'r [Row], joins: &Joins<'r>) -> Result<()> {
        let Some((first, rest)) = rows.split_first() else { return Ok(()) };
        let calls = model::calls(rows, joins);
        let mut cards = Vec::new();
        for row in rows {
            cards.extend(self.sent_by(row));
        }
        // Everything it had was drawn at the calls before it: what's left
        // is each row's own rule, notes and turn's line.
        let attached =
            rows.iter().any(|row| row.attachments.iter().any(|c| c.tool_call_id.is_none()));
        let rest = if calls.is_empty() && cards.is_empty() && !attached {
            rows
        } else {
            self.enter(first.turn())?;
            self.put("<div class=\"row\">\n")?;
            self.boundary(first)?;
            self.group(rows, &calls, true)?;
            if calls.is_empty() {
                // No group to keep them in.
                for row in rows {
                    self.attachments(row, "chips start")?;
                }
            }
            self.cards(&cards)?;
            self.notices(first)?;
            self.footer(first)?;
            self.put("</div>\n")?;
            rest
        };
        for row in rest {
            if row.boundary.is_none() && row.notices.is_empty() && row.footer.is_none() {
                continue;
            }
            self.enter(row.turn())?;
            self.put("<div class=\"row\">\n")?;
            self.boundary(row)?;
            self.notices(row)?;
            self.footer(row)?;
            self.put("</div>\n")?;
        }
        Ok(())
    }

    /// `<details class="…"><summary>` with an icon, a label and the chevron;
    /// the caller writes the body and closes it.
    pub(super) fn fold(&mut self, class: &str, icon: Option<&str>, label: &str) -> Result<()> {
        self.put(&format!("<details class=\"{class}\"><summary>"))?;
        if let Some(icon) = icon {
            self.put(&format!("<i class=\"i i-{icon}\"></i>"))?;
        }
        self.text(label)?;
        self.put("<i class=\"i i-chevron s12\"></i></summary>")
    }

    fn boundary(&mut self, row: &Row) -> Result<()> {
        let Some(boundary) = &row.boundary else { return Ok(()) };
        let w = self.words;
        if boundary.kind != "compaction" {
            self.put("<p class=\"divider\">")?;
            self.text(if boundary.kind == "context_edit" {
                w.context_edit()
            } else {
                w.missing_parent()
            })?;
            return self.put("</p>\n");
        }
        self.put(
            "<div class=\"compaction\">\n<p class=\"divider\"><i class=\"i i-minimize\"></i>",
        )?;
        self.text(&w.compaction(boundary.tokens_before))?;
        self.put("</p>\n")?;
        let summary = model::joined(&self.parts(row)?, "text");
        if summary.is_empty() {
            self.put("<p class=\"body\">")?;
            self.text(w.compaction_body())?;
            self.put("</p>\n")?;
        } else {
            self.put("<details><summary>")?;
            self.text(w.compaction_body())?;
            self.put("<span class=\"toggle\"><span class=\"show\">")?;
            self.text(w.show_summary())?;
            self.put("</span><span class=\"hide\">")?;
            self.text(w.hide_summary())?;
            self.put("</span></span></summary><div class=\"summary-text\">")?;
            self.text(&summary)?;
            self.put("</div></details>\n")?;
        }
        self.put("</div>\n")
    }

    /// A message in a bubble on the right: the person's, or a program's,
    /// which says so and is drawn quieter.
    fn prompt(&mut self, row: &Row, parts: &[Part]) -> Result<()> {
        let program = row.sender.as_deref() == Some("program");
        let time = row.at.and_then(|at| self.words.time(&self.zone, at));
        let who = if program { self.words.program(time) } else { self.words.you(time) };
        self.put("<div class=\"prompt\">\n<p class=\"who\">")?;
        if let Some(count) = row.version_count.filter(|n| *n > 1) {
            let (current, count) = self.version(row, count)?;
            self.put("<span class=\"version\">")?;
            self.text(&self.words.version(current, count))?;
            self.put("</span>")?;
        }
        self.put("<span>")?;
        self.text(&who)?;
        self.put(if program {
            "</span></p>\n<div class=\"bubble\" data-sender=\"program\">"
        } else {
            "</span></p>\n<div class=\"bubble\" data-sender=\"person\">"
        })?;
        self.text(&model::joined(parts, "text"))?;
        self.put("</div>\n")?;
        self.attachments(row, "chips")?;
        self.put("</div>\n")
    }

    /// A message that is only attachments: on its sender's side, with the
    /// prompt's line, so the turn it starts still reads as theirs.
    fn sent_only_attachments(&mut self, row: &Row) -> Result<()> {
        let time = row.at.and_then(|at| self.words.time(&self.zone, at));
        let who = if row.sender.as_deref() == Some("program") {
            self.words.program(time)
        } else {
            self.words.you(time)
        };
        self.put("<div class=\"prompt\">\n<p class=\"who\"><span>")?;
        self.text(&who)?;
        self.put("</span></p>\n")?;
        self.attachments(row, "chips")?;
        self.put("</div>\n")
    }

    /// Which version of a rewritten prompt this is, and of how many, as the
    /// reader's switch reads it: the first page of versions.
    fn version(&self, row: &Row, count: u64) -> Result<(Option<u64>, u64)> {
        let page = self.archive.chat_branches(
            &crate::chats::BranchesQuery {
                request_id: None,
                id: self.h.conversation_id.clone(),
                publication: Some(self.h.publication.0.clone()),
                after: None,
                children_after: None,
                in_session_subagents_after: None,
                source_id: Some(row.source_id.clone()),
                leaf_start: None,
                prompt_ordinal: Some(row.ordinal),
                version_after: None,
                limit: Some(200),
            },
            self.job,
        )?;
        let versions = &page["versions"];
        let at = versions["items"].as_array().and_then(|items| {
            items.iter().position(|item| item["ordinal"].as_u64() == Some(row.ordinal))
        });
        Ok((at.map(|n| n as u64 + 1), versions["count"].as_u64().unwrap_or(count)))
    }

    fn tool_text(&mut self, parts: &[Part]) -> Result<()> {
        let texts: Vec<&Part> =
            parts.iter().filter(|p| p.kind == "text" && p.omitted.is_none()).collect();
        let bytes = texts.iter().map(|p| p.text.len() as u64).sum();
        self.fold("fold small", None, &self.words.added(bytes))?;
        for part in texts.into_iter().filter(|p| !p.text.trim().is_empty()) {
            self.put("<p class=\"added\">")?;
            self.text(&part.text)?;
            self.put("</p>")?;
        }
        self.put("</details>\n")
    }

    /// pi's `!command`: the person's, so on their side, its output folded.
    fn person_command(&mut self, row: &Row, parts: &[Part]) -> Result<()> {
        let time = row.at.and_then(|at| self.words.time(&self.zone, at));
        self.put("<div class=\"prompt\">\n<p class=\"who\"><span>")?;
        self.text(&self.words.command(time))?;
        self.put("</span></p>\n<pre class=\"bubble command\">")?;
        self.text(model::nth(parts, "callInput", 0).map_or("", |p| p.text.as_str()))?;
        self.put("</pre>\n")?;
        if let Some(output) =
            model::nth(parts, "callResult", 0).filter(|p| !p.text.trim().is_empty())
        {
            self.put("<details class=\"output\"><summary>")?;
            self.text(self.words.command_output())?;
            self.put("<i class=\"i i-chevron s12\"></i></summary><pre class=\"out\">")?;
            self.text(&output.text)?;
            self.put("</pre></details>\n")?;
        }
        self.put("</div>\n")
    }

    fn thinking(&mut self, row: &Row, parts: &[Part]) -> Result<()> {
        self.fold("fold", Some("brain"), &self.words.thought(row.thinking_ms()))?;
        self.put("<p class=\"thought\">")?;
        self.text(&model::joined(parts, "thinking"))?;
        self.put("</p></details>\n")
    }

    /// The spec's three looks: an interruption is plain, a retry a warning,
    /// an API error an error; anything else as the backend rates it.
    fn notices(&mut self, row: &Row) -> Result<()> {
        for notice in &row.notices {
            let tone = match (notice.code.as_str(), notice.tone.as_str()) {
                ("interrupted", _) => "info",
                ("retry", _) => "warning",
                ("apiError", _) | (_, "error") => "error",
                (_, "warning") => "warning",
                _ => "info",
            };
            let icon = if notice.code == "interrupted" { "stop" } else { tone };
            self.put(&format!("<p class=\"notice {tone}\"><i class=\"i i-{icon}\"></i>"))?;
            self.text(&self.words.notice(&notice.code))?;
            self.put("</p>\n")?;
        }
        Ok(())
    }

    /// "This turn 2 min · 12.3K tokens · model", the four kinds on hover.
    fn footer(&mut self, row: &Row) -> Result<()> {
        let Some(footer) = &row.footer else { return Ok(()) };
        let w = self.words;
        let ms = footer.facts.agent_ms.or_else(|| Some(footer.ended_at? - footer.started_at?));
        let duration = ms.map_or("–".into(), |ms| w.duration(ms));
        let tokens = footer.facts.tokens.as_ref();
        let usage = tokens.map(|t| w.tokens(t.input + t.cache_write + t.cache_read + t.output));
        let interrupted = footer.end_reason.as_deref() == Some("interrupted");
        let text = w.footer(&duration, usage.as_deref(), footer.model.as_deref(), interrupted);
        self.put("<p class=\"foot\"><span tabindex=\"0\"")?;
        if let Some(t) = tokens {
            self.put(" title=\"")?;
            self.text(&w.token_kinds(t.output, t.input, t.cache_write, t.cache_read))?;
            self.put("\"")?;
        }
        self.put(">")?;
        self.text(&text)?;
        self.put("</span></p>\n")
    }

    /// The row's attachments in a strip of `class`: `chips` on the sender's
    /// side, `chips start` on the left.
    pub(super) fn attachments(&mut self, row: &Row, class: &str) -> Result<()> {
        let mut chips =
            row.attachments.iter().filter(|chip| chip.tool_call_id.is_none()).peekable();
        if chips.peek().is_none() {
            return Ok(());
        }
        self.put(&format!("<div class=\"{class}\">\n"))?;
        for chip in chips {
            self.attachment(row, chip)?;
        }
        self.put("</div>\n")
    }

    /// An image as a thumbnail, another file as a chip that saves it, and
    /// one PathKeep doesn't have as a dashed chip that says why. What PathKeep
    /// has is embedded, so the file stays whole on its own.
    pub(super) fn attachment(&mut self, row: &Row, chip: &Attachment) -> Result<()> {
        let w = self.words;
        let declared = chip.mime_type.as_deref().or(chip.kind.as_deref()).unwrap_or("");
        let image = declared.starts_with("image");
        let name = chip.name.as_deref().unwrap_or(if image { w.image() } else { w.file() });
        if chip.availability == "missing" {
            self.put("<span class=\"chip missing\"><i class=\"i i-image-off\"></i><span>")?;
            self.text(name)?;
            self.put("<span class=\"why\"> · ")?;
            self.text(&w.missing(chip.reason.as_deref().unwrap_or("")))?;
            return self.put("</span></span></span>\n");
        }
        let mut q = AttachmentQuery {
            request_id: None,
            id: self.h.conversation_id.clone(),
            publication: self.h.publication.0.clone(),
            source_id: chip.source_id.clone().unwrap_or_else(|| row.source_id.clone()),
            ordinal: chip.ordinal.unwrap_or(row.ordinal),
            key: chip.key.clone(),
            offset: 0,
            limit: ATTACHMENT_PIECE,
        };
        let mut piece = self.archive.chat_attachment(&q, self.job)?;
        let mut bytes: Vec<u8> = serde_json::from_value(piece["bytes"].take())?;
        let total = piece["totalBytes"].as_u64().unwrap_or(bytes.len() as u64);
        let shown = if image && total <= THUMBNAIL_LIMIT {
            image_type(chip.mime_type.as_deref(), &bytes)
        } else {
            None
        };
        match shown {
            Some(mime) => {
                self.put("<span class=\"thumb\"><img alt=\"")?;
                self.text(name)?;
                self.put(&format!("\" src=\"data:{mime};base64,"))?;
            }
            None => {
                self.put("<a class=\"chip\" download=\"")?;
                self.text(name)?;
                self.put("\" href=\"data:application/octet-stream;base64,")?;
            }
        }
        loop {
            self.put(&STANDARD.encode(&bytes))?;
            let Some(next) = piece["next"].as_u64() else { break };
            q.offset = next;
            piece = self.archive.chat_attachment(&q, self.job)?;
            bytes = serde_json::from_value(piece["bytes"].take())?;
        }
        if shown.is_some() {
            return self.put("\"></span>\n");
        }
        self.put("\"><i class=\"i i-file\"></i>")?;
        self.text(name)?;
        self.put(" <span class=\"size\">")?;
        self.text(&w.bytes(total))?;
        self.put("</span></a>\n")
    }
}

/// A type a data URL may show as an image: the one recorded when it is one of
/// these, else what the bytes start with. Nothing else becomes an image.
fn image_type(recorded: Option<&str>, head: &[u8]) -> Option<&'static str> {
    const SHOWN: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
    if let Some(known) = SHOWN.iter().find(|t| Some(**t) == recorded) {
        return Some(known);
    }
    match head {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}
