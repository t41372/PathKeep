//! Pi's native JSONL history, without invoking its mutating SessionManager.
//!
//! Responsibilities: discover session artifacts, preserve every parsed object,
//! and expose message, branch, and declared artifact evidence for later queries.
//! Not responsible for replaying model context, reading referenced files, native
//! migration, or guessing whether a session came from TUI, RPC, or a desktop app.

use crate::read_model::{PartKind, RecordPart, parts};
use std::collections::HashSet;
use std::io::BufRead;
use std::path::Path;

use serde_json::Value;

use super::{Adapter, common};
mod references;
use crate::Result;
use crate::model::{
    Artifact, ArtifactKind, Diagnostic, Harness, NativeEvent, ParseContext, ParseReport, Reference,
    SessionMetadata, SourceRoot,
};

const CURRENT_VERSION: u64 = 3;

/// Keeps Pi's original branches and extension data available independently of Pi.
pub struct PiAdapter;

impl Adapter for PiAdapter {
    fn harness(&self) -> Harness {
        Harness::Pi
    }

    fn lineage_is_path(&self) -> bool {
        // SessionManager records parentSession as a path; forks already copy their own history.
        true
    }

    fn conversation_key(
        &self,
        session: &SessionMetadata,
        _source_id: &str,
        _path: &str,
        first_digest: &str,
        first: &Value,
    ) -> super::identity::ConversationKey {
        // Appends and exact copies preserve the header. Pi can rewrite a legacy header on resume.
        let native = if session.native_id.is_empty() && first["type"] == "session" {
            first["id"].as_str().unwrap_or_default().to_owned()
        } else {
            session.native_id.clone()
        };
        super::identity::ConversationKey::new(native, first_digest.into())
    }

    fn discover(
        &self,
        source: &SourceRoot,
        emit: &mut dyn FnMut(Artifact) -> Result<()>,
        issues: &mut Vec<Diagnostic>,
    ) -> Result<()> {
        self.discover_cancellable(&crate::capture::Discovery::default(), source, emit, issues)
    }

    fn discover_cancellable(
        &self,
        cancel: &crate::capture::Discovery,
        source: &SourceRoot,
        emit: &mut dyn FnMut(Artifact) -> Result<()>,
        issues: &mut Vec<Diagnostic>,
    ) -> Result<()> {
        // Selecting a nested default must not hide an intermediate symlink from
        // walk_files, which only sees the root it is given and its descendants.
        for candidate in [&source.root, &source.root.join("agent")] {
            if cancel.metadata(candidate).is_ok_and(|meta| meta.file_type().is_symlink()) {
                common::push_diagnostic(
                    issues,
                    Diagnostic {
                        omitted_warnings: Vec::new(),
                        code: "symlink_skipped".into(),
                        path: Some(candidate.to_string_lossy().into_owned()),
                        ordinal: None,
                        detail: None,
                    },
                );
                return Ok(());
            }
        }
        let nested = source.root.join("agent/sessions");
        let direct = source.root.join("sessions");
        // Let the no-follow walker report a linked sessions directory in its own right.
        let sessions_entry = |p: &std::path::Path| {
            cancel.metadata(p).is_ok_and(|m| m.is_dir() || m.file_type().is_symlink())
        };
        let root = if sessions_entry(&nested) {
            nested
        } else if sessions_entry(&direct) {
            direct
        } else {
            if source.root.ends_with(".pi/agent") {
                return Ok(());
            }
            source.root.clone()
        };
        common::walk_files_cancellable(
            cancel,
            &root,
            &mut |path| {
                if path.extension().and_then(|part| part.to_str()) != Some("jsonl") {
                    cancel.unknown_file();
                    return Ok(());
                }
                let relative_path = artifact_path(&source.root, &path);
                emit(Artifact {
                    path,
                    relative_path,
                    kind: ArtifactKind::Transcript,
                    // The encoded directory is lossy. Only the header proves cwd.
                    project_hint: None,
                    generation: None,
                    current: true,
                })
            },
            issues,
        )
    }

