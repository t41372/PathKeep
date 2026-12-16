//! Read-only, opt-in format census. The reporting vocabulary comes exclusively
//! from reviewed code and synthetic fixtures. Never reflect a transcript string
//! (even an unexpected type name), diagnostic, filesystem error or file path.
use agent_history::{
    Harness, ParseContext,
    adapters::{adapter, common, interpretation::Outcome},
    read_model::RecordCoverage,
};
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    fs::File,
    path::Path,
};
use walkdir::WalkDir;

const CLAUDE: &str = include_str!("fixtures/format-catalogue/claude-code/catalogue.jsonl");
const CODEX: &str = include_str!("fixtures/format-catalogue/codex/rollout-catalogue.jsonl");

type Counts<'a> = BTreeMap<(&'static str, &'a str, &'static str), u64>;

// Only discriminators are inspected. Free-form subtypes never reach stdout.
fn kind(tool: Harness, record: &Value) -> [&str; 3] {
    let outer = record["type"].as_str().unwrap_or("");
    let (inner, item) = match (tool, outer) {
        (Harness::ClaudeCode, "system") => (record["subtype"].as_str(), None),
        (Harness::ClaudeCode, "attachment") => (record["attachment"]["type"].as_str(), None),
        (Harness::ClaudeCode, "assistant") => {
            let block = match record["message"]["content"].as_array().map(Vec::as_slice) {
                Some([one]) => one["type"].as_str(),
                Some([_, _, ..]) => Some("mixed"),
                _ => None,
            };
            (block, None)
        }
        (Harness::Codex, "event_msg" | "response_item") => {
            let p = &record["payload"];
            (
                p["type"].as_str(),
                if outer == "event_msg" && p["type"] == "item_completed" {
                    p["item"]["type"].as_str()
                } else {
                    None
                },
            )
        }
        _ => (None, None),
    };
    [outer, inner.unwrap_or(""), item.unwrap_or("")]
}

struct Labels<'a> {
    indices: HashMap<(Harness, [&'a str; 3]), usize>,
    names: Vec<String>,
}
impl<'a> Labels<'a> {
    fn from_fixtures(records: &'a [(Harness, Value)]) -> Self {
        let mut labels = HashMap::new();
        for (tool, v) in records {
            let key = kind(*tool, v);
            labels.insert(
                (*tool, key),
                key.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("."),
            );
        }
        for (tool, known) in [
            (
                Harness::ClaudeCode,
                "assistant.text assistant.thinking assistant.tool_use assistant.mixed attachment.file attachment.selected_lines_in_ide system.compact_boundary system.turn_duration progress file-history-snapshot custom-title ai-title api-request api-request-shape api-request-blob",
            ),
            (
                Harness::Codex,
                "turn_context compacted response_item.function_call response_item.function_call_output response_item.custom_tool_call response_item.custom_tool_call_output response_item.reasoning event_msg.token_count event_msg.user_message event_msg.agent_message event_msg.task_started event_msg.task_complete event_msg.agent_reasoning",
            ),
        ] {
            for label in known.split_ascii_whitespace() {
                let mut fields = label.split('.');
                let key = std::array::from_fn(|_| fields.next().unwrap_or(""));
                labels.insert((tool, key), label.to_owned());
            }
        }
        let mut names = Vec::new();
        let indices = labels
            .into_iter()
            .map(|(key, label)| {
                let index = names.len();
                names.push(label);
                (key, index)
            })
            .collect();
        Self { indices, names }
    }

    fn lookup(&self, tool: Harness, v: &Value) -> &str {
        let shape = kind(tool, v);
        if let Some(&i) = self.indices.get(&(tool, shape)) {
            return &self.names[i];
        }
        match (tool, shape) {
            (Harness::ClaudeCode, ["attachment", ..]) => "attachment.unlisted",
            (Harness::ClaudeCode, ["system", ..]) => "system.unlisted",
            (Harness::ClaudeCode, ["assistant", ..]) => "assistant.unlisted",
            (Harness::Codex, ["response_item", ..]) => "response_item.unlisted",
            (Harness::Codex, ["event_msg", "item_completed", _]) => {
                "event_msg.item_completed.unlisted"
            }
            (Harness::Codex, ["event_msg", ..]) => "event_msg.unlisted",
            _ => "unlisted",
        }
    }
}

fn outcome(value: Outcome) -> &'static str {
    match value {
        Outcome::Understood => "understood",
        Outcome::KnownIgnorable => "known-ignorable",
        Outcome::Opaque => "opaque",
        Outcome::Malformed => "malformed",
        Outcome::ResourceLimited => "resource-limited",
    }
}

