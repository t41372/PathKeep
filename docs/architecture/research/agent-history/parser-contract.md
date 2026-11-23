# Adapter implementation contract

Working interface for the independently testable `agent-history::adapters` layer.
Tests must be written before its implementation; execute them only during final
verification. These names are shared by adapter implementers and archive code.

```rust
pub enum Harness { ClaudeCode, Codex, Pi, Deepseek }
// serde names: claude-code, codex, pi, deepseek; FromStr accepts these.
pub enum ArtifactKind { Transcript, Attachment, Metadata, Sqlite }
pub struct SourceRoot { pub harness: Harness, pub root: PathBuf }
pub struct Artifact {
    pub path: PathBuf,
    pub relative_path: String,
    pub kind: ArtifactKind,
    pub project_hint: Option<String>,
    pub generation: Option<u64>,
    pub current: bool, // older DeepSeek generations remain raw evidence
}
pub struct Diagnostic {
    pub code: String,
    pub path: Option<String>,
    pub ordinal: Option<u64>,
    pub detail: Option<String>, // never conversation text/credentials
}
pub struct SessionMetadata {
    pub native_id: String,
    pub project_path: Option<String>,
    pub title: Option<String>,
    pub created_at: Option<i64>, // milliseconds, source raw precision retained
    pub updated_at: Option<i64>,
    pub origin: String, // cli | desktop | cowork | unknown
    pub harness_version: Option<String>,
    pub parent_session_id: Option<String>,
    pub model: Option<String>,
}
pub struct NativeEvent {
    pub ordinal: u64, // physical JSONL record ordinal, zero based
    pub native_id: Option<String>,
    pub parent_id: Option<String>,
    pub kind: String,
    pub role: Option<String>,
    pub timestamp: Option<i64>,
    pub text: String,
    pub payload: serde_json::Value,
}
pub struct Reference {
    pub kind: String, // attachment | lineage | tool-output
    pub target: String, // native reference; resolver validates authority
    pub end_byte_offset: Option<u64>,
    pub end_ordinal_exclusive: Option<u64>,
}
pub struct ParseContext {
    pub relative_path: String,
    pub project_hint: Option<String>,
    pub max_record_bytes: usize,
}
pub struct ParseReport {
    pub session: Option<SessionMetadata>,
    pub event_count: u64,
    pub unread_records: u64,
    pub unknown_suffix: Option<UnknownSuffix>,
    pub diagnostics: Vec<Diagnostic>,
    pub references: Vec<Reference>,
    pub complete: bool,
}
pub trait Adapter: Send + Sync {
    fn harness(&self) -> Harness;
    fn discover(&self, source: &SourceRoot,
        emit: &mut dyn FnMut(Artifact) -> crate::Result<()>,
        issues: &mut Vec<Diagnostic>) -> crate::Result<()>;
    // Input has already been decompressed by the shared transport layer.
    fn parse(&self, input: &mut dyn std::io::BufRead,
        context: &ParseContext,
        emit: &mut dyn FnMut(NativeEvent) -> crate::Result<()>)
        -> crate::Result<ParseReport>;
    fn parse_with_records(&self, input: &mut dyn std::io::BufRead,
        context: &ParseContext,
        emit: &mut dyn FnMut(NativeEvent) -> crate::Result<()>,
        observe: &mut dyn FnMut(RecordInterpretation) -> crate::Result<()>)
        -> crate::Result<ParseReport>;
}
pub fn adapter(harness: Harness) -> &'static dyn Adapter;
```

Shared `adapters::common` supplies bounded JSONL record iteration (an oversized
record is drained without allocating it and reported; its raw bytes remain
archived), timestamp conversion, text extraction from known message content,
safe filesystem traversal and bounded diagnostic aggregation. All raw JSON
objects, including unknown event kinds, are emitted. Native content is never
logged. No adapter invokes the harness executable or imports its session manager.

`adapters::{claude,codex,pi,deepseek}` each exposes its zero-sized adapter struct
(`ClaudeAdapter`, `CodexAdapter`, `PiAdapter`, `DeepseekAdapter`) implementing this
trait. Parsers do not read referenced files; reference resolution belongs to
capture. Directory symlinks are not followed by default. Discovery errors are
reported rather than silently swallowed. Explicit source roots allow custom
profiles without changing process-global HOME/environment values.

The core retains all raw revisions, and normalization records are tied to the
physical source/revision. Native session IDs are grouping facts, not globally
unique primary keys. Source-specific branches and lineage survive in payloads
and references; a linear presentation must not pretend they are a single transcript.

## Physical record interpretation

Claude Code, Codex, pi and DeepSeek implement `Adapter::parse_with_records`. Its event callback still receives the legacy projection. Its record callback receives one `RecordInterpretation` per framed row, including blanks and framing failures. The locator gives the zero-based physical ordinal and half-open decoded byte span. For retained sources, `Archive::scan_interpreted_revision` supplies the revision-bound locator and native frame restart needed for exact reads. The context identifies the decoder and its header version. Native IDs, parent IDs, response IDs, turn IDs and token samples are optional. Codex cumulative token samples must be differenced within their producing rollout. Repeated Claude usage samples can name the same native response.