    fn parse(
        &self,
        input: &mut dyn BufRead,
        context: &ParseContext,
        emit: &mut dyn FnMut(NativeEvent) -> Result<()>,
    ) -> Result<ParseReport> {
        self.parse_with_records(input, context, emit, &mut |_| Ok(()))
    }

    fn parse_with_records(
        &self,
        input: &mut dyn BufRead,
        context: &ParseContext,
        emit: &mut dyn FnMut(NativeEvent) -> Result<()>,
        observe: &mut dyn FnMut(super::interpretation::RecordInterpretation) -> crate::Result<()>,
    ) -> Result<ParseReport> {
        let mut state = ParseState::new(context);
        let mut read_issues = Vec::new();
        let stats = super::interpretation::records(
            self.harness(),
            input,
            context,
            &mut |value, ordinal| emit(state.event(value, ordinal)),
            observe,
            &mut read_issues,
        )?;
        if state.session.is_none() {
            state.issue("pi-missing-header", None);
            state.complete = false;
        }
        for issue in read_issues {
            common::push_diagnostic(&mut state.diagnostics, issue);
        }
        Ok(ParseReport {
            decoded_digest: None,
            session: state.session,
            event_count: stats.emitted_records,
            unread_records: stats.unread_records,
            physical_records: Some(stats.physical_records),
            unknown_suffix: stats.unknown_suffix,
            diagnostics: state.diagnostics,
            references: state.references,
            complete: state.complete && stats.complete,
        })
    }
}

struct ParseState<'a> {
    context: &'a ParseContext,
    session: Option<SessionMetadata>,
    version: Option<u64>,
    saw_object: bool,
    previous_legacy_id: Option<String>,
    diagnostics: Vec<Diagnostic>,
    references: Vec<Reference>,
    event_references: Vec<Reference>,
    reference_keys: HashSet<(String, String)>,
    reference_bytes: usize,
    reference_limit_reported: bool,
    local_output_limit_reported: bool,
    complete: bool,
}

impl<'a> ParseState<'a> {
    fn new(context: &'a ParseContext) -> Self {
        Self {
            context,
            session: None,
            version: None,
            saw_object: false,
            previous_legacy_id: None,
            diagnostics: Vec::new(),
            references: Vec::new(),
            event_references: Vec::new(),
            reference_keys: HashSet::new(),
            reference_bytes: 0,
            reference_limit_reported: false,
            local_output_limit_reported: false,
            complete: true,
        }
    }

    fn issue(&mut self, code: &str, ordinal: Option<u64>) {
        common::push_diagnostic(
            &mut self.diagnostics,
            Diagnostic {
                omitted_warnings: Vec::new(),
                code: code.into(),
                path: Some(self.context.relative_path.clone()),
                ordinal,
                detail: (code == "pi-unsupported-version")
                    .then_some(self.version)
                    .flatten()
                    .filter(|v| *v > CURRENT_VERSION)
                    .map(|v| v.to_string()),
            },
        );
    }

    fn header(&mut self, value: &Value, ordinal: u64) {
        if self.saw_object || self.session.is_some() {
            self.issue("pi-unexpected-header", Some(ordinal));
            self.complete = false;
            return;
        }
        let Some(native_id) = string(value, "id") else {
            self.issue("pi-invalid-header", Some(ordinal));
            self.complete = false;
            return;
        };
        self.version = header_version(value);
        if !matches!(self.version, Some(1..=CURRENT_VERSION)) {
            self.issue("pi-unsupported-version", Some(ordinal));
            self.complete = false;
        } else if self.version == Some(1) {
            self.issue("pi-legacy-derived-identity", Some(ordinal));
        }
        let created_at = value.get("timestamp").and_then(common::timestamp);
        self.session = Some(SessionMetadata {
            native_id: native_id.into(),
            project_path: string(value, "cwd").map(str::to_owned),
            title: None,
            created_at,
            updated_at: created_at,
            origin: "unknown".into(),
            // The session format version is not the installed harness version.
            harness_version: None,
            // Pi's parentSession is a path, not a native session ID.
            parent_session_id: None,
            additional_project_paths: Vec::new(),
            reported_step_count: None,
            active_head: None,
            subagent_heads: Default::default(),
            forked_from_session_id: None,
            model: None,
        });
        self.reference("lineage", string(value, "parentSession"), ordinal);
    }

