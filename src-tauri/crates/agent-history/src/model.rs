//! Responsibilities: stable, loss-aware values shared by capture and adapters.
//! Not responsible for: locating files, interpreting native formats or storage.

use std::{fmt, path::PathBuf, str::FromStr};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A storage format, independent of which model provider generated a response.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Harness {
    ClaudeCode,
    Codex,
    Pi,
    Deepseek,
    Continue,
    Cline,
    RooCode,
    Antigravity,
    Devin,
}

impl Harness {
    /// The formats registered in this build, used for capability enumeration.
    pub const ALL: [Self; 9] = [
        Self::ClaudeCode,
        Self::Codex,
        Self::Pi,
        Self::Deepseek,
        Self::Continue,
        Self::Cline,
        Self::RooCode,
        Self::Antigravity,
        Self::Devin,
    ];

    /// The formats the desktop app offers as tools. One list, so a new tool cannot be
    /// readable by backup yet missing from the preview or the project-folder checks.
    pub const DESKTOP: [Self; 6] =
        [Self::ClaudeCode, Self::Codex, Self::Pi, Self::Deepseek, Self::Antigravity, Self::Devin];

    /// The portable identifier used in source declarations and exported evidence.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Pi => "pi",
            Self::Deepseek => "deepseek",
            Self::Continue => "continue",
            Self::Cline => "cline",
            Self::Devin => "devin",
            Self::Antigravity => "antigravity",
            Self::RooCode => "roo-code",
        }
    }
}

impl fmt::Display for Harness {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for Harness {
    type Err = crate::Error;

    fn from_str(value: &str) -> crate::Result<Self> {
        match value {
            "claude-code" | "claude" => Ok(Self::ClaudeCode),
            "codex" => Ok(Self::Codex),
            "pi" => Ok(Self::Pi),
            "deepseek" | "deepseek-harness" | "dsh" => Ok(Self::Deepseek),
            "continue" => Ok(Self::Continue),
            "cline" => Ok(Self::Cline),
            "devin" => Ok(Self::Devin),
            "antigravity" => Ok(Self::Antigravity),
            "roo-code" | "roo" => Ok(Self::RooCode),
            _ => Err(crate::Error::InvalidInput("unknown harness identifier".into())),
        }
    }
}

/// Distinguishes parseable transcripts from associated evidence and native stores.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
    Transcript,
    Attachment,
    Metadata,
    Sqlite,
}

/// Explicit roots keep independent profiles separate without changing HOME.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRoot {
    pub harness: Harness,
    pub root: PathBuf,
}

/// An adapter's inventory claim; capture must validate the path again before use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    pub path: PathBuf,
    pub relative_path: String,
    pub kind: ArtifactKind,
    pub project_hint: Option<String>,
    pub generation: Option<u64>,
    pub current: bool,
}

/// A content-free explanation of a coverage limitation, suitable for translation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// A bounded breakdown of a warning omission marker. Older markers only carry a total.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub omitted_warnings: Vec<WarningReason>,
    pub code: String,
    pub path: Option<String>,
    pub ordinal: Option<u64>,
    pub detail: Option<String>,
}

/// Counts by cause survive merging bounded diagnostic samples from different producers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarningReason {
    pub code: String,
    pub detail: Option<String>,
    pub count: u64,
}

/// Native grouping facts never replace the physical source's archive identity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionMetadata {
    pub native_id: String,
    pub project_path: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional_project_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_step_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_head: Option<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub subagent_heads: std::collections::BTreeMap<String, String>,
    pub title: Option<String>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    pub origin: String,
    pub harness_version: Option<String>,
    pub parent_session_id: Option<String>,
    pub forked_from_session_id: Option<String>,
    pub model: Option<String>,
}

impl Default for SessionMetadata {
    fn default() -> Self {
        Self {
            native_id: String::new(),
            project_path: None,
            additional_project_paths: vec![],
            reported_step_count: None,
            active_head: None,
            subagent_heads: Default::default(),
            title: None,
            created_at: None,
            updated_at: None,
            origin: "unknown".into(),
            harness_version: None,
            parent_session_id: None,
            forked_from_session_id: None,
            model: None,
        }
    }
}

/// One native object plus searchable facts; payload retains unknown fields/types.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NativeEvent {
    /// Original reference occurrences. Capture uses the adapter’s settled occurrences
    /// so a UI path already supplied by the conversation does not become a file lookup.
    #[serde(skip)]
    pub references: Vec<Reference>,
    pub ordinal: u64,
    pub native_id: Option<String>,
    pub parent_id: Option<String>,
    pub kind: String,
    pub role: Option<String>,
    pub timestamp: Option<i64>,
    pub text: String,
    pub payload: Value,
}

/// An untrusted native pointer which capture resolves only inside approved roots.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference {
    pub kind: String,
    pub target: String,
    pub end_byte_offset: Option<u64>,
    pub end_ordinal_exclusive: Option<u64>,
}

/// Per-file parser limits can degrade a projection without dropping raw evidence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParseContext {
    pub relative_path: String,
    pub project_hint: Option<String>,
    pub max_record_bytes: usize,
}

impl Default for ParseContext {
    fn default() -> Self {
        Self {
            relative_path: String::new(),
            project_hint: None,
            max_record_bytes: 16 * 1024 * 1024,
        }
    }
}

/// Describes interpretation coverage separately from successful raw capture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParseReport {
    /// Content identity of a Codex stream whose decoder reached a verified EOF.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decoded_digest: Option<String>,
    pub session: Option<SessionMetadata>,
    pub event_count: u64,
    #[serde(default)]
    pub unread_records: u64,
    /// Framed record total. Older reports cannot distinguish zero recognized
    /// records from omitted diagnostic samples.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physical_records: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unknown_suffix: Option<crate::adapters::interpretation::UnknownSuffix>,
    pub diagnostics: Vec<Diagnostic>,
    pub references: Vec<Reference>,
    pub complete: bool,
}

impl Diagnostic {
    /// The producer's encrypted-body marker, retained in the unreadable reader version.
    pub(crate) const TOOL_ENCRYPTED_BODY: &'static str = "tool_encrypted_body";

    pub(crate) fn encrypted_reader(parser: &str) -> bool {
        parser.strip_prefix("agent-history-unreadable/").and_then(|tail| tail.split('/').nth(1))
            == Some(Self::TOOL_ENCRYPTED_BODY)
    }
}

impl ParseReport {
    pub(crate) fn identified_gap(&self) -> Option<(&SessionMetadata, &'static str)> {
        let metadata = self.session.as_ref()?;
        self.diagnostics
            .iter()
            .any(|d| d.code == Diagnostic::TOOL_ENCRYPTED_BODY)
            .then_some((metadata, Diagnostic::TOOL_ENCRYPTED_BODY))
    }
}

impl Default for ParseReport {
    fn default() -> Self {
        Self {
            session: None,
            decoded_digest: None,
            event_count: 0,
            unread_records: 0,
            physical_records: None,
            unknown_suffix: None,
            diagnostics: Vec::new(),
            references: Vec::new(),
            complete: true,
        }
    }
}
