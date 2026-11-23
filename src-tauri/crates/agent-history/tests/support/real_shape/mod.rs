//! Responsibilities: write a seeded corpus of native agent transcripts with the byte shape
//! measured on real ones (the conversation is about 1 %; tool output, Claude Code's
//! structured copy of it, logged API requests, envelopes, images and signatures are the
//! rest), put a marker word in each kind of text, and measure the shape of the written
//! files by reading them back, so a test can refuse a corpus that drifted from it.
//! Not responsible for: backing up or measuring an archive (`size_budget.rs`), or a closed
//! native schema. Measured shares: docs/architecture/agent-archive-size-tradeoff.md §1.
//! Record shapes follow support/native.rs and docs/architecture/research/agent-history/.
//! Two shapes are this module's assumption, because no document records them: the fields
//! of Claude Code's logged request line beyond its `type` (see `Claude::request`), and
//! how Codex bytes split between classes other than the assistant's text (`CODEX_SHARES`).
#![allow(dead_code)]

mod claude;
mod codex;
mod shape;
mod small;
mod text;

use claude::*;
use codex::*;
pub use shape::*;
use small::*;
use text::*;

use agent_history::{Harness, SourceRoot};
use base64::Engine;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// 2026-11-10T12:00:00Z, the clock every corpus starts from.
const EPOCH_MS: i64 = 1_794_312_000_000;
const CLAUDE_VERSION: &str = "2.1.322";

pub fn time(ms: i64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub fn base64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// The longest run of letters and digits in the first part of a base64 text: a piece of
/// it the archive would hold if it copied the data, and a search term if it indexed it.
/// Runs over 100 characters are skipped, because the index stores a term over 128 bytes
/// as a hash.
pub fn fingerprint(data: &str) -> String {
    data[..data.len().min(4096)]
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|run| run.len() <= 100)
        .max_by_key(|run| run.len())
        .unwrap()
        .to_owned()
}

/// Words still to be put in a transcript, each where its class goes.
#[derive(Default)]
pub struct Marks {
    pub person: Option<String>,
    pub assistant: Option<String>,
    pub thinking: Option<String>,
    /// A command line for the tool's own shell tool.
    pub shell: Option<String>,
    /// Another tool's input: file contents it was asked to write.
    pub tool_input: Option<String>,
    pub tool_output: Option<String>,
    pub request: Option<String>,
    pub attachment: Option<String>,
    pub injected: Option<String>,
}

pub fn tagged(text: String, word: Option<String>) -> String {
    match word {
        Some(word) => format!("{text} ({word})"),
        None => text,
    }
}

/// What the corpus wrote, and the files that grow between backups.
pub struct Corpus {
    pub claude: SourceRoot,
    pub codex: SourceRoot,
    pub pi: SourceRoot,
    pub deepseek: SourceRoot,
    pub markers: Vec<Marker>,
    /// Main Claude Code conversations and Codex rollouts, each a listed conversation.
    pub claude_conversations: usize,
    pub codex_conversations: usize,
    pub other_conversations: usize,
    /// Files that grow, with the offset where each later backup's append starts.
    growing: Vec<(PathBuf, Vec<usize>)>,
    /// For each later backup: the bytes to append to which file.
    appends: Vec<Vec<(PathBuf, Vec<u8>)>>,
}

/// How big each tool's part of the corpus is, in decoded bytes.
#[derive(Clone, Copy)]
pub struct Sizes {
    pub claude: usize,
    pub codex: usize,
    /// pi and DeepSeek each.
    pub other: usize,
}

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// Splits whole lines at about the given fractions of the bytes.
fn split_lines(bytes: &[u8], fractions: &[f64]) -> Vec<Vec<u8>> {
    let mut parts = Vec::new();
    let mut start = 0;
    for fraction in fractions {
        let at = ((bytes.len() as f64 * fraction) as usize).min(bytes.len());
        let end = if at >= bytes.len() {
            bytes.len()
        } else {
            at + bytes[at..].iter().position(|b| *b == b'\n').map_or(bytes.len() - at, |i| i + 1)
        };
        parts.push(bytes[start..end].to_vec());
        start = end;
    }
    parts
}

