//! Responsibilities: recognize disposable state snapshots in adapter-owned layouts.
//! Capture and archive code own byte verification, completeness and expiry.

use crate::{Artifact, ArtifactKind, Harness, SourceRoot};
use serde::Deserialize;
use std::borrow::Cow;

// Read only envelope fields. Large pasted-content objects can be skipped without
// allocating a JSON tree. Escaped strings still decode as ordinary JSON strings.
#[derive(Deserialize)]
struct CodexPrompt<'a> {
    #[serde(borrow)]
    session_id: Cow<'a, str>,
    #[serde(rename = "ts")]
    _timestamp: u64,
    #[serde(borrow, rename = "text")]
    _text: Cow<'a, str>,
}

#[derive(Deserialize)]
struct CodexIndexEntry<'a> {
    #[serde(borrow)]
    id: Cow<'a, str>,
    #[serde(borrow, rename = "thread_name")]
    _title: Cow<'a, str>,
    #[serde(rename = "updated_at")]
    _updated_at: chrono::DateTime<chrono::FixedOffset>,
}

#[derive(Deserialize)]
struct ClaudePrompt<'a> {
    #[serde(borrow, rename = "sessionId")]
    session_id: Cow<'a, str>,
    #[serde(borrow)]
    project: Cow<'a, str>,
    #[serde(rename = "timestamp")]
    _timestamp: u64,
    #[serde(borrow, rename = "display")]
    _text: Cow<'a, str>,
}

/// A path nominates a format. Only inspection of this capture can confirm it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StateFormat {
    CodexDatabase,
    CodexHistory,
    CodexIndex,
    ClaudeHistory,
}

impl StateFormat {
    pub(crate) fn candidate(source: &SourceRoot, artifact: &Artifact) -> Option<Self> {
        use ArtifactKind::{Metadata, Sqlite};
        match (source.harness, artifact.kind, artifact.relative_path.as_str()) {
            (Harness::Codex, Sqlite, name) if super::codex::is_database_name(name) => {
                Some(Self::CodexDatabase)
            }
            (Harness::Codex, Metadata, "history.jsonl") => Some(Self::CodexHistory),
            (Harness::Codex, Metadata, "session_index.jsonl") => Some(Self::CodexIndex),
            (Harness::ClaudeCode, Metadata, "history.jsonl")
                if source.root.file_name().is_none_or(|n| n != "claude-code-sessions") =>
            {
                Some(Self::ClaudeHistory)
            }
            _ => None,
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::CodexDatabase => "codex-threads-sqlite-v1",
            Self::CodexHistory => "codex-prompt-history-v1",
            Self::CodexIndex => "codex-session-index-v1",
            Self::ClaudeHistory => "claude-prompt-history-v1",
        }
    }

    /// Run against the same read transaction that supplies the logical snapshot.
    pub(crate) fn recognizes_database(self, db: &rusqlite::Connection) -> bool {
        self == Self::CodexDatabase && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE type='table' AND name='threads')
             AND EXISTS(SELECT 1 FROM pragma_table_info('threads','main')
                        WHERE name='id' AND upper(type)='TEXT' AND pk=1)
             AND EXISTS(SELECT 1 FROM pragma_table_info('threads','main')
                        WHERE name='title' AND upper(type)='TEXT')",
            [], |row| row.get(0),
        ).unwrap_or(false)
    }

    fn recognizes_line(self, bytes: &[u8]) -> bool {
        // Serde also accepts positional arrays for structs. Native envelopes are objects.
        if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
            return false;
        }
        match self {
            Self::CodexHistory => serde_json::from_slice::<CodexPrompt>(bytes)
                .is_ok_and(|prompt| !prompt.session_id.is_empty()),
            Self::CodexIndex => serde_json::from_slice::<CodexIndexEntry>(bytes)
                .is_ok_and(|entry| !entry.id.is_empty()),
            Self::ClaudeHistory => serde_json::from_slice::<ClaudePrompt>(bytes)
                .is_ok_and(|prompt| !prompt.session_id.is_empty() && !prompt.project.is_empty()),
            Self::CodexDatabase => false,
        }
    }
}

/// Keep a single bounded line while the writer copies native bytes. A bad line,
/// oversized record or unfinished final line leaves the whole capture unproven.
#[derive(Default)]
pub(crate) struct StateLines {
    candidate: Option<StateFormat>,
    line: Vec<u8>,
    saw_record: bool,
    max_record_bytes: usize,
}

impl StateLines {
    pub(crate) fn new(candidate: Option<StateFormat>, max_record_bytes: usize) -> Self {
        Self {
            candidate,
            max_record_bytes: max_record_bytes.min(crate::ParseContext::default().max_record_bytes),
            ..Self::default()
        }
    }

    pub(crate) fn observe(&mut self, bytes: &[u8]) {
        let Some(format) = self.candidate else { return };
        for piece in bytes.split_inclusive(|b| *b == b'\n') {
            if self.line.len() + piece.len() > self.max_record_bytes {
                self.candidate = None;
                break;
            }
            self.line.extend_from_slice(piece);
            if piece.ends_with(b"\n") {
                if !format.recognizes_line(&self.line) {
                    self.candidate = None;
                    break;
                }
                self.saw_record = true;
                self.line.clear();
            }
        }
    }

    pub(crate) fn proof(&self) -> Option<StateFormat> {
        self.candidate.filter(|_| self.saw_record && self.line.is_empty())
    }
}