| Outcome          | Meaning                                                                                                          |
| ---------------- | ---------------------------------------------------------------------------------------------------------------- |
| Understood       | The adapter recognizes the native envelope and the required parts. Tool output can be fully understood and cold. |
| Known ignorable  | A blank or an explicitly ignorable DeepSeek event retains its physical position.                                 |
| Opaque           | A required kind, block, format or producer is unfamiliar. Known independent parts still have descriptors.        |
| Malformed        | The record boundary is known, but the JSON or a required native field is invalid.                                |
| Resource limited | A framed record exceeds the byte budget, or bounded provenance matching cannot finish.                           |

The last three outcomes contribute one unread record each, regardless of the number of affected blocks. A decoder limit or invalid native compressed stream can leave an unframed suffix. Its boundary is the decoded end of the last proven record and the next physical ordinal. It contributes no record count. Evidence read failures, cancellation and consumer failures abort their operation.

Parser version 7 records `unread_records` and optional `unknown_suffix` in the existing versioned evidence report. Earlier reports deserialize with default values and are reparsed on the next backup. The reader combines its existing framing coverage with exact object positions in the projection gap index. Prefix and leaf reads use the corresponding ordinal ranges. Diagnostic examples remain bounded. Backup notes count file conditions and keep the affected-object count as diagnostic detail. A source that supplies no defensible session identity remains available by physical source and revision. Existing generation rules still apply to DeepSeek.

## Authored parts

Descriptors carry the original zero-based native block number and one of `user`, `agent`, `thinking`, `cold` and `unread`. Several spans can belong to the same block, for example a command and its other arguments. Eligible spans carry their text. Cold and unread descriptors refer back to the retained record. Fields outside the explicit native slots below stay cold. Consumers order records by locator, since Codex input provenance can be settled after a later event.

| Harness          | User                                                                                                                                                                               | Agent                                                                                                                                                                                                                                                                                   | Thinking                                                                                                                                                                    | Cold or unread                                                                                                                                                                                                                                        |
| ---------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Claude Code      | A user envelope's `message.content` string or `text` block. A supplied role must agree.                                                                                            | Assistant `text.text` and `Bash` tool use's `input.command`.                                                                                                                                                                                                                            | Assistant `thinking.thinking`.                                                                                                                                              | Meta and synthetic messages, subagent assignments, recognized command envelopes, embedded reminder spans, signatures, redacted thinking, other tool arguments, tool results, attachments and request logs. Unrecognized blocks keep their positions.  |
| Codex            | Native `event_msg.user_message.message`, completed `UserMessage` text blocks and genuine `response_item.message` user `input_text`. Native UI input settles ambiguous model input. | Assistant `output_text`, `agent_message.message`, completed `AgentMessage` text including `Text`, `shell` arguments.command, `exec_command` arguments.cmd and `local_shell_call.action.command`. Shell wrapper argv exposes its script. Direct argv retains its separate literal words. | Response reasoning summary and reasoning-text blocks, `agent_reasoning.text`, `agent_reasoning_raw_content.text`, and completed `Reasoning.summary_text` and `raw_content`. | Developer/system messages, instruction, environment and hook envelopes, compaction, encrypted reasoning, other tools and arguments, media and outputs. Unmatched model input with a UI user producer stays cold and counts as unread.                 |
| pi               | Supported v1–v3 `message.role=user` string or text-block content.                                                                                                                  | Assistant text blocks, the `bash` tool call's `arguments.command`, and `bashExecution.command`.                                                                                                                                                                                         | Assistant `thinking.thinking`.                                                                                                                                              | Tool results, shell output, signatures, images, custom messages, legacy `hookMessage`, edits, compaction and extension state. Future versions are opaque.                                                                                             |
| DeepSeek Harness | Recognized `user/message` with `data.role=user`, `source.kind=user` and text blocks.                                                                                               | Model-produced `assistant/message` text blocks, and the command string in a `bash` or `pwsh` dispatch's arguments.                                                                                                                                                                      | Model-produced assistant `reasoning.text`.                                                                                                                                  | Runtime context, legacy user-wrapped tool results, tool proposals, other arguments, outputs, streams, attempts and attachments. Unknown producer kinds stay cold and count as unread. Historical layouts retain their existing limited format status. |

Codex input matching uses whole ordered authored spans within a turn, with adjacency or corresponding IDs. One UI observation can corroborate one model message. A response-only rollout admits ordinary user input at EOF. The streaming adapter holds at most 256 pending user records and a 16 MiB byte budget. On exhaustion it withholds unresolved model text and reports the interpretation limit. A recognized native response takes precedence over an adjacent matching UI reply or thinking observation.

DeepSeek's pinned native registrations specify the shell names and the string argument. [Bash registration](https://github.com/deepseek-ai/deepseek-harness/blob/fcc0ad462172522aaf5c93a7b2e01f6b9f0b0159/packages/shell/tool-bash/src/index.ts#L369-L379) and [PowerShell registration](https://github.com/deepseek-ai/deepseek-harness/blob/fcc0ad462172522aaf5c93a7b2e01f6b9f0b0159/packages/shell/tool-pwsh/src/index.ts#L385-L396).
