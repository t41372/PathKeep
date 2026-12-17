//! The HTML export: one file that reads like the reader shows the conversation
//! (`agent-history.md` §4.3, §4.5). The person's prompts are bubbles on the
//! right, the Agent's replies are Markdown, a step's tool calls fold into the
//! reader's one line, subagents sent together fold into one group, and the
//! header says what the reader's header says. It opens offline in any browser:
//! the style is written once in the head, images are embedded, nothing loads
//! from elsewhere and nothing runs.
//!
//! The conversation is written as it is read, a window of rows at a time, so a
//! conversation of any length fits in memory. A run of tool-only rows waits
//! until it ends, because its group's line counts the whole run, and a group
//! waits for the answers to its calls that come in later rows
//! (`export_html/held.rs`).
//!
//! Responsibilities: the page around the rows, reading the rows in order.
//! Not responsible for: which rows join a group and when it is drawn
//! (`export_html/held.rs`), how each kind of row looks (`export_html/rows.rs`,
//! `export_html/tools.rs`), the words (`export_html/words.rs`), the
//! destination file, progress or cancellation (the caller's, through
//! `JobControl`).
mod held;
mod markdown;
mod model;
mod rows;
mod tools;
mod words;

pub use words::ExportLocale;

use super::{
    BranchesQuery, WindowQuery,
    export::ConversationExport,
    reader::{Anchor, View},
};
use crate::{
    Archive, Error, Result,
    read_model::{JobControl, ReaderPublication},
};
use markdown::escaped;
use model::{Card, Part, Row};
use serde::Deserialize;
use serde_json::Value;
use std::{borrow::Cow, collections::HashMap, io::Write};
use words::Zone;

const STYLE: &str = include_str!("export_html/style.css");

/// Rows per read: the Markdown export's window.
const WINDOW_ROWS: usize = 32;

