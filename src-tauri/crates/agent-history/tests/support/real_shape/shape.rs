//! Responsibilities: the byte classes of a native transcript, the measured shares the
//! corpus is held to, measuring the written files by reading them back, and steering a
//! generator toward the shares as it writes.
//! Not responsible for: writing records (claude.rs, codex.rs, small.rs).

use super::*;

/// What a byte of a native file is, for the shape and for the markers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    /// What the person typed.
    Person,
    /// The assistant's reply text.
    Assistant,
    /// The assistant's thinking text.
    Thinking,
    /// A tool call's input.
    ToolInput,
    /// A tool's output as the model was sent it.
    ToolOutput,
    /// Claude Code's own structured copy of a tool's output (`toolUseResult`).
    StructuredCopy,
    /// A logged API request line.
    Request,
    /// An attachment line (files, memory and reminders Claude Code attached).
    Attachment,
    /// Text a tool, hook or the system put into the conversation.
    Injected,
    /// Base64 image data.
    Image,
    /// A thinking block's signature.
    Signature,
    /// Codex's encrypted reasoning.
    EncryptedReasoning,
    /// Codex's UI copies of items (`event_msg`).
    Mirror,
    /// A Codex compaction checkpoint.
    Compaction,
    /// Record envelopes and metadata: whatever no other class claims.
    Envelope,
    /// The command line of the tool's own shell tool. Only markers use it: in the byte
    /// shape a command is tool input, which is what the measurements counted it as.
    ShellCommand,
}

impl Class {
    /// Whether search should find a word of this class: the person's prompts, the
    /// assistant's replies, its thinking text and the commands it ran in the tool's own
    /// shell (trade-off §3, decision 3).
    pub fn searchable(self) -> bool {
        matches!(self, Class::Person | Class::Assistant | Class::Thinking | Class::ShellCommand)
    }

    /// Whether the read model must not hold a word of this class. Everything search
    /// leaves out is content the read model drops, except metadata: a branch or a preset
    /// name may become a typed fact the read model keeps, as it keeps project paths, tool
    /// and model names, edit paths and attachment names. Search must still not find it.
    pub fn kept_out_of_read_model(self) -> bool {
        !self.searchable() && self != Class::Envelope
    }
}

/// Claude Code decoded bytes by class, as measured on 2.5 GB of real transcripts. The
/// measured classes add up to 98.2 %; the 1.8 points of rounding go to envelopes.
pub const CLAUDE_SHARES: [(Class, f64); 11] = [
    (Class::Person, 0.003),
    (Class::Assistant, 0.008),
    (Class::Thinking, 0.001),
    (Class::ToolOutput, 0.14),
    (Class::StructuredCopy, 0.21),
    (Class::Request, 0.18),
    (Class::Envelope, 0.18 + 0.018),
    (Class::Image, 0.09),
    (Class::Signature, 0.07),
    (Class::Attachment, 0.06),
    (Class::ToolInput, 0.04),
];

/// Decoded byte shares measured with `codex_classes` on 40 real Codex rollouts
/// (311.1 MiB decoded). Percentages retain the rounding of the census.
pub const CODEX_SHARES: [(Class, f64); 10] = [
    (Class::Person, 0.0017),
    (Class::Assistant, 0.0027),
    (Class::Thinking, 0.00002),
    (Class::Injected, 0.008),
    (Class::ToolInput, 0.036),
    (Class::ToolOutput, 0.284),
    (Class::Mirror, 0.307),
    (Class::Compaction, 0.080),
    (Class::EncryptedReasoning, 0.142),
    (Class::Envelope, 0.139),
];

/// Decoded bytes per on-disk byte of the measured Codex rollouts: 311.1 MiB from 150.4.
pub const CODEX_DECODED_PER_DISK: f64 = 311.1 / 150.4;
/// Claude Code subagent files hold about half the bytes.
pub const SUBAGENT_SHARE: f64 = 0.5;

/// A share may be off by a tenth of itself, or by 0.03 percentage points for the small
/// conversation classes, which a single prompt moves. Cap the allowance at half
/// the target so losing a rare class (especially Codex thinking) fails the check.
pub fn close_enough(measured: f64, target: f64) -> bool {
    (measured - target).abs() <= (0.1 * target).max(0.0003).min(0.5 * target)
}

/// A word put in one kind of text of one tool's files, to look for in the archive.
#[derive(Clone, Debug)]
pub struct Marker {
    pub harness: Harness,
    pub class: Class,
    /// Where it was put, for a person reading a failure.
    pub place: &'static str,
    pub text: String,
}