impl Corpus {
    /// How many more backups have appends waiting.
    pub const GROWTHS: usize = 2;

    /// Writes the whole corpus under `dir`, so its shape can be measured; `rewind` then
    /// cuts the growing files back. One Claude Code transcript grows by two appends,
    /// crossing the archive's 4 MiB slice boundary when the corpus is big enough; one
    /// DeepSeek session, a native zstd file, grows by appended frames.
    pub fn write(dir: &Path, seed: u64, sizes: Sizes) -> Corpus {
        let mut r = Rng::new(seed);
        let roots = |name: &str, harness| SourceRoot { harness, root: dir.join(name) };
        let mut corpus = Corpus {
            claude: roots("claude", Harness::ClaudeCode),
            codex: roots("codex", Harness::Codex),
            pi: roots("pi", Harness::Pi),
            deepseek: roots("deepseek", Harness::Deepseek),
            markers: Vec::new(),
            claude_conversations: 0,
            codex_conversations: 0,
            other_conversations: 0,
            growing: Vec::new(),
            appends: Vec::new(),
        };
        let projects: Vec<Project> =
            PROJECTS.iter().map(|name| Project::new(&mut r, name)).collect();

        let mut system = Rng::new(seed ^ 0x5ca1_ab1e);
        let mut claude = Claude {
            r: Rng::new(r.next()),
            steer: Steer::new(Harness::ClaudeCode, &CLAUDE_SHARES),
            clock: EPOCH_MS,
            system: format!("You are Claude Code.\n\n{}", prose(&mut system, 3_000)),
            markers: Vec::new(),
            image_seen: false,
            signature_seen: false,
        };
        // Subagents write about as much as the main transcripts; each session's subagents
        // make up what earlier ones fell short of or ran over.
        let growing = (sizes.claude as f64 * 0.23).min(5_600_000.0) as usize;
        let (mut written, mut main_written, mut sub_written) = (0, 0, 0);
        let mut index = 0;
        while written < sizes.claude {
            let p = &projects[index % projects.len()];
            let main = if index == 1 {
                growing
            } else {
                claude.r.range(400_000, 1_600_000).min(sizes.claude / 4)
            };
            let subagents = (main_written + main).saturating_sub(sub_written).max(main / 4);
            let (session, bytes, subagents) = claude.session(p, main, subagents, index == 0);
            let folder = corpus.claude.root.join(format!("projects/-home-dev-{}", p.name));
            let file = folder.join(format!("{session}.jsonl"));
            written += bytes.len();
            main_written += bytes.len();
            write(&file, &bytes);
            if index == 1 {
                // The archive sees it at three backups: about 3 MB, 4.6 MB, then all.
                let parts = split_lines(&bytes, &[0.55, 0.82]);
                corpus
                    .growing
                    .push((file.clone(), vec![parts[0].len(), parts[0].len() + parts[1].len()]));
            }
            for (agent, bytes) in subagents {
                written += bytes.len();
                sub_written += bytes.len();
                write(&folder.join(format!("{session}/subagents/agent-{agent}.jsonl")), &bytes);
            }
            corpus.claude_conversations += 1;
            index += 1;
        }
        corpus.markers.append(&mut claude.markers);

        let mut codex = Codex {
            r: Rng::new(r.next()),
            steer: Steer::new(Harness::Codex, &CODEX_SHARES),
            clock: EPOCH_MS,
            markers: Vec::new(),
            encrypted_seen: false,
        };
        let mut written = 0;
        let mut index = 0;
        while written < sizes.codex {
            let p = &projects[index % projects.len()];
            let target = codex.r.range(1_000_000, 4_000_000).min(sizes.codex / 3);
            let (thread, decoded) = codex.rollout(p, target, index == 0);
            written += decoded.len();
            let day = 10 + index % 10;
            let file = corpus.codex.root.join(format!(
                "sessions/2026/11/{day:02}/rollout-2026-11-{day:02}T12-{:02}-00-{thread}.jsonl.zst",
                index % 60
            ));
            write(&file, &zstd::stream::encode_all(decoded.as_slice(), 3).unwrap());
            corpus.codex_conversations += 1;
            index += 1;
        }
        corpus.markers.append(&mut codex.markers);

        let pi = small(&mut corpus, &projects, Rng::new(r.next()), Harness::Pi, sizes.other);
        let deepseek =
            small(&mut corpus, &projects, Rng::new(r.next()), Harness::Deepseek, sizes.other);
        corpus.other_conversations = pi + deepseek;
        corpus
    }

