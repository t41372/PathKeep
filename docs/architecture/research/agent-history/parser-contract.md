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
    pub physical_records: Option<u64>,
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
| Known ignorable  | Blanks, known Claude session/UI state and explicitly ignorable DeepSeek events retain their physical positions.  |
| Opaque           | A required kind, block, format or producer is unfamiliar. Known independent parts still have descriptors.        |
| Malformed        | The record boundary is known, but the JSON or a required native field is invalid.                                |
| Resource limited | A framed record exceeds the byte budget, or bounded provenance matching cannot finish.                           |

The last three outcomes contribute one unread record each, regardless of the number of affected blocks. A decoder limit or invalid native compressed stream can leave an unframed suffix. Its boundary is the decoded end of the last proven record and the next physical ordinal. It contributes no record count. Evidence read failures, cancellation and consumer failures abort their operation.

Starting with parser version 7, the adapter records `unread_records` and optional `unknown_suffix` in the existing versioned evidence report. Earlier reports deserialize with default values. Claude Code and Codex now use parser version 8 so the next backup revisits their previous format decisions even when the source digest is unchanged. The reader combines its existing framing coverage with exact object positions in the projection gap index. Prefix and leaf reads use the corresponding ordinal ranges. Diagnostic examples remain bounded. Backup notes count file conditions and keep the affected-object count as diagnostic detail. A source that supplies no defensible session identity remains available by physical source and revision. Existing generation rules still apply to DeepSeek.

New framed reports also store `physical_records`, including blank and malformed records. When this total equals `unread_records` and the captured revision has no established conversation identity, backup records an `unsupported-format` note for the physical file. A cached identity-less report from before the total was recorded is reinterpreted once. A known-ignorable row counts toward the physical total and protects against a whole-file format alert.

## Authored parts

Descriptors carry the original zero-based native block number and one of `user`, `agent`, `thinking`, `cold` and `unread`. Several spans can belong to the same block, for example a command and its other arguments. Eligible spans carry their text. Cold and unread descriptors refer back to the retained record. Fields outside the explicit native slots below stay cold. Consumers order records by locator, since Codex input provenance and Claude queued delivery can be settled after a later event.

| Harness          | User                                                                                                                                                                                                                                                              | Agent                                                                                                                                                                                                                                                                                             | Thinking                                                                                                                                                                    | Cold or unread                                                                                                                                                                                                                                                                                                         |
| ---------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Claude Code      | Human `message.content` strings or text blocks, including the command inside `<bash-input>`. `origin.kind` takes precedence over `promptSource`. A human queued prompt remains user-authored until a later user span accounts for that occurrence.                | Assistant `text.text` and `Bash` tool use's `input.command`.                                                                                                                                                                                                                                      | Assistant `thinking.thinking`.                                                                                                                                              | Session/UI state, context attachments, meta and synthetic messages, task notifications, subagent assignments, shell output wrappers, embedded reminder spans, signatures, tool results (including advisor results), other arguments and request logs. Unrecognized blocks keep their positions.                        |
| Codex            | Native `event_msg.user_message.message`, completed `UserMessage` text blocks and genuine `response_item.message` user `input_text`. Native UI input settles ambiguous model input. Standalone image delimiters bracketing an input image are cold during pairing. | Assistant `output_text`, `event_msg.agent_message.message`, completed `AgentMessage` text including `Text`, `shell` arguments.command, `exec_command` arguments.cmd and `local_shell_call.action.command`. Shell wrapper argv exposes its script. Direct argv retains its separate literal words. | Response reasoning summary and reasoning-text blocks, `agent_reasoning.text`, `agent_reasoning_raw_content.text`, and completed `Reasoning.summary_text` and `raw_content`. | Subagent input, developer/system messages, world state, injected tags, compaction, encrypted reasoning, tool/extension activity, inter-agent messages, media and outputs. The outer `token_usage_record` is cold and supplies no meter. Unmatched model input with a UI user producer stays cold and counts as unread. |
| pi               | Supported v1–v3 `message.role=user` string or text-block content, and the person's `bashExecution.command` from a `!` invocation.                                                                                                                                 | Assistant text blocks and the `bash` tool call's `arguments.command`.                                                                                                                                                                                                                             | Assistant `thinking.thinking`.                                                                                                                                              | Tool results, shell output, signatures, images, custom messages, legacy `hookMessage`, edits, compaction and extension state. Future versions are opaque.                                                                                                                                                              |
| DeepSeek Harness | Recognized `user/message` with `data.role=user`, `source.kind=user` and text blocks.                                                                                                                                                                              | Model-produced `assistant/message` text blocks, and the command string in a `bash` or `pwsh` dispatch's arguments.                                                                                                                                                                                | Model-produced assistant `reasoning.text`.                                                                                                                                  | Runtime context, legacy user-wrapped tool results, tool proposals, other arguments, outputs, streams, attempts and attachments. Unknown producer kinds stay cold and count as unread. Historical layouts retain their existing limited format status.                                                                  |