enum Half<'a> {
    Kind(&'a str),
    Outcome(Outcome),
}

/// Classification can precede or follow the legacy native event. Join by
/// physical ordinal, retaining only a safe label or an enum until its peer arrives.
struct FileCounts<'a, 'b> {
    tool: Harness,
    pending: HashMap<u64, Half<'a>>,
    counts: &'b mut Counts<'a>,
}
impl<'a> FileCounts<'a, '_> {
    fn record(&mut self, kind: &'a str, value: Outcome) {
        *self.counts.entry((self.tool.as_str(), kind, outcome(value))).or_default() += 1;
    }
    fn join(&mut self, n: u64, half: Half<'a>) -> agent_history::Result<()> {
        if let Some(first) = self.pending.remove(&n) {
            let (label, value) = match (first, half) {
                (Half::Kind(k), Half::Outcome(o)) | (Half::Outcome(o), Half::Kind(k)) => (k, o),
                _ => {
                    return Err(agent_history::Error::Integrity("census callback mismatch".into()));
                }
            };
            self.record(label, value);
        } else {
            self.pending.insert(n, half);
        }
        Ok(())
    }
}

fn scan_file<'a>(
    tool: Harness,
    file: &Path,
    relative: &Path,
    labels: &'a Labels<'_>,
    counts: &mut Counts<'a>,
) -> Result<u64, &'static str> {
    let context = ParseContext {
        relative_path: relative.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"),
        ..Default::default()
    };
    let open = || common::decoded_reader(Box::new(File::open(file)?), &context.relative_path);
    let tally = RefCell::new(FileCounts { tool, pending: HashMap::new(), counts });
    let mut event = |e: agent_history::NativeEvent| {
        tally.borrow_mut().join(e.ordinal, Half::Kind(labels.lookup(tool, &e.payload)))
    };
    let mut record = |row: agent_history::adapters::interpretation::RecordInterpretation| {
        let mut tally = tally.borrow_mut();
        if row.locator.coverage == RecordCoverage::Object {
            tally.join(row.locator.ordinal.0, Half::Outcome(row.outcome))?;
        } else {
            tally.record("framing", row.outcome);
        }
        Ok(())
    };
    let report = if tool == Harness::Codex {
        let stamp = || {
            std::fs::metadata(file)
                .and_then(|m| Ok((m.len(), m.modified()?)))
                .map_err(|_| "census input unavailable")
        };
        let before = stamp()?;
        let result = agent_history::adapters::CodexAdapter.parse_replayable(
            open,
            &context,
            &mut event,
            &mut record,
        );
        if stamp()? != before {
            return Err("census input changed");
        }
        result
    } else {
        adapter(tool).parse_with_records(
            &mut open().map_err(|_| "census decoder unavailable")?,
            &context,
            &mut event,
            &mut record,
        )
    }
    .map_err(|_| "census scan incomplete")?;
    if !tally.into_inner().pending.is_empty() || report.unknown_suffix.is_some() {
        return Err("census scan incomplete");
    }
    Ok(report.unread_records)
}

