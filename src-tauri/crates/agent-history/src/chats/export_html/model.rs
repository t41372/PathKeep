//! What a reader row is, for the export: the wire row the reader gets
//! (`ChatRow` in `src/lib/backend-client/agent-chats.ts`), read into types,
//! and the reader's own decisions about it, ported from
//! `src/features/agent-reader/row-model.ts`: whether it is a prompt, text the
//! tool added, a command the person ran or only tool calls, which turn it
//! belongs to, and which call each result answers. The export makes the same
//! decisions so that it groups and labels the rows as the reader does.
//!
//! Structs, not tagged enums: rows are read with `arbitrary_precision`
//! numbers, which serde cannot pass through an internally tagged enum.
//!
//! Responsibilities: those types and decisions. Not responsible for: drawing
//! (`rows.rs`, `tools.rs`).
use serde::Deserialize;
use serde_json::Value;

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Row {
    pub source_id: String,
    pub ordinal: u64,
    pub kind: String,
    pub role: Option<String>,
    /// Who wrote a `user` row that isn't a tool's result: `person`, `program` or `tool`.
    pub sender: Option<String>,
    pub at: Option<i64>,
    pub parts: Vec<Part>,
    pub notices: Vec<Notice>,
    /// The window cut a part short; the whole record is read when it is written.
    pub truncated: bool,
    pub boundary: Option<Boundary>,
    pub turn_ordinal: Option<u64>,
    pub version_count: Option<u64>,
    pub footer: Option<Footer>,
    pub operations: Vec<Operation>,
    pub attachments: Vec<Attachment>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Part {
    pub kind: String,
    pub text: String,
    /// Left to the backed-up records by a very large conversation's pages.
    pub omitted: Option<Omitted>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct Omitted {
    pub label: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Notice {
    pub code: String,
    pub tone: String,
}

/// Snake case on the wire, as the archive writes it.
#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Boundary {
    pub kind: String,
    pub tokens_before: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Footer {
    pub started_at: Option<f64>,
    pub ended_at: Option<f64>,
    pub end_reason: Option<String>,
    pub model: Option<String>,
    pub facts: Facts,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Facts {
    pub agent_ms: Option<f64>,
    pub tokens: Option<Tokens>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Tokens {
    pub input: u64,
    pub cache_write: u64,
    pub cache_read: u64,
    pub output: u64,
}

/// A call, a result or a thought (`kind`), with the fields each one has.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Operation {
    pub kind: String,
    pub name: Option<String>,
    pub call_id: Option<String>,
    pub status: Option<String>,
    pub duration_ms: Option<f64>,
    pub edit: Option<Edit>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Edit {
    pub added_lines: Option<u64>,
    pub removed_lines: Option<u64>,
    pub diff: Option<String>,
    pub truncated: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Attachment {
    pub tool_call_id: Option<String>,
    pub source_id: Option<String>,
    pub ordinal: Option<u64>,
    pub key: String,
    pub availability: String,
    pub name: Option<String>,
    pub kind: Option<String>,
    pub mime_type: Option<String>,
    pub reason: Option<String>,
}

/// A subagent's card, as `chat_branches` lists it.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Card {
    pub title: Option<String>,
    pub agent_ms: Option<f64>,
    pub agent_type: Option<String>,
    pub launch: Option<Launch>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Launch {
    pub source_id: String,
    pub ordinal: u64,
}

impl Row {
    pub fn key(&self) -> String {
        format!("{}:{}", self.source_id, self.ordinal)
    }
    /// The turn it belongs to; `None` before the first prompt.
    pub fn turn(&self) -> Option<(&str, u64)> {
        self.turn_ordinal.map(|n| (self.source_id.as_str(), n))
    }
    pub fn has_text(&self) -> bool {
        self.parts.iter().any(|p| p.kind == "text" && !p.text.trim().is_empty())
    }
    fn has(&self, kind: &str) -> bool {
        self.parts.iter().any(|p| p.kind == kind)
    }
    fn has_calls(&self) -> bool {
        self.attachments.iter().any(|chip| chip.tool_call_id.is_some())
            || self.has("callInput")
            || self.has("callResult")
            || self.operations.iter().any(|op| op.kind == "call" || op.kind == "result")
    }
    fn omitted_text(&self) -> bool {
        self.parts.iter().any(|p| p.kind == "text" && p.omitted.is_some())
    }
    /// Only tool calls and results: it joins its neighbours in the same turn.
    /// Thinking keeps a row on its own only while thinking is shown.
    pub fn tool_only(&self, show_thinking: bool) -> bool {
        if self.person_command() || !self.has_calls() || self.has_text() || self.omitted_text() {
            return false;
        }
        !show_thinking || !self.has("thinking")
    }
    /// pi's `!command`: the person's, not a step of the agent's work.
    pub fn person_command(&self) -> bool {
        self.role.as_deref() == Some("bashExecution")
    }
    /// The person's words, or a program's, drawn as a bubble.
    pub fn prompt(&self) -> bool {
        matches!(self.sender.as_deref(), Some("person" | "program"))
            && self.has_text()
            && !self.has("callResult")
    }
    /// Text the tool put in as a user message: folded to one line.
    pub fn tool_text(&self) -> bool {
        self.sender.as_deref() == Some("tool") && self.has_text() && !self.has("callResult")
    }
    pub fn thinking_ms(&self) -> Option<f64> {
        self.operations
            .iter()
            .filter(|op| op.kind == "thinking")
            .map(|op| op.duration_ms.unwrap_or(0.0))
            .reduce(|a, b| a + b)
    }
    /// A rough size of what the row holds, to bound how many rows wait in memory.
    pub fn held_bytes(&self) -> usize {
        let parts: usize = self.parts.iter().map(|p| p.text.len()).sum();
        let diffs: usize = self
            .operations
            .iter()
            .filter_map(|op| op.edit.as_ref()?.diff.as_ref().map(String::len))
            .sum();
        parts + diffs + 512
    }
}

/// The text parts of `kind`, joined as the reader joins them.
pub(super) fn joined(parts: &[Part], kind: &str) -> String {
    let mut text = String::new();
    for part in parts.iter().filter(|p| p.kind == kind && p.omitted.is_none()) {
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&part.text);
    }
    text
}

/// The `n`th part of `kind` in `parts`.
pub(super) fn nth<'p>(parts: &'p [Part], kind: &str, n: usize) -> Option<&'p Part> {
    parts.iter().filter(|p| p.kind == kind).nth(n)
}

/// One call of a group, with its result joined to it.
pub(super) struct Call<'r> {
    pub name: Option<&'r str>,
    /// The one line the reader shows: the path, command or pattern.
    pub label: String,
    pub status: Option<&'r str>,
    pub duration_ms: Option<f64>,
    pub edit: Option<&'r Edit>,
    /// Which row of the group holds the output, and which of its results it is.
    pub output: Option<(usize, usize)>,
    pub images: Vec<(usize, &'r Attachment)>,
}

/// The calls of `rows` in order, each result joined to its call by its ID;
/// a result whose call is not among them stands on its own (`toolCalls`).
pub(super) fn calls(rows: &[Row]) -> Vec<Call<'_>> {
    let mut calls: Vec<Call<'_>> = Vec::new();
    let mut by_id = std::collections::HashMap::new();
    for (at, row) in rows.iter().enumerate() {
        let (mut input, mut output) = (0, 0);
        let results = row.parts.iter().filter(|p| p.kind == "callResult").count();
        for op in &row.operations {
            match op.kind.as_str() {
                "call" => {
                    let part = nth(&row.parts, "callInput", input);
                    input += 1;
                    let label = match part {
                        Some(Part { omitted: Some(Omitted { label: Some(label) }), .. }) => {
                            label.clone()
                        }
                        Some(part) => argument(&part.text, op.name.as_deref()),
                        None => String::new(),
                    };
                    if let Some(id) = op.call_id.as_deref() {
                        by_id.insert(id, calls.len());
                    }
                    calls.push(Call {
                        name: op.name.as_deref(),
                        label,
                        status: op.status.as_deref(),
                        duration_ms: op.duration_ms,
                        edit: op.edit.as_ref(),
                        images: Vec::new(),
                        output: None,
                    });
                }
                "result" => {
                    let here = (output < results).then_some((at, output));
                    output += 1;
                    match op.call_id.as_deref().and_then(|id| by_id.get(id)) {
                        Some(&index) => {
                            let call = &mut calls[index];
                            call.output = here;
                            call.status = call.status.or(op.status.as_deref());
                            call.duration_ms = call.duration_ms.or(op.duration_ms);
                        }
                        None => {
                            if let Some(id) = op.call_id.as_deref() {
                                by_id.insert(id, calls.len());
                            }
                            calls.push(Call {
                                name: None,
                                label: String::new(),
                                status: op.status.as_deref(),
                                duration_ms: op.duration_ms,
                                edit: None,
                                images: Vec::new(),
                                output: here,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        for image in &row.attachments {
            if let Some(id) = image.tool_call_id.as_deref() {
                let at_call = *by_id.entry(id).or_insert_with(|| {
                    let index = calls.len();
                    calls.push(Call {
                        name: None,
                        label: String::new(),
                        status: None,
                        duration_ms: None,
                        edit: None,
                        output: None,
                        images: Vec::new(),
                    });
                    index
                });
                calls[at_call].images.push((at, image));
            }
        }
    }
    calls
}

/// One line out of a call's input: the path, command or pattern it names
/// (`callArgument`). A call's text is its tool's name, a line break, then its
/// arguments, so the name is set aside first, as the archive's own label for
/// a left-out call does (`call_label`); the name is drawn beside it anyway.
fn argument(input: &str, name: Option<&str>) -> String {
    let input = name.and_then(|name| input.strip_prefix(name)?.strip_prefix('\n')).unwrap_or(input);
    if let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(input) {
        for key in [
            "file_path",
            "path",
            "command",
            "cmd",
            "pattern",
            "query",
            "url",
            "description",
            "prompt",
        ] {
            match fields.get(key) {
                Some(Value::String(text)) if !text.trim().is_empty() => return one_line(text),
                Some(Value::Array(items)) if items.iter().all(Value::is_string) => {
                    let words: Vec<&str> = items.iter().filter_map(Value::as_str).collect();
                    return one_line(&words.join(" "));
                }
                _ => {}
            }
        }
    }
    one_line(input)
}

/// Runs of white space as one space, trimmed, at most 200 characters.
fn one_line(text: &str) -> String {
    let mut line = String::new();
    let mut count = 0;
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = !line.is_empty();
            continue;
        }
        if space {
            if count == 200 {
                break;
            }
            line.push(' ');
            count += 1;
            space = false;
        }
        if count == 200 {
            break;
        }
        line.push(c);
        count += 1;
    }
    line
}