    /// Markers missing from the files, read back from disk. A marker the corpus never
    /// wrote would make a clean archive prove nothing.
    pub fn unwritten(&self) -> Vec<&Marker> {
        let mut found = std::collections::BTreeSet::new();
        for source in [&self.claude, &self.codex, &self.pi, &self.deepseek] {
            let words: Vec<&str> = self
                .markers
                .iter()
                .filter(|m| m.harness == source.harness)
                .map(|m| m.text.as_str())
                .collect();
            let finder = finder(&words, false);
            for entry in walkdir::WalkDir::new(&source.root) {
                let entry = entry.unwrap();
                if entry.file_type().is_file() {
                    let bytes = decoded(entry.path());
                    for hit in finder.find_iter(&bytes) {
                        found.insert((source.harness.as_str(), hit.as_bytes().to_vec()));
                    }
                }
            }
        }
        self.markers
            .iter()
            .filter(|m| !found.contains(&(m.harness.as_str(), m.text.as_bytes().to_vec())))
            .collect()
    }

    /// Cuts each growing file back to what the first backup sees, keeping the rest for
    /// `grow`.
    pub fn rewind(&mut self) {
        self.appends = vec![Vec::new(); Self::GROWTHS];
        for (file, cuts) in &self.growing {
            let bytes = fs::read(file).unwrap();
            let mut ends = cuts.clone();
            ends.push(bytes.len());
            for stage in 0..Self::GROWTHS {
                self.appends[stage]
                    .push((file.clone(), bytes[ends[stage]..ends[stage + 1]].to_vec()));
            }
            fs::write(file, &bytes[..cuts[0]]).unwrap();
        }
    }

    /// Writes the appends for the next backup; false when none are left.
    pub fn grow(&mut self) -> bool {
        if self.appends.is_empty() {
            return false;
        }
        for (file, bytes) in self.appends.remove(0) {
            let mut current = fs::read(&file).unwrap();
            current.extend(bytes);
            fs::write(&file, current).unwrap();
        }
        true
    }
}

fn jsonl(rows: &[Value]) -> Vec<u8> {
    let mut out = Vec::new();
    for row in rows {
        out.extend(serde_json::to_vec(row).unwrap());
        out.push(b'\n');
    }
    out
}

/// A file's bytes, with native zstd decoded.
pub fn decoded(path: &Path) -> Vec<u8> {
    let raw = fs::read(path).unwrap();
    let name = path.to_string_lossy();
    if name.ends_with(".zst") || name.ends_with(".zstd") {
        zstd::stream::decode_all(raw.as_slice()).unwrap()
    } else {
        raw
    }
}

/// Finds any of `words` in bytes, in one pass however many words there are.
pub fn finder(words: &[&str], any_case: bool) -> regex::bytes::Regex {
    let words: Vec<String> = words.iter().map(|w| regex::escape(w)).collect();
    regex::bytes::RegexBuilder::new(&words.join("|"))
        .case_insensitive(any_case)
        .unicode(false)
        .build()
        .unwrap()
}

/// One short Claude Code session: what a backup costs before any corpus bytes.
pub fn tiny(dir: &Path) -> SourceRoot {
    let root = dir.join("tiny");
    let line = json!({"type":"user","uuid":"00000000-0000-4000-8000-000000000001","parentUuid":null,
        "sessionId":"00000000-0000-4000-8000-0000000000aa","timestamp":time(EPOCH_MS),"cwd":"/home/dev/tiny",
        "version":CLAUDE_VERSION,"message":{"role":"user","content":"One short question."}});
    write(
        &root.join("projects/-home-dev-tiny/00000000-0000-4000-8000-0000000000aa.jsonl"),
        &jsonl(&[line]),
    );
    SourceRoot { harness: Harness::ClaudeCode, root }
}