/// The header facts the page writes (`ChatHeader`).
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Header {
    summary: Summary,
    unparsed_records: u64,
    coverage: Coverage,
}
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Summary {
    title: Option<String>,
    title_source: String,
    harness: String,
    project: Option<Project>,
    started_at: Option<i64>,
    agent_ms: Option<f64>,
    only_in_path_keep: bool,
    last_saved_at: Option<i64>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Project {
    /// Empty for the loose folders, unless the person named them.
    label: String,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Coverage {
    reason: Option<String>,
}

/// The page being written and what every row needs to draw itself.
struct Page<'a> {
    archive: &'a Archive,
    h: &'a ReaderPublication,
    out: &'a mut dyn Write,
    words: ExportLocale,
    zone: Zone,
    /// Settings › Agent conversations, as the reader follows them.
    collapse_tools: bool,
    show_thinking: bool,
    job: &'a JobControl,
    /// Subagents by the row that sent them (`sourceId:ordinal`), taken as drawn.
    launches: HashMap<String, Vec<Card>>,
    /// The turn whose section is open; `Some(None)` before the first prompt.
    turn: Option<Option<(String, u64)>>,
}

impl Archive {
    pub(super) fn export_html(
        &self,
        q: &ConversationExport,
        h: &ReaderPublication,
        out: &mut dyn Write,
        collapse_tools: bool,
        show_thinking: bool,
        job: &JobControl,
    ) -> Result<()> {
        let header: Header = serde_json::from_value(self.chat_header(&q.id)?)?;
        let (launches, unplaced) = self.export_cards(h, job)?;
        let display = self.insight_preferences()?;
        let mut page = Page {
            archive: self,
            h,
            out,
            words: q.locale.unwrap_or_default(),
            zone: Zone::parse(q.time_zone.as_deref()),
            collapse_tools,
            show_thinking,
            job,
            launches,
            turn: None,
        };
        page.head(&header)?;
        let mut rows = Rows {
            archive: self,
            job,
            query: WindowQuery {
                from_evidence: true,
                id: q.id.clone(),
                publication: Some(h.publication.0.clone()),
                branch: q.branch.clone(),
                leaf: q.leaf,
                view: View::Visible,
                anchor: Anchor::Start,
                before: None,
                limit: Some(WINDOW_ROWS),
                request_id: None,
                show_cost: Some(display.show_cost),
                estimate_cost: Some(display.estimate_cost),
            },
            page: Vec::new().into_iter(),
            rank: 0,
            done: false,
        };
        let mut held = held::Held::default();
        while let Some((row, rank)) = rows.next()? {
            job.cancel.check()?;
            held.push(row, rank, show_thinking);
            page.ready(&mut held, rank + 1)?;
        }
        held.close();
        page.ready(&mut held, u64::MAX)?;
        page.end(&unplaced)
    }

    /// Every subagent card, as the reader lists them (`chat_branches`): by
    /// the row that sent each one, and those the tool didn't place.
    fn export_cards(
        &self,
        h: &ReaderPublication,
        job: &JobControl,
    ) -> Result<(HashMap<String, Vec<Card>>, Vec<Card>)> {
        let mut launches: HashMap<String, Vec<Card>> = HashMap::new();
        let mut unplaced = Vec::new();
        let mut after = None;
        loop {
            job.cancel.check()?;
            let mut page = self.chat_branches(
                &BranchesQuery {
                    request_id: None,
                    id: h.conversation_id.clone(),
                    publication: Some(h.publication.0.clone()),
                    after: None,
                    children_after: after.take(),
                    in_session_subagents_after: None,
                    source_id: None,
                    leaf_start: None,
                    prompt_ordinal: None,
                    version_after: None,
                    limit: Some(200),
                },
                job,
            )?;
            let cards: Vec<Card> = serde_json::from_value(page["children"].take())?;
            for card in cards {
                match &card.launch {
                    Some(at) => launches
                        .entry(format!("{}:{}", at.source_id, at.ordinal))
                        .or_default()
                        .push(card),
                    None => unplaced.push(card),
                }
            }
            match page["childrenAfter"].as_str() {
                Some(next) => after = Some(next.to_owned()),
                None => return Ok((launches, unplaced)),
            }
        }
    }
}

/// The reader's rows in order, read a window at a time.
struct Rows<'a> {
    archive: &'a Archive,
    job: &'a JobControl,
    query: WindowQuery,
    page: std::vec::IntoIter<Value>,
    /// The rank of the next row in `page`.
    rank: u64,
    done: bool,
}
impl Rows<'_> {
    /// The next row and its rank on the line.
    fn next(&mut self) -> Result<Option<(Row, u64)>> {
        loop {
            if let Some(row) = self.page.next() {
                self.rank += 1;
                return Ok(Some((serde_json::from_value(row)?, self.rank - 1)));
            }
            if self.done {
                return Ok(None);
            }
            let mut window = self.archive.chat_window(&self.query, self.job)?;
            let Some(first) = window["first"].as_u64() else {
                return Err(Error::Integrity("reader window without its first rank".into()));
            };
            self.rank = first;
            match window["next"].as_u64() {
                Some(rank) => self.query.anchor = Anchor::Rank { rank },
                None => self.done = true,
            }
            let Value::Array(rows) = window["rows"].take() else {
                return Err(Error::Integrity("reader window without rows".into()));
            };
            self.done |= rows.is_empty();
            self.page = rows.into_iter();
        }
    }
}