/// The bytes of one tool's files, by class.
#[derive(Default, Debug)]
pub struct Shape {
    pub disk: u64,
    pub decoded: u64,
    pub subagent: u64,
    pub classes: BTreeMap<Class, u64>,
    /// Sorted physical Claude Code and Codex line lengths, including the JSONL terminator.
    line_sizes: Vec<usize>,
    kind_bytes: BTreeMap<String, u64>,
}

impl Shape {
    pub fn share(&self, class: Class) -> f64 {
        *self.classes.get(&class).unwrap_or(&0) as f64 / self.decoded.max(1) as f64
    }

    /// Every way this shape is further from the targets than `close_enough` allows.
    pub fn drift(
        &self,
        targets: &[(Class, f64)],
        subagent: Option<f64>,
        ratio: f64,
    ) -> Vec<String> {
        let mut drift = Vec::new();
        for &(class, target) in targets {
            let share = self.share(class);
            if !close_enough(share, target) {
                drift.push(format!(
                    "{class:?} is {:.3} % of the bytes, not {:.3} %",
                    share * 100.0,
                    target * 100.0
                ));
            }
        }
        if let Some(target) = subagent {
            let share = self.subagent as f64 / self.decoded.max(1) as f64;
            if !close_enough(share, target) {
                drift.push(format!(
                    "subagent files hold {:.1} % of the bytes, not {:.1} %",
                    share * 100.0,
                    target * 100.0
                ));
            }
        }
        let decoded = self.decoded as f64 / self.disk.max(1) as f64;
        if !close_enough(decoded, ratio) {
            drift.push(format!("{decoded:.2} decoded bytes per byte on disk, not {ratio:.2}"));
        }
        drift
    }

    pub fn claude_drift(&self) -> Vec<String> {
        let mut drift = self.drift(&CLAUDE_SHARES, Some(SUBAGENT_SHARE), 1.0);
        if self.line_sizes.is_empty() {
            drift.push("no Claude Code records".into());
            return drift;
        }
        let density = self.records_per_mib();
        let median = self.percentile(50);
        if !close_enough(density, 242.0) {
            drift.push(format!("{density:.1} records per native MiB, expected 242 ± 10%"));
        }
        if median.abs_diff(1576) > 236 {
            drift
                .push(format!("median Claude Code record is {median} bytes, expected 1,576 ± 15%"));
        }
        drift
    }

    /// Density uses the same 10% tolerance as compression. Allow 15% on
    /// median and p90 and 20% on p99, which samples the few largest commands.
    pub fn codex_drift(&self) -> Vec<String> {
        let mut drift = self.drift(&CODEX_SHARES, None, CODEX_DECODED_PER_DISK);
        if self.line_sizes.is_empty() {
            drift.push("no Codex records".into());
            return drift;
        }
        for (name, actual, target, tolerance) in [
            ("records per decoded MiB", self.records_per_mib(), 257.0, 0.10),
            ("median line bytes", self.percentile(50) as f64, 880.0, 0.15),
            ("p90 line bytes", self.percentile(90) as f64, 8442.0, 0.15),
            ("p99 line bytes", self.percentile(99) as f64, 36377.0, 0.20),
        ] {
            if (actual - target).abs() > tolerance * target {
                drift.push(format!(
                    "{name}: {actual:.1}, expected {target} ± {:.0}%",
                    100.0 * tolerance
                ));
            }
        }
        for required in [
            "event_msg/item_completed/UserMessage",
            "event_msg/item_completed/AgentMessage",
            "response_item/custom_tool_call",
            "response_item/custom_tool_call_output",
            "token_usage_record",
            "world_state",
        ] {
            if !self.kind_bytes.contains_key(required) {
                drift.push(format!("missing Codex kind {required}"));
            }
        }
        drift
    }

    fn records_per_mib(&self) -> f64 {
        self.line_sizes.len() as f64 * 1_048_576.0 / self.decoded as f64
    }

    fn percentile(&self, percent: usize) -> usize {
        self.line_sizes[(self.line_sizes.len() * percent).div_ceil(100) - 1]
    }