    fn event(&mut self, payload: Value, ordinal: u64) -> NativeEvent {
        let kind = string(&payload, "type").unwrap_or("unknown").to_owned();
        if kind == "session" {
            self.header(&payload, ordinal);
        }
        self.saw_object = true;

        let mut event =
            native_event(payload, ordinal, self.version, self.previous_legacy_id.as_deref());
        if kind != "session" && self.version == Some(1) {
            self.previous_legacy_id.clone_from(&event.native_id);
        } else if kind != "session"
            && matches!(self.version, Some(2..=CURRENT_VERSION))
            && (event.native_id.is_none()
                || !event.payload.get("parentId").is_some_and(|p| p.is_null() || p.is_string()))
        {
            self.issue("pi-invalid-entry-identity", Some(ordinal));
            self.complete = false;
        }
        let payload = &event.payload;
        let message = (kind == "message").then(|| payload.get("message")).flatten();
        if let Some(message) = message {
            match string(message, "role") {
                Some("bashExecution") => {
                    self.reference("tool-output", string(message, "fullOutputPath"), ordinal)
                }
                Some("toolResult") => self.reference(
                    "tool-output",
                    message.get("details").and_then(|d| string(d, "fullOutputPath")),
                    ordinal,
                ),
                None => {
                    self.issue("pi-malformed-message", Some(ordinal));
                    self.complete = false;
                }
                _ => {}
            }
        } else if kind == "message" {
            self.issue("pi-malformed-message", Some(ordinal));
            self.complete = false;
        }
        if let Some(session) = &mut self.session {
            session.updated_at = session.updated_at.into_iter().chain(event.timestamp).max();
            if kind == "session_info" {
                // The latest entry also owns clearing the title; falling back
                // to an older nonempty name would resurrect a removed name.
                session.title = payload
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned);
            }
            if kind == "model_change" {
                if let Some(model) = string(payload, "modelId") {
                    session.model = Some(model.into());
                }
            } else if event.role.as_deref() == Some("assistant") {
                if let Some(model) = message.and_then(|m| string(m, "model")) {
                    session.model = Some(model.into());
                }
            }
        }
        event.references = std::mem::take(&mut self.event_references);
        event
    }
}

pub(crate) fn native_event(
    payload: Value,
    ordinal: u64,
    version: Option<u64>,
    previous_legacy_id: Option<&str>,
) -> NativeEvent {
    let kind = string(&payload, "type").unwrap_or("unknown").to_owned();
    let mut native_id = string(&payload, "id").map(str::to_owned);
    let mut parent_id = string(&payload, "parentId").map(str::to_owned);
    if kind != "session" && version == Some(1) {
        // Ordinals are stable within a retained source revision; never mint
        // random IDs or overwrite the legacy payload to emulate a migration.
        native_id = Some(legacy_id(&payload, ordinal));
        parent_id = previous_legacy_id.map(str::to_owned);
    }
    let message = if kind == "message" { payload.get("message") } else { None };
    let role = message
        .and_then(|m| string(m, "role"))
        .map(|role| if role == "hookMessage" { "custom" } else { role }.to_owned())
        .or_else(|| (kind == "custom_message").then(|| "custom".into()));
    let timestamp = payload
        .get("timestamp")
        .and_then(common::timestamp)
        .or_else(|| message.and_then(|m| m.get("timestamp")).and_then(common::timestamp));
    let text = event_text(&kind, &payload, message);
    NativeEvent {
        references: Vec::new(),
        ordinal,
        native_id,
        parent_id,
        kind,
        role,
        timestamp,
        text,
        payload,
    }
}

