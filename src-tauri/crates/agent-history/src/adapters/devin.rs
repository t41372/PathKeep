//! Responsibilities: identify Devin Local members and interpret their retained session metadata.
//! Not responsible for opening the shared database or importing editor and cloud replay caches.

mod nodes;
use super::{Adapter, common, identity::ConversationKey, interpretation, sqlite_transcript};
use crate::{
    Artifact, ArtifactKind, Diagnostic, Harness, NativeEvent, ParseContext, ParseReport, Result,
    SessionMetadata, SourceRoot,
};
pub use nodes::NodeColumns;
pub(crate) use nodes::{classify, parts};
use std::io::{BufRead, ErrorKind};

/// Local CLI and desktop sessions share a single native database.
pub struct Devin;
pub(crate) const STORE: &str = "sessions.db";
const PREFIX: &str = "sessions.db#";
pub(crate) const UNKNOWN_SCHEMA: &str = "devin-unsupported-unknown-schema";
pub(crate) const ROLLBACK_JOURNAL: &str = "devin-unsupported-rollback-journal";
pub(crate) const LINEAR_MESSAGES: &str = "devin-unsupported-linear-messages";
pub(crate) const FOLDER_STORE: &str = "devin-unsupported-folder-store";
const TRANSCRIPT: sqlite_transcript::SqliteTranscript =
    sqlite_transcript::SqliteTranscript { table: "message_nodes", column: None };
pub(crate) fn member_path(id: &str) -> String {
    format!("{PREFIX}{}", url::form_urlencoded::byte_serialize(id.as_bytes()).collect::<String>())
}
pub(crate) fn is_member(path: &str) -> bool {
    path.starts_with(PREFIX)
}
pub(crate) fn node_key(session: &str, id: i64) -> String {
    format!("{session}#{id}")
}