    pub fn table(&self) -> String {
        let mut out = format!(
            "{} bytes on disk, {} decoded, {:.1} % in subagent files\n",
            self.disk,
            self.decoded,
            self.subagent as f64 * 100.0 / self.decoded.max(1) as f64
        );
        if !self.line_sizes.is_empty() {
            out.push_str(&format!(
                "  {} records, {:.1} per decoded MiB; line bytes p50 {}, p90 {}, p99 {}\n",
                self.line_sizes.len(),
                self.records_per_mib(),
                self.percentile(50),
                self.percentile(90),
                self.percentile(99)
            ));
        }
        for (class, bytes) in &self.classes {
            out.push_str(&format!("  {class:?}: {bytes} ({:.3} %)\n", self.share(*class) * 100.0));
        }
        for (kind, bytes) in &self.kind_bytes {
            out.push_str(&format!(
                "  {kind} {:.2} %\n",
                *bytes as f64 * 100.0 / self.decoded as f64
            ));
        }
        out
    }
}

/// Reads every file under a tool's folder, decodes native zstd, and adds each line's
/// bytes to its classes. This reads the files, not the generator's own counts.
pub fn measure(root: &Path, harness: Harness) -> Shape {
    let mut shape = Shape::default();
    for entry in walkdir::WalkDir::new(root).sort_by_file_name() {
        let entry = entry.unwrap();
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry.path().to_string_lossy().into_owned();
        shape.disk += entry.metadata().unwrap().len();
        let decoded = decoded(entry.path());
        shape.decoded += decoded.len() as u64;
        if name.contains("/subagents/") {
            shape.subagent += decoded.len() as u64;
        }
        for line in decoded.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()) {
            let value: Value = serde_json::from_slice(line).unwrap();
            if matches!(harness, Harness::ClaudeCode | Harness::Codex) {
                shape.line_sizes.push(line.len() + 1);
            }
            if harness == Harness::Codex {
                let mut kind = value["type"].as_str().unwrap().to_owned();
                for subtype in [&value["payload"]["type"], &value["payload"]["item"]["type"]] {
                    if let Some(name) = subtype.as_str() {
                        kind.push('/');
                        kind.push_str(name);
                    }
                }
                *shape.kind_bytes.entry(kind).or_default() += line.len() as u64 + 1;
            }
            classify(harness, &value, line.len() as u64 + 1, &mut shape.classes);
        }
    }
    shape.line_sizes.sort_unstable();
    shape
}

pub fn encoded(value: &Value) -> u64 {
    serde_json::to_string(value).unwrap().len() as u64
}

/// Base64 image data anywhere below `value`.
pub fn image_bytes(value: &Value) -> u64 {
    match value {
        Value::Object(map) => {
            if map.get("type") == Some(&json!("image")) && value["source"]["type"] == "base64" {
                encoded(&value["source"]["data"])
            } else {
                map.values().map(image_bytes).sum()
            }
        }
        Value::Array(items) => items.iter().map(image_bytes).sum(),
        _ => 0,
    }
}

pub struct Tally<'a> {
    pub out: &'a mut BTreeMap<Class, u64>,
    pub taken: u64,
}

impl Tally<'_> {
    pub fn add(&mut self, class: Class, bytes: u64) {
        *self.out.entry(class).or_default() += bytes;
        self.taken += bytes;
    }
}

/// Adds one record's bytes to its classes; the envelope is what no class claims.
pub fn classify(harness: Harness, v: &Value, line: u64, out: &mut BTreeMap<Class, u64>) {
    let mut t = Tally { out, taken: 0 };
    match harness {
        Harness::ClaudeCode => claude_classes(v, line, &mut t),
        Harness::Codex => codex_classes(v, &mut t),
        _ => {}
    }
    let rest = line - t.taken;
    t.add(Class::Envelope, rest);
}