fn string<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str().filter(|value| !value.is_empty())
}

fn event_text(kind: &str, payload: &Value, message: Option<&Value>) -> String {
    if let Some(message) = message {
        if string(message, "role") == Some("bashExecution") {
            return [string(message, "command"), string(message, "output")]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("\n");
        }
        return message.get("content").map(content_text).unwrap_or_default();
    }
    match kind {
        "custom_message" => payload.get("content").map(common::text).unwrap_or_default(),
        "context_edit" => payload
            .get("replacement")
            .and_then(|replacement| replacement.get("content"))
            .map(content_text)
            .unwrap_or_default(),
        "compaction" | "branch_summary" => string(payload, "summary").unwrap_or_default().into(),
        "label" => string(payload, "label").unwrap_or_default().into(),
        "session_info" => string(payload, "name").unwrap_or_default().into(),
        _ => String::new(),
    }
}

fn content_text(content: &Value) -> String {
    let Some(blocks) = content.as_array() else {
        return common::text(content);
    };
    blocks
        .iter()
        .map(|block| {
            if string(block, "type") != Some("toolCall") {
                return common::text(block);
            }
            // Tool arguments belong to the recorded conversation. They are
            // searchable data, never permission to open the mentioned paths.
            let name = string(block, "name").unwrap_or_default();
            block.get("arguments").map_or_else(|| name.into(), |args| format!("{name}\n{args}"))
        })
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn artifact_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .ok()
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| path.file_name().map(Path::new))
        .unwrap_or(path)
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

pub(crate) fn header_version(value: &Value) -> Option<u64> {
    string(value, "id")?;
    match value.get("version") {
        None => Some(1),
        Some(version) => version.as_u64(),
    }
}

pub(crate) fn legacy_id(value: &Value, ordinal: u64) -> String {
    string(value, "id").map(str::to_owned).unwrap_or_else(|| format!("legacy:{ordinal}"))
}

pub(crate) fn parts(event: &NativeEvent) -> Vec<RecordPart> {
    let payload = &event.payload;
    if event.kind == "message" && event.role.as_deref() == Some("bashExecution") {
        let message = &payload["message"];
        return [("command", PartKind::CallInput), ("output", PartKind::CallResult)]
            .into_iter()
            .filter_map(|(field, kind)| Some(RecordPart::new(kind, string(message, field)?.into())))
            .collect();
    }
    let kind = match event.role.as_deref() {
        Some("toolResult") => PartKind::CallResult,
        _ => PartKind::Text,
    };
    let content = match event.kind.as_str() {
        "message" => payload.pointer("/message/content"),
        "context_edit" => payload.pointer("/replacement/content"),
        "custom_message" => payload.get("content"),
        _ => None,
    };
    content.map_or_else(|| parts::single(kind, &event.text), |c| parts::content(c, kind))
}

pub(crate) fn boundary(
    kind: &str,
    payload: &Value,
) -> Option<crate::read_model::StructuralBoundary> {
    use crate::read_model::{BoundaryKind, StructuralBoundary};
    match kind {
        "compaction" => Some(StructuralBoundary {
            kind: BoundaryKind::Compaction,
            tokens_before: payload["tokensBefore"].as_u64(),
        }),
        "context_edit" => {
            Some(StructuralBoundary { kind: BoundaryKind::ContextEdit, tokens_before: None })
        }
        _ => None,
    }
}

/// Convert this tool's per-response usage to the reader's four disjoint units.
pub(crate) fn usage(v: &Value) -> (Option<crate::read_model::usage::Tokens>, Option<i64>) {
    (
        crate::read_model::usage::fields(v, ["input", "cacheWrite", "cacheRead", "output"]),
        v["reasoningTokens"].as_i64().or(v["reasoning_tokens"].as_i64()),
    )
}
