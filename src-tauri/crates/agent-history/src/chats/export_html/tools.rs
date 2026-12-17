//! Tool calls and subagents as the reader draws them (`tool-group.tsx`). A
//! step's calls fold into one line, "Used 3 tools · changed +12 −3 lines",
//! with a dot when some did not succeed; open, it names the tools and lists
//! each call, and a call opens to its diff or its output (a failed or denied
//! edit counts no lines and opens to why, then its diff). A command Codex
//! ran is a step of its own, counted apart ("ran 2 commands"). A subagent is a
//! card; several sent off together fold into "Sent 3 subagents".
//!
//! The reader opens a subagent's own conversation from its card. An exported
//! file has only this conversation, so its cards say which subagent it was
//! and how long it worked, and open nothing.
//!
//! Responsibilities: drawing a group and the cards. Not responsible for:
//! which calls a group holds (`model::calls`) or where it goes (`rows.rs`).
use super::{
    ExportLocale, Page,
    model::{self, Call, Card, Part, Row},
};
use crate::Result;

impl Page<'_> {
    /// The group of `calls`, which belong to `rows`. Open or folded as
    /// Settings › Agent conversations says; each call starts folded. With
    /// `attachments`, what the rows carried (an image a tool read, say) is
    /// kept at the end of the group, folded with it.
    pub(super) fn group(
        &mut self,
        rows: &[Row],
        calls: &[Call<'_>],
        attachments: bool,
    ) -> Result<()> {
        if calls.is_empty() {
            return Ok(());
        }
        let w = self.words;
        let mut names: Vec<(&str, u64)> = Vec::new();
        for name in calls.iter().map(|call| shown_name(w, call)) {
            match names.iter_mut().find(|(seen, _)| *seen == name) {
                Some((_, count)) => *count += 1,
                None => names.push((name, 1)),
            }
        }
        let summary = names
            .iter()
            .map(|(name, n)| if *n > 1 { format!("{name} ×{n}") } else { (*name).to_owned() })
            .collect::<Vec<_>>()
            .join(" · ");
        // A failed or denied edit changed nothing.
        let edits = calls.iter().filter(|call| !failed(call)).filter_map(|call| call.edit);
        let added: u64 = edits.clone().filter_map(|edit| edit.added_lines).sum();
        let removed: u64 = edits.filter_map(|edit| edit.removed_lines).sum();
        let not_ok = calls.iter().filter(|call| failed(call)).count() as u64;

        self.put(if self.collapse_tools {
            "<details class=\"tools\"><summary>"
        } else {
            "<details class=\"tools\" open><summary>"
        })?;
        self.put("<i class=\"i i-wrench\"></i><span class=\"what\">")?;
        let commands = calls.iter().filter(|call| call.command).count() as u64;
        self.text(&w.tools(calls.len() as u64 - commands, commands))?;
        if added + removed > 0 {
            self.text(&format!(" · {}", w.changed(added, removed)))?;
        }
        self.put("</span><span class=\"end\">")?;
        if not_ok > 0 {
            let note = w.not_succeeded(not_ok);
            self.put("<span class=\"dot\" role=\"img\" aria-label=\"")?;
            self.text(&note)?;
            self.put("\" title=\"")?;
            self.text(&note)?;
            self.put("\"></span>")?;
        }
        self.put("<i class=\"i i-chevron\"></i></span></summary>\n<p class=\"names\">")?;
        self.text(&summary)?;
        if not_ok > 0 {
            self.put("<span class=\"bad\">")?;
            self.text(&w.not_succeeded(not_ok))?;
            self.put("</span>")?;
        }
        self.put("</p>\n<ul class=\"calls\">\n")?;
        // A row the window cut short is read whole once, for all its outputs.
        let mut whole: Option<(&Row, Vec<Part>)> = None;
        for call in calls {
            self.call(call, &mut whole)?;
        }
        self.put("</ul>\n")?;
        if attachments {
            for row in rows {
                self.attachments(row, "chips start inside")?;
            }
        }
        self.put("</details>\n")
    }

    /// One call: its icon, tool, argument, lines changed, how it went and how
    /// long it took; open, its diff, else its output. A failed or denied edit
    /// changed no lines: open, it shows why, then the change it asked for.
    fn call<'r>(
        &mut self,
        call: &Call<'r>,
        whole: &mut Option<(&'r Row, Vec<Part>)>,
    ) -> Result<()> {
        let w = self.words;
        self.put(&format!(
            "<li><details class=\"call\"><summary><i class=\"i i-{}\"></i>",
            icon(call)
        ))?;
        self.put("<span class=\"name\">")?;
        self.text(shown_name(w, call))?;
        self.put("</span><span class=\"arg\">")?;
        self.text(&call.label)?;
        self.put("</span><span class=\"end num\">")?;
        if let Some(edit) = call.edit
            && !failed(call)
            && let (Some(added), Some(removed)) = (edit.added_lines, edit.removed_lines)
        {
            self.put(&format!(
                "<span><span class=\"add\">+{added}</span> <span class=\"del\">−{removed}</span></span>"
            ))?;
        }
        match call.status {
            Some("error") => {
                self.put("<span class=\"bad\">")?;
                self.text(w.failed())?;
                self.put("</span>")?;
            }
            Some("denied") => {
                self.put("<span>")?;
                self.text(w.denied())?;
                self.put("</span>")?;
            }
            _ => {}
        }
        if let Some(ms) = call.duration_ms {
            self.put("<span>")?;
            self.text(&w.duration(ms))?;
            self.put("</span>")?;
        }
        self.put("</span></summary><div class=\"detail\">")?;
        match call
            .edit
            .and_then(|edit| Some((edit.diff.as_deref().filter(|d| !d.is_empty())?, edit)))
        {
            Some((diff, edit)) => {
                // Why it failed comes before what it asked for.
                if failed(call) {
                    self.output(call, whole)?;
                    self.put("<p class=\"note\">")?;
                    self.text(w.not_made())?;
                    self.put("</p>")?;
                }
                self.put("<pre class=\"out diff\">")?;
                for line in diff.split('\n') {
                    self.put(if line.starts_with('+') {
                        "<span class=\"plus\">"
                    } else if line.starts_with('-') {
                        "<span class=\"minus\">"
                    } else {
                        "<span>"
                    })?;
                    self.text(if line.is_empty() { " " } else { line })?;
                    self.put("</span>")?;
                }
                self.put("</pre>")?;
                if edit.truncated {
                    self.put("<p class=\"note\">")?;
                    self.text(w.shortened())?;
                    self.put("</p>")?;
                }
            }
            None => self.output(call, whole)?,
        }
        for &(row, image) in &call.images {
            self.attachment(row, image)?;
        }
        self.put("</div></details></li>\n")
    }

    fn output<'r>(
        &mut self,
        call: &Call<'r>,
        whole: &mut Option<(&'r Row, Vec<Part>)>,
    ) -> Result<()> {
        let text = match call.output {
            Some((row, n)) if row.truncated => {
                if whole.as_ref().is_none_or(|(read, _)| !std::ptr::eq(*read, row)) {
                    *whole = Some((row, self.parts(row)?.into_owned()));
                }
                whole.as_ref().and_then(|(_, parts)| model::nth(parts, "callResult", n))
            }
            Some((row, n)) => model::nth(&row.parts, "callResult", n),
            None => None,
        };
        match text.map(|part| part.text.as_str()).filter(|t| !t.trim().is_empty()) {
            Some(text) => {
                self.put("<pre class=\"out\">")?;
                self.text(text)?;
                self.put("</pre>")
            }
            None => {
                self.put("<p class=\"note\">")?;
                self.text(self.words.no_output())?;
                self.put("</p>")
            }
        }
    }

    /// One card, or several sent off together folded into one line.
    pub(super) fn cards(&mut self, cards: &[Card]) -> Result<()> {
        let w = self.words;
        match cards {
            [] => return Ok(()),
            [card] => return self.card(card),
            _ => {}
        }
        let mut types: Vec<&str> = Vec::new();
        for kind in cards.iter().filter_map(|card| card.agent_type.as_deref()) {
            if !kind.is_empty() && !types.contains(&kind) {
                types.push(kind);
            }
        }
        let total: f64 = cards.iter().map(|card| card.agent_ms.unwrap_or(0.0)).sum();
        self.put("<details class=\"agents\"><summary><i class=\"i i-bot s16\"></i><span class=\"count\">")?;
        self.text(&w.subagents(cards.len() as u64))?;
        self.put("</span>")?;
        if !types.is_empty() {
            self.put("<span class=\"types\">· ")?;
            self.text(&types.join(w.list_separator()))?;
            self.put("</span>")?;
        }
        self.put("<span class=\"time\">")?;
        self.text(&w.agent_hours(total))?;
        self.put("</span><i class=\"i i-chevron\"></i></summary>\n<div class=\"cards\">\n")?;
        for card in cards {
            self.card(card)?;
        }
        self.put("</div>\n</details>\n")
    }

    fn card(&mut self, card: &Card) -> Result<()> {
        let title = card.title.as_deref().map(str::trim).filter(|t| !t.is_empty());
        self.put("<div class=\"agent\"><i class=\"i i-bot s16\"></i><span class=\"kind\">")?;
        self.text(self.words.subagent())?;
        self.put("</span><span class=\"name\">")?;
        self.text(title.unwrap_or(self.words.untitled()))?;
        self.put("</span>")?;
        if let Some(ms) = card.agent_ms {
            self.put("<span class=\"time\">")?;
            self.text(&self.words.duration(ms))?;
            self.put("</span>")?;
        }
        self.put("</div>\n")
    }
}

/// The tool's own name, or the word for a command Codex ran. An output kept
/// without its call names no tool, so it is called what it is.
fn shown_name<'a>(w: ExportLocale, call: &'a Call<'_>) -> &'a str {
    if call.command { w.ran_command() } else { call.name.unwrap_or(w.tool_output()) }
}

fn failed(call: &Call<'_>) -> bool {
    matches!(call.status, Some("error" | "denied"))
}

/// The reader's icon for a call: an edit, a shell, a read or search, or a tool.
fn icon(call: &Call<'_>) -> &'static str {
    let name = call.name.unwrap_or("").to_lowercase();
    let any = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if call.edit.is_some() {
        "edit"
    } else if call.command || any(&["bash", "shell", "exec", "command", "terminal"]) {
        "terminal"
    } else if any(&["read", "grep", "glob", "search", "find", "ls", "list"]) {
        "search"
    } else {
        "wrench"
    }
}