Claude user messages still require a compatible role and pass the meta, synthetic and sidechain checks. A human origin admits user text. Task-notification, coordinator and peer origins are cold. When the origin kind is absent, `typed`, `queued` and `suggestion_accepted` admit user text and `system` is cold. Unknown producer values are cold and make the record opaque. Older records with neither field use their native message and block structure. A leading tag outside the recognized wrapper list stays part of the person's text.

A `queued_command` attachment in prompt mode carries human text when its origin kind is human or absent. Only the prompt field can enter authored output. Its later verbatim occurrence inside a genuine user span consumes one queued copy. Matches use disjoint character ranges in the same file. The window covers 256 physical records and holds up to 16 MiB of queued records. When the window or comparison budget is exhausted, an unconfirmed queued prompt keeps its user span. Task-notification deliveries stay cold.

Codex input matching uses whole ordered authored spans within a turn, with adjacency or corresponding IDs. One UI observation can corroborate one model message. A response-only rollout admits ordinary user input at EOF. The streaming adapter holds at most 256 pending user records and a 16 MiB byte budget. On reaching either bound before a UI producer appears, it checks the same evidence through EOF. An intact response-only rollout then releases model inputs individually. A mixed rollout pairs against its native UI copies within each turn. A single mixed turn past either bound keeps its UI copies and withholds the model copies, reporting the interpretation limit; no real turn comes near it, because a prompt is bounded by the model's context. An unknown suffix cannot establish the absence of a UI producer. A standalone adapter consumer supplies a fresh decoded reader with `CodexAdapter::parse_replayable` for these rollouts. A recognized native response takes precedence over an adjacent matching UI reply or thinking observation.

The model-side image triplet consists of an `input_text` opening delimiter (`<image>` or `<image name=…>`), an `input_image`, and an `input_text` closing delimiter. Their original block numbers remain available. Codex also injects `turn_aborted`, `external_codex_apps_open_page` and `recommended_plugins` envelopes. In a thread identified as a subagent by its session metadata, model-side user-role input and its UI user copy are cold and bypass human-input pairing.

DeepSeek's pinned native registrations specify the shell names and the string argument. [Bash registration](https://github.com/deepseek-ai/deepseek-harness/blob/fcc0ad462172522aaf5c93a7b2e01f6b9f0b0159/packages/shell/tool-bash/src/index.ts#L369-L379) and [PowerShell registration](https://github.com/deepseek-ai/deepseek-harness/blob/fcc0ad462172522aaf5c93a7b2e01f6b9f0b0159/packages/shell/tool-pwsh/src/index.ts#L385-L396).

## Maintaining the format catalogue

Extend the synthetic JSONL files under `src-tauri/crates/agent-history/tests/fixtures/format-catalogue/` and the `extend_the_claude_and_codex_format_catalogues_when_adding_native_kinds` oracle together. It checks every physical record's outcome, all eligible text and its original part number, and the distinction between the two Codex usage records.

The ignored census runs the same adapter interpretation on a selected tree of transcript copies. Standard `rollout-*.jsonl` and `rollout-*.jsonl.zst` names select Codex. Other plain JSONL files select Claude Code. It skips symlinks and emits aggregate counts only. Printed kind names come from a reviewed vocabulary; unlisted discriminator values are withheld even if they look like harmless kind names. Run the catalogue example from `src-tauri`.

```sh
PATHKEEP_FORMAT_CENSUS_ROOT="$PWD/crates/agent-history/tests/fixtures/format-catalogue" \
  cargo test -p agent-history --test format_census census_of_a_real_folder -- --ignored --nocapture
```

Claude tool_result content is visited in block order. Codex response output and completed-item content and output use the same traversal as native reference collection. Renderer 13 retains the owning call in image descriptors.