impl Adapter for Devin {
    fn harness(&self) -> Harness {
        Harness::Devin
    }
    fn shared_store(&self, artifact: &Artifact) -> Option<super::SharedStore> {
        (artifact.kind == ArtifactKind::Sqlite && artifact.relative_path == STORE)
            .then_some(super::SharedStore::DevinLocal)
    }
    fn member_store_path(&self, path: &str) -> Option<&'static str> {
        is_member(path).then_some(STORE)
    }
    fn retention(&self, _: &Artifact) -> &'static str {
        "document"
    }
    fn needs_first_line_end(&self) -> bool {
        false
    }
    fn sqlite_transcript(&self, path: &str) -> Option<sqlite_transcript::SqliteTranscript> {
        is_member(path).then_some(TRANSCRIPT)
    }
    fn conversation_key(
        &self,
        session: &SessionMetadata,
        _: &str,
        _: &str,
        _: &str,
        _: &serde_json::Value,
    ) -> ConversationKey {
        let mut key = ConversationKey::new(
            session.native_id.clone(),
            session.created_at.map(|t| t.to_string()).unwrap_or_default(),
        );
        key.relation.additional_project_paths.clone_from(&session.additional_project_paths);
        key.relation.subagent_heads.clone_from(&session.subagent_heads);
        key
    }
    fn discover(
        &self,
        source: &SourceRoot,
        emit: &mut dyn FnMut(Artifact) -> Result<()>,
        issues: &mut Vec<Diagnostic>,
    ) -> Result<()> {
        self.discover_cancellable(&Default::default(), source, emit, issues)
    }
    fn discover_cancellable(
        &self,
        discovery: &crate::capture::Discovery,
        source: &SourceRoot,
        emit: &mut dyn FnMut(Artifact) -> Result<()>,
        issues: &mut Vec<Diagnostic>,
    ) -> Result<()> {
        discovery.check()?;
        let path = source.root.join(STORE);
        if discovery.metadata(&source.root.join("sessions")).is_ok_and(|m| m.is_dir()) {
            issues.push(unsupported(FOLDER_STORE, "sessions"));
        }
        match discovery.metadata(&path) {
            Ok(m) if m.is_file() => emit(Artifact {
                path,
                relative_path: STORE.into(),
                kind: ArtifactKind::Sqlite,
                project_hint: None,
                generation: None,
                current: true,
            }),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            _ => {
                issues.push(Diagnostic {
                    omitted_warnings: Vec::new(),
                    code: "source_capture_unavailable".into(),
                    path: Some(STORE.into()),
                    ordinal: None,
                    detail: None,
                });
                Ok(())
            }
        }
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
        observe: &mut dyn FnMut(interpretation::RecordInterpretation) -> Result<()>,
    ) -> Result<ParseReport> {
        let mut session = SessionMetadata::default();
        let mut report = ParseReport::default();
        let mut classifier = interpretation::Classifier::default();
        let mut refs = std::collections::HashSet::new();
        let mut side_issues = Vec::new();
        let driver = TRANSCRIPT;
        let framed = driver.records(
            input,
            context,
            |row| {
                let text = |k| row.value(k).and_then(|v| v.as_str().map(str::to_owned));
                let integer = |k| row.value(k).and_then(|v| v["value"].as_i64());
                match row.table {
                    "sessions" => {
                        session.native_id = text("id").unwrap_or_default();
                        session.created_at =
                            integer("created_at").and_then(|v| v.checked_mul(1000));
                        session.updated_at =
                            integer("last_activity_at").and_then(|v| v.checked_mul(1000));
                        session.title = text("title");
                        session.project_path = text("working_directory");
                        session.model = text("model").filter(|s| !s.is_empty());
                        session.active_head =
                            integer("main_chain_id").map(|n| node_key(&session.native_id, n));
                        if let Some(raw) = text("workspace_dirs") {
                            match serde_json::from_str(&raw) {
                                Ok(dirs) => session.additional_project_paths = dirs,
                                Err(_) => common::record_issue(
                                    &mut side_issues,
                                    context,
                                    0,
                                    "invalid_workspace_dirs",
                                ),
                            }
                        }
                    }
                    "subagent_heads" => {
                        if let (Some(agent), Some(head)) =
                            (text("agent_id"), integer("chain_node_id"))
                        {
                            session
                                .subagent_heads
                                .insert(agent, node_key(&session.native_id, head));
                        }
                    }
                    _ => {}
                }
                Ok(())
            },
            |loc, value, columns| {
                let layout = NodeColumns::from_columns(columns);
                let event = value.as_ref().map(|v| layout.event(v, loc.ordinal.0));
                classifier.record(
                    loc.clone(),
                    &crate::read_model::RecordContext::Devin(layout),
                    event.as_ref().map(|e| &e.payload),
                    &context.relative_path,
                    &mut |row| {
                        if row.outcome.unread() {
                            report.unread_records += 1;
                            if event.is_some() {
                                common::record_issue(
                                    &mut report.diagnostics,
                                    context,
                                    loc.ordinal.0,
                                    "record-unrecognized",
                                );
                            }
                        }
                        observe(row)
                    },
                )?;
                if let Some(e) = event {
                    for r in &e.references {
                        if refs.len() <= common::REFERENCE_LIMIT && refs.insert(r.target.clone()) {
                            common::push_reference(
                                &mut report.references,
                                r.clone(),
                                &mut report.diagnostics,
                            );
                        }
                    }
                    emit(e)?;
                    report.event_count += 1;
                }
                Ok(())
            },
        )?;
        for issue in side_issues.into_iter().chain(framed.diagnostics) {
            common::push_diagnostic(&mut report.diagnostics, issue);
        }
        report.physical_records = Some(framed.records);
        report.unknown_suffix = framed.unknown_suffix;
        if !session.native_id.is_empty()
            && member_path(&session.native_id) == context.relative_path
            && session.created_at.is_some()
        {
            report.session = Some(session);
        } else {
            common::record_issue(
                &mut report.diagnostics,
                context,
                0,
                "session_metadata_unavailable",
            );
        }
        report.complete = report.diagnostics.is_empty()
            && report.unknown_suffix.is_none()
            && report.unread_records == 0;
        Ok(report)
    }
}

pub(crate) fn unsupported(code: &str, path: &str) -> Diagnostic {
    Diagnostic {
        omitted_warnings: Vec::new(),
        code: code.into(),
        path: Some(path.into()),
        ordinal: None,
        detail: None,
    }
}
