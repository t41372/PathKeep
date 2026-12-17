//! Responsibilities: register independently maintained native-format readers.
//! Not responsible for: archive writes, reference authorization or presentation.

use std::io::BufRead;

pub use crate::model::*;

pub mod antigravity;
pub mod claude;
pub mod codex;
pub mod common;
pub mod deepseek;
pub mod devin;
pub mod identity;
pub mod interpretation;
pub(crate) mod media;
pub mod pi;
pub mod session_json;
pub mod sqlite_transcript;
pub(crate) mod state;

pub use claude::ClaudeAdapter;
pub use codex::CodexAdapter;
pub use deepseek::DeepseekAdapter;
pub use pi::PiAdapter;
pub use session_json::{ClineAdapter, ContinueAdapter, RooCodeAdapter};

/// Identifies a container whose native members are captured together in one snapshot.
pub enum SharedStore {
    DevinLocal,
}

/// Replace a logical member address only when its native adapter owns that address.
pub fn member_store_path(tool: &str, path: &str) -> Option<&'static str> {
    adapter(tool.parse().ok()?).member_store_path(path)
}

/// Adapters interpret retained bytes without importing a harness's mutating loader.
pub trait Adapter: Send + Sync {
    /// Whether bytes at this recorded native path may publish a conversation.
    fn publishes_transcript(&self, _relative_path: &str) -> bool {
        true
    }

    fn harness(&self) -> Harness;

    fn shared_store(&self, _artifact: &Artifact) -> Option<SharedStore> {
        None
    }

    /// Virtual members never authorize filesystem lookups of their display path.
    fn virtual_member(&self, path: &str) -> bool {
        self.member_store_path(path).is_some()
    }

    /// The physical file shown to the user for a logical member of a shared store.
    fn member_store_path(&self, _path: &str) -> Option<&'static str> {
        None
    }

    /// A transcript may use the existing logical SQLite capture codec instead of native bytes.
    fn sqlite_transcript(&self, _path: &str) -> Option<sqlite_transcript::SqliteTranscript> {
        None
    }

    /// Supplies a content-derived identity while leaving foreign identities as native links.
    fn conversation_key(
        &self,
        session: &SessionMetadata,
        source_id: &str,
        relative_path: &str,
        first_digest: &str,
        first: &serde_json::Value,
    ) -> identity::ConversationKey;

    /// JSONL identity is established only after the tool finishes its first record.
    fn needs_first_line_end(&self) -> bool {
        true
    }

    /// Some native formats replace older physical generations instead of querying them.
    fn current_source_only(&self) -> bool {
        false
    }

    /// Native filename time settles sources whose last recorded activity is equal.
    fn source_time(&self, _path: &str) -> Option<String> {
        None
    }

    /// Only a tool that actually stores lineage paths may authorize path resolution.
    fn lineage_is_path(&self) -> bool {
        false
    }

    /// Physical native references can name a file independently of its conversation.
    fn physical_source_id(&self, _path: &str) -> Option<String> {
        None
    }

    /// A failed captured generation can still be associated by its native owned folder.
    fn generation_group(&self, _path: &str) -> Option<String> {
        None
    }

    /// Selects the ordinary retention policy, including verified prefix sharing.
    /// State expiry requires separate proof for the captured revision.
    fn retention(&self, artifact: &Artifact) -> &'static str {
        default_retention(artifact)
    }

    /// Stream known source artifacts; report unreadable areas rather than hiding them.
    fn discover(
        &self,
        source: &SourceRoot,
        emit: &mut dyn FnMut(Artifact) -> crate::Result<()>,
        issues: &mut Vec<Diagnostic>,
    ) -> crate::Result<()>;

    /// Desktop backups can stop a walk before the next matching file is found.
    fn discover_cancellable(
        &self,
        cancel: &crate::capture::Discovery,
        source: &SourceRoot,
        emit: &mut dyn FnMut(Artifact) -> crate::Result<()>,
        issues: &mut Vec<Diagnostic>,
    ) -> crate::Result<()> {
        cancel.check()?;
        self.discover(source, emit, issues)
    }

    /// Emit every native JSON object from already decompressed input.
    fn parse(
        &self,
        input: &mut dyn BufRead,
        context: &ParseContext,
        emit: &mut dyn FnMut(NativeEvent) -> crate::Result<()>,
    ) -> crate::Result<ParseReport>;

    /// Deliver physical interpretation separately from the legacy event projection.
    /// JSON document adapters retain their existing event-only interface.
    fn parse_with_records(
        &self,
        input: &mut dyn BufRead,
        context: &ParseContext,
        emit: &mut dyn FnMut(NativeEvent) -> crate::Result<()>,
        _observe: &mut dyn FnMut(interpretation::RecordInterpretation) -> crate::Result<()>,
    ) -> crate::Result<ParseReport> {
        self.parse(input, context, emit)
    }
    /// Stream reference occurrences that still require capture. Some native UI
    /// paths can only be resolved after a later record confirms the same input.
    fn parse_for_capture(
        &self,
        input: &mut dyn BufRead,
        context: &ParseContext,
        references: &mut dyn FnMut(u64, Vec<Reference>) -> crate::Result<()>,
        observe: &mut dyn FnMut(interpretation::RecordInterpretation) -> crate::Result<()>,
    ) -> crate::Result<ParseReport> {
        self.parse_with_records(
            input,
            context,
            &mut |e| references(e.ordinal, e.references),
            observe,
        )
    }
}

/// Drive both capture consumers from the same decoded line and frame position.
pub(crate) fn parse_for_pages(
    harness: Harness,
    input: &mut dyn BufRead,
    context: &ParseContext,
    references: &mut dyn FnMut(u64, Vec<Reference>) -> crate::Result<()>,
    observe: &mut dyn FnMut(interpretation::RecordInterpretation) -> crate::Result<()>,
    feed: interpretation::ReaderFeed<'_, '_>,
    replay: &mut interpretation::Replay<'_>,
) -> crate::Result<ParseReport> {
    match harness {
        Harness::ClaudeCode => claude::parse_transcript(
            input,
            context,
            &mut |event| references(event.ordinal, event.references),
            observe,
            Some(feed),
        ),
        Harness::Codex => codex::parse_rollout(
            input,
            context,
            codex::RolloutSink::Capture(references),
            observe,
            Some(feed),
            replay,
        ),
        _ => Err(crate::Error::Unsupported("shared native record stream".into())),
    }
}

/// A single registry prevents discovery and parsing from choosing different readers.
pub fn adapter(harness: Harness) -> &'static dyn Adapter {
    match harness {
        Harness::Devin => &devin::Devin,
        Harness::Antigravity => &antigravity::Antigravity,
        Harness::ClaudeCode => &ClaudeAdapter,
        Harness::Codex => &CodexAdapter,
        Harness::Pi => &PiAdapter,
        Harness::Deepseek => &DeepseekAdapter,
        Harness::Continue => &ContinueAdapter,
        Harness::Cline => &ClineAdapter,
        Harness::RooCode => &RooCodeAdapter,
    }
}

/// Generic artifact semantics contain no knowledge of a particular tool's layout.
pub(crate) fn default_retention(artifact: &Artifact) -> &'static str {
    match artifact.kind {
        ArtifactKind::Transcript => "appended",
        ArtifactKind::Attachment => "write-once",
        ArtifactKind::Sqlite | ArtifactKind::Metadata => "document",
    }
}