pub fn claude_classes(v: &Value, line: u64, t: &mut Tally<'_>) {
    match v["type"].as_str().unwrap_or("") {
        "api-request" | "api-request-blob" | "api-request-shape" => t.add(Class::Request, line),
        "attachment" => t.add(Class::Attachment, line),
        "user" if v["isMeta"] != json!(true) => {
            match &v["message"]["content"] {
                text @ Value::String(_) => t.add(Class::Person, encoded(text)),
                Value::Array(blocks) => {
                    for block in blocks {
                        match block["type"].as_str() {
                            Some("text") => t.add(Class::Person, encoded(&block["text"])),
                            Some("image") => t.add(Class::Image, encoded(&block["source"]["data"])),
                            Some("tool_result") => {
                                let images = image_bytes(&block["content"]);
                                t.add(Class::Image, images);
                                t.add(Class::ToolOutput, encoded(&block["content"]) - images);
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            if let Some(copy) = v.get("toolUseResult") {
                let images = image_bytes(copy);
                t.add(Class::Image, images);
                t.add(Class::StructuredCopy, encoded(copy) - images);
            }
        }
        "assistant" => {
            for block in v["message"]["content"].as_array().into_iter().flatten() {
                match block["type"].as_str() {
                    Some("text") => t.add(Class::Assistant, encoded(&block["text"])),
                    Some("thinking") => {
                        t.add(Class::Thinking, encoded(&block["thinking"]));
                        t.add(Class::Signature, encoded(&block["signature"]));
                    }
                    Some("tool_use") => t.add(Class::ToolInput, encoded(&block["input"])),
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

/// Codex puts the harness's context in user-role messages; in this corpus they are the
/// ones that open with the harness's own tags.
pub fn injected(text: &str) -> bool {
    ["# AGENTS.md instructions", "<environment_context>", "<skill>"]
        .iter()
        .any(|tag| text.starts_with(tag))
}

pub fn codex_classes(v: &Value, t: &mut Tally<'_>) {
    let p = &v["payload"];
    match (v["type"].as_str(), p["type"].as_str()) {
        (Some("response_item"), Some("message")) => {
            for block in p["content"].as_array().into_iter().flatten() {
                let text = &block["text"];
                let class = match p["role"].as_str() {
                    Some("assistant") => Class::Assistant,
                    Some("user") if !injected(text.as_str().unwrap_or("")) => Class::Person,
                    _ => Class::Injected,
                };
                t.add(class, encoded(text));
            }
        }
        (Some("response_item"), Some("reasoning")) => {
            for part in p["summary"].as_array().into_iter().flatten() {
                t.add(Class::Thinking, encoded(&part["text"]));
            }
            t.add(Class::EncryptedReasoning, encoded(&p["encrypted_content"]));
        }
        (Some("response_item"), Some("function_call")) => {
            t.add(Class::ToolInput, encoded(&p["arguments"]))
        }
        (Some("response_item"), Some("custom_tool_call")) => {
            t.add(Class::ToolInput, encoded(&p["input"]))
        }
        (Some("response_item"), Some("function_call_output" | "custom_tool_call_output")) => {
            t.add(Class::ToolOutput, encoded(&p["output"]))
        }
        (Some("event_msg"), Some("user_message")) => t.add(Class::Person, encoded(&p["message"])),
        (Some("event_msg"), Some("item_completed")) => t.add(Class::Mirror, encoded(&p["item"])),
        (Some("event_msg"), Some("agent_message")) => t.add(Class::Mirror, encoded(&p["message"])),
        (Some("event_msg"), Some("agent_reasoning")) => t.add(Class::Mirror, encoded(&p["text"])),
        (Some("event_msg"), Some("task_complete")) => {
            t.add(Class::Mirror, encoded(&p["last_agent_message"]))
        }
        (Some("compacted"), _) => t.add(Class::Compaction, encoded(p)),
        _ => {}
    }
}

/// Which class keeps a running total, and how far each class is from its share.
pub struct Steer {
    pub shares: Vec<(Class, f64)>,
    pub tally: BTreeMap<Class, u64>,
    pub written: u64,
    pub harness: Harness,
}

impl Steer {
    pub fn new(harness: Harness, shares: &[(Class, f64)]) -> Self {
        Self { shares: shares.to_vec(), tally: BTreeMap::new(), written: 0, harness }
    }

    pub fn share(&self, class: Class) -> f64 {
        self.shares.iter().find(|(c, _)| *c == class).map_or(0.0, |(_, s)| *s)
    }

    /// Bytes class `class` is short of its share of everything written so far.
    pub fn want(&self, class: Class) -> i64 {
        (self.share(class) * self.written as f64) as i64
            - *self.tally.get(&class).unwrap_or(&0) as i64
    }

    /// A size for the next piece of a class: what the class is short of its share, with
    /// some spread, within bounds.
    pub fn size(&self, r: &mut Rng, class: Class, lo: usize, hi: usize) -> usize {
        let want = self.want(class).max(0) as usize;
        (want + r.range(0, lo)).clamp(lo, hi)
    }

    /// Appends one record and counts its bytes the way `measure` will.
    pub fn push(&mut self, out: &mut Vec<u8>, value: &Value) {
        let line = serde_json::to_vec(value).unwrap();
        let bytes = line.len() as u64 + 1;
        classify(self.harness, value, bytes, &mut self.tally);
        self.written += bytes;
        out.extend_from_slice(&line);
        out.push(b'\n');
    }
}