#[test]
#[ignore = "read only the explicitly selected Claude/Codex transcript tree"]
fn census_of_a_real_folder() -> Result<(), &'static str> {
    let root = std::env::var_os("PATHKEEP_FORMAT_CENSUS_ROOT")
        .filter(|s| !s.is_empty())
        .ok_or("census root required")?;
    print!("{}", census(Path::new(&root))?);
    Ok(())
}

fn census(root: &Path) -> Result<String, &'static str> {
    use std::fmt::Write;
    if !std::fs::symlink_metadata(root).is_ok_and(|m| m.is_dir()) {
        return Err("census requires a directory");
    }
    let fixture_records: Vec<_> = [(Harness::ClaudeCode, CLAUDE), (Harness::Codex, CODEX)]
        .into_iter()
        .flat_map(|(h, s)| {
            s.lines()
                .map(move |line| (h, serde_json::from_str(line).expect("committed catalogue JSON")))
        })
        .collect();
    let labels = Labels::from_fixtures(&fixture_records);
    let mut counts = Counts::new();
    let mut totals = BTreeMap::<&str, (u64, u64, u64)>::new();
    for entry in WalkDir::new(root).follow_root_links(false).follow_links(false) {
        let entry = entry.map_err(|_| "census directory unavailable")?;
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        let tool = if name.starts_with("rollout-")
            && (name.ends_with(".jsonl") || name.ends_with(".jsonl.zst"))
        {
            Harness::Codex
        } else if name.ends_with(".jsonl") {
            Harness::ClaudeCode
        } else {
            continue;
        };
        let relative = entry.path().strip_prefix(root).map_err(|_| "census root mismatch")?;
        let unread = scan_file(tool, entry.path(), relative, &labels, &mut counts)?;
        let total = totals.entry(tool.as_str()).or_default();
        total.0 += 1;
        total.1 += unread;
        total.2 += u64::from(unread > 0);
    }
    if totals.is_empty() {
        return Err("no census inputs");
    }
    let mut table = String::from("harness\tkind\toutcome\tcount\n");
    for ((tool, kind, state), count) in counts {
        writeln!(table, "{tool}\t{kind}\t{state}\t{count}").unwrap();
    }
    let mut all = (0, 0, 0);
    for &(files, unread, affected) in totals.values() {
        all.0 += files;
        all.1 += unread;
        all.2 += affected;
    }
    for (tool, (files, unread, affected)) in totals.into_iter().chain([("all", all)]) {
        writeln!(table, "{tool}\ttotal\tfiles\t{files}").unwrap();
        writeln!(table, "{tool}\ttotal\tunread-records\t{unread}").unwrap();
        writeln!(table, "{tool}\ttotal\tfiles-with-unread-records\t{affected}").unwrap();
    }
    Ok(table)
}

#[test]
fn compressed_rollouts_and_free_form_discriminators_yield_only_catalogued_labels() {
    let tmp = tempfile::tempdir().unwrap();
    let claude = br#"{"type":"private-text-in-kind","sessionId":"private-session-id"}
{"type":"attachment","attachment":{"type":"private-attachment","path":"/private/path"}}
{"type":"user","message":{"content":"private-prompt"}}
"#;
    std::fs::write(tmp.path().join("private-filename.jsonl"), claude).unwrap();
    let codex = zstd::stream::encode_all(CODEX.as_bytes(), 1).unwrap();
    std::fs::write(tmp.path().join("rollout-private-id.jsonl.zst"), codex).unwrap();
    let table = census(tmp.path()).unwrap();
    assert!(!table.contains("private"));
    assert!(table.contains("claude-code\tattachment.unlisted\topaque\t1\n"));
    assert!(table.contains("claude-code\tunlisted\topaque\t1\n"));
    assert!(table.contains("codex\ttoken_usage_record\tunderstood\t1\n"));
    assert!(table.contains("all\ttotal\tfiles\t2\n"));
    assert!(table.contains("all\ttotal\tunread-records\t2\n"));
    assert!(table.contains("all\ttotal\tfiles-with-unread-records\t1\n"));
}
