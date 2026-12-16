//! Translate native capture receipts into the progress frame sent by the desktop worker.
//! The frame owns display throttling. Capture and index scheduling stay with their producers.
use agent_history::capture::BackupProgress;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Units {
    found: u64,
    files: u64,
    bytes: u64,
    roots: u64,
    updated: u64,
    children: u64,
}
impl Units {
    fn apply(&mut self, p: &BackupProgress, bytes: u64) {
        self.bytes += bytes;
        match p.phase.as_str() {
            "file_found" => self.found += 1,
            "raw_committed" => {
                self.files += 1;
            }
            "new-root" => self.roots += 1,
            "updated-root" => self.updated += 1,
            "new-child" => self.children += 1,
            _ => {}
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolProgress<'a> {
    tool: &'a str,
    files_found: String,
    files_committed: String,
    bytes_committed: String,
    new_roots: String,
    updated_roots: String,
    new_children: String,
}

/// Counts durable receipts between desktop progress frames.
#[derive(Default)]
pub(super) struct DisplayProgress {
    phase: Option<&'static str>,
    sum: Units,
    tools: BTreeMap<&'static str, Units>,
    last: Option<Instant>,
    first_commit: bool,
}
impl DisplayProgress {
    pub fn found(&self) -> u64 {
        self.sum.found
    }
    pub fn files(&self) -> u64 {
        self.sum.files
    }
    pub fn phase(&self) -> Option<&'static str> {
        self.phase
    }

    pub fn advance(&mut self, p: &BackupProgress) -> Option<Value> {
        let bytes = p.committed_bytes();
        self.sum.apply(p, bytes);
        if let Some(tool) = p.harness {
            self.tools.entry(tool.as_str()).or_default().apply(p, bytes);
        }
        let commit = p.phase == "raw_committed" && !self.first_commit;
        self.first_commit |= commit;
        let display = match p.phase.as_str() {
            "file_found" if self.first_commit => Some(("capture", "files", self.sum.files)),
            "file_found" => Some(("discovery", "files", self.sum.found)),
            "raw_committed" | "evidence_written" => Some(("capture", "bytes", self.sum.bytes)),
            "new-root" | "updated-root" => {
                Some(("capture", "conversations", self.sum.roots + self.sum.updated))
            }
            "new-child" => Some(("capture", "children", self.sum.children)),
            "reader_cleanup" => Some(("finishing", "rows", p.units.unwrap_or(0))),
            "index_bytes" => Some(("index", "bytes", p.bytes)),
            "index" => Some(("index", "files", self.sum.files)),
            "finishing" => Some(("finishing", "files", self.sum.files)),
            _ => None,
        };
        self.phase = display.map(|(phase, _, _)| phase);
        let (phase, unit, done) = display?;
        if !commit
            && !matches!(p.phase.as_str(), "index" | "finishing")
            && self.last.is_some_and(|last| last.elapsed() < Duration::from_millis(100))
        {
            return None;
        }
        self.last = Some(Instant::now());
        let per_tool = self
            .tools
            .iter()
            .map(|(tool, u)| ToolProgress {
                tool,
                files_found: u.found.to_string(),
                files_committed: u.files.to_string(),
                bytes_committed: u.bytes.to_string(),
                new_roots: u.roots.to_string(),
                updated_roots: u.updated.to_string(),
                new_children: u.children.to_string(),
            })
            .collect::<Vec<_>>();
        Some(
            json!({"phase":phase,"unit":unit,"done":done.to_string(),"total":null,"perTool":per_tool}),
        )
    }
}