impl Page<'_> {
    /// Draws the groups that can be drawn once the rows before `next` are read.
    fn ready(&mut self, held: &mut held::Held, next: u64) -> Result<()> {
        while let Some(group) = held.ready(next) {
            let run = group.run;
            held.draw(
                group,
                |rows, joins| {
                    if run { self.run(rows, joins) } else { self.row(&rows[0], joins) }
                },
            )?;
        }
        Ok(())
    }

    fn put(&mut self, html: &str) -> Result<()> {
        Ok(self.out.write_all(html.as_bytes())?)
    }
    /// Conversation text, escaped.
    fn text(&mut self, text: &str) -> Result<()> {
        Ok(escaped(self.out, text)?)
    }

    /// The whole record of a row the window cut short, else the row's own parts.
    fn parts<'r>(&self, row: &'r Row) -> Result<Cow<'r, [Part]>> {
        if !row.truncated {
            return Ok(Cow::Borrowed(&row.parts));
        }
        let parts = self.archive.full_parts(self.h, &row.source_id, row.ordinal, self.job)?;
        Ok(Cow::Owned(serde_json::from_value(parts)?))
    }

    /// The subagents `row` sent, taken so each card is drawn once.
    fn sent_by(&mut self, row: &Row) -> Vec<Card> {
        if self.launches.is_empty() {
            return Vec::new();
        }
        self.launches.remove(&row.key()).unwrap_or_default()
    }

    /// Rows of one turn share a section, so the turn's line shows while the
    /// pointer is anywhere in it, as the reader shows it.
    fn enter(&mut self, turn: Option<(&str, u64)>) -> Result<()> {
        let open = self.turn.as_ref().map(|t| t.as_ref().map(|(s, n)| (s.as_str(), *n)));
        if open == Some(turn) {
            return Ok(());
        }
        if open.is_some() {
            self.put("</section>\n")?;
        }
        self.put("<section class=\"turn\">\n")?;
        self.turn = Some(turn.map(|(s, n)| (s.to_owned(), n)));
        Ok(())
    }

    fn head(&mut self, header: &Header) -> Result<()> {
        let w = self.words;
        let s = &header.summary;
        let title = s.title.as_deref().map(str::trim).filter(|t| !t.is_empty());
        let title = title.unwrap_or(w.untitled());
        self.put(&format!(
            "<!doctype html>\n<html lang=\"{}\">\n<head>\n<meta charset=\"utf-8\">\n\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
             <meta name=\"color-scheme\" content=\"light dark\">\n\
             <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; img-src data:\">\n\
             <title>",
            w.lang()
        ))?;
        self.text(title)?;
        self.put("</title>\n<style>\n")?;
        self.put(STYLE)?;
        self.put("</style>\n</head>\n<body>\n<header class=\"head\">\n<h1 class=\"title")?;
        // A title taken from the first prompt reads lighter (`agent-history.md` §3.3).
        self.put(if s.title_source == "firstPrompt" { " first\">" } else { "\">" })?;
        self.text(title)?;
        self.put("</h1>\n<p class=\"context\"><span>")?;
        self.text(&w.tool(&s.harness))?;
        self.put("</span><span aria-hidden=\"true\">·</span>")?;
        match &s.project {
            Some(project) => {
                self.put("<span class=\"project\"><i class=\"i i-folder\"></i><span>")?;
                self.text(match project.label.as_str() {
                    "" => w.loose_folders(),
                    name => name,
                })?;
                self.put("</span></span>")?;
            }
            None => {
                self.put("<span>")?;
                self.text(w.no_folder())?;
                self.put("</span>")?;
            }
        }
        if let Some(started) = s.started_at.and_then(|at| w.date_time(&self.zone, at)) {
            self.put("<span aria-hidden=\"true\">·</span><span class=\"num\">")?;
            self.text(&started)?;
            self.put("</span>")?;
        }
        self.put("<span aria-hidden=\"true\">·</span><span class=\"num\">")?;
        self.text(&w.agent_time(s.agent_ms))?;
        self.put("</span></p>\n")?;
        if s.only_in_path_keep {
            let saved = s.last_saved_at.and_then(|at| w.date_time(&self.zone, at));
            self.put("<p class=\"banner\">")?;
            self.text(&w.only_in_pathkeep(&w.tool(&s.harness), saved.as_deref().unwrap_or("–")))?;
            self.put("</p>\n")?;
        }
        if header.unparsed_records > 0 {
            self.put("<p class=\"line\">")?;
            self.text(&w.unparsed(header.unparsed_records))?;
            self.put("</p>\n")?;
        }
        // Bytes after the last record PathKeep could frame: no count exists.
        if header.coverage.reason.as_deref() == Some("unknown_suffix") {
            self.put("<p class=\"line\">")?;
            self.text(w.unread_end())?;
            self.put("</p>\n")?;
        }
        self.put("</header>\n<main>\n")
    }

    fn end(&mut self, unplaced: &[Card]) -> Result<()> {
        if self.turn.take().is_some() {
            self.put("</section>\n")?;
        }
        if !unplaced.is_empty() {
            self.put("<div class=\"row unplaced\">\n<p class=\"note\">")?;
            self.text(self.words.unplaced(unplaced.len() as u64))?;
            self.put("</p>\n")?;
            self.cards(unplaced)?;
            self.put("</div>\n")?;
        }
        self.put("</main>\n</body>\n</html>\n")
    }
}
