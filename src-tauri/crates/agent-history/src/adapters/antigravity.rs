//! Responsibilities: interpret UUID-owned conversation evidence for the App, IDE and CLI.
//! Not responsible for: live database reads, key recovery or rendering the user interface.

pub(crate) mod catalogue;
mod discovery;
mod proto;
mod steps;
mod tool_value;

use super::{Adapter, common, identity::ConversationKey, sqlite_transcript};
use crate::{
    Artifact, Diagnostic, Harness, NativeEvent, ParseContext, ParseReport, Reference, Result,
    SessionMetadata, SourceRoot,
};
pub(crate) use discovery::{body, origin, owns_attachment};
use prost::Message;
use serde_json::Value;
use std::io::BufRead;
pub(crate) use steps::from_cell;

/// One adapter preserves native cascade identity across all three producer variants.
pub struct Antigravity;

fn nonempty(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

impl Adapter for Antigravity {
    fn harness(&self) -> Harness {
        Harness::Antigravity
    }
    fn needs_first_line_end(&self) -> bool {
        false
    }
    fn current_source_only(&self) -> bool {
        true
    }
    fn generation_group(&self, path: &str) -> Option<String> {
        body(path).map(|(id, _)| id.into())
    }
    fn sqlite_transcript(&self, path: &str) -> Option<sqlite_transcript::SqliteTranscript> {
        (body(path)?.1 == "db").then_some(sqlite_transcript::SqliteTranscript {
            table: "steps",
            column: Some("step_payload"),
        })
    }
    fn conversation_key(
        &self,
        session: &SessionMetadata,
        _source: &str,
        path: &str,
        _digest: &str,
        _first: &Value,
    ) -> ConversationKey {
        let mut key = ConversationKey::new(session.native_id.clone(), String::new());
        key.generation = match body(path) {
            Some((_, "db")) if path.starts_with("conversations/") => 3,
            Some((_, "db")) => 2,
            Some((_, "pb")) if session.origin == "ide" => 1,
            _ => 0,
        };
        key.relation.additional_project_paths.clone_from(&session.additional_project_paths);
        key.relation.reported_step_count = session.reported_step_count;
        key.relation.parent_native_id = session.parent_session_id.clone();
        key.relation.forked_from_native_id = session.forked_from_session_id.clone();
        key
    }
    fn retention(&self, _artifact: &Artifact) -> &'static str {
        "document"
    }
    fn discover(
        &self,
        root: &SourceRoot,
        emit: &mut dyn FnMut(Artifact) -> Result<()>,
        issues: &mut Vec<Diagnostic>,
    ) -> Result<()> {
        self.discover_cancellable(&Default::default(), root, emit, issues)
    }
    fn discover_cancellable(
        &self,
        cancel: &crate::capture::Discovery,
        root: &SourceRoot,
        emit: &mut dyn FnMut(Artifact) -> Result<()>,
        issues: &mut Vec<Diagnostic>,
    ) -> Result<()> {
        discovery::discover(cancel, root, emit, issues)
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
        observe: &mut dyn FnMut(super::interpretation::RecordInterpretation) -> Result<()>,
    ) -> Result<ParseReport> {
        use crate::read_model::RecordContext;
        let mut report = ParseReport::default();
        let Some((id, ext)) = body(&context.relative_path) else {
            file_issue(&mut report, context, "invalid_cascade_path");
            return Ok(report);
        };
        let mut session = SessionMetadata { native_id: id.into(), ..Default::default() };
        if ext == "pb" {
            return Ok(encrypted_report(session, &context.relative_path));
        }

        let mut classifier = super::interpretation::Classifier::default();
        let mut seen_refs = std::collections::HashSet::new();
        let mut valid_identity = true;
        let mut identity_recorded = false;
        let mut side_issues = Vec::new();
        let mut first_time: Option<i64> = None;
        let mut last_time: Option<i64> = None;
        let mut model = None;
        let spec = self.sqlite_transcript(&context.relative_path).expect("recognized database");
        let framed = spec.records(
            input,
            context,
            |row| {
                match row.table {
                    "trajectory_meta" => {
                        identity_recorded = true;
                        valid_identity &= row
                            .value("cascade_id")
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .as_deref()
                            == Some(id);
                        if row.value("source").is_some_and(|v| v["value"] == 17) {
                            session.origin = "cli".into();
                        }
                    }
                    "trajectory_metadata_blob" => {
                        match row
                            .blob("data")
                            .and_then(|b| proto::TrajectoryMetadata::decode(b.as_slice()).ok())
                        {
                            Some(metadata) => catalogue::trajectory(&mut session, metadata),
                            None => common::push_diagnostic(
                                &mut side_issues,
                                issue(&context.relative_path, "invalid_trajectory_metadata"),
                            ),
                        }
                    }
                    "parent_references" => {
                        match row
                            .blob("data")
                            .and_then(|b| proto::TrajectoryReference::decode(b.as_slice()).ok())
                        {
                            Some(reference)
                                if discovery::uuid(&reference.conversation)
                                    && reference.conversation != id =>
                            {
                                match reference.kind {
                                    2 => {
                                        session.forked_from_session_id =
                                            Some(reference.conversation)
                                    }
                                    6 => session.parent_session_id = Some(reference.conversation),
                                    _ => {}
                                }
                            }
                            None => common::push_diagnostic(
                                &mut side_issues,
                                issue(&context.relative_path, "invalid_trajectory_reference"),
                            ),
                            _ => {}
                        }
                    }
                    _ => {}
                }
                Ok(())
            },
            |locator, cell, _| {
                let ordinal = locator.ordinal.0;
                let event = cell.as_ref().map(|v| from_cell(v, ordinal));
                classifier.record(
                    locator,
                    &RecordContext::Antigravity,
                    event.as_ref().map(|e| &e.payload),
                    &context.relative_path,
                    observe,
                )?;
                let Some(event) = event else {
                    report.unread_records += 1;
                    return Ok(());
                };
                if event.kind.starts_with("unknown_") {
                    report.unread_records += 1;
                    common::record_issue(
                        &mut report.diagnostics,
                        context,
                        ordinal,
                        "record-unrecognized",
                    );
                }
                if let Some(t) = event.timestamp {
                    first_time = Some(first_time.map_or(t, |old| old.min(t)));
                    last_time = Some(last_time.map_or(t, |old| old.max(t)));
                }
                if let Some(name) = event.payload["message"]["model"].as_str() {
                    model = Some(name.to_owned());
                }
                for reference in &event.references {
                    if seen_refs.len() <= common::REFERENCE_LIMIT
                        && seen_refs.insert((reference.kind.clone(), reference.target.clone()))
                    {
                        common::push_reference(
                            &mut report.references,
                            reference.clone(),
                            &mut report.diagnostics,
                        );
                    }
                }
                emit(event)?;
                report.event_count += 1;
                Ok(())
            },
        )?;
        for issue in side_issues.into_iter().chain(framed.diagnostics) {
            common::push_diagnostic(&mut report.diagnostics, issue);
        }
        report.physical_records = Some(framed.records);
        report.unknown_suffix = framed.unknown_suffix;
        report.complete = report.diagnostics.is_empty() && report.unread_records == 0;
        if identity_recorded && valid_identity {
            session.created_at = session.created_at.or(first_time);
            session.updated_at = last_time;
            session.model = model;
            report.session = Some(session);
        } else {
            file_issue(
                &mut report,
                context,
                if identity_recorded { "cascade_id_mismatch" } else { "cascade_id_missing" },
            );
        }
        Ok(report)
    }
}

pub(crate) fn issue(path: &str, code: &str) -> Diagnostic {
    Diagnostic {
        omitted_warnings: Vec::new(),
        code: code.into(),
        path: Some(path.into()),
        ordinal: None,
        detail: None,
    }
}

fn file_issue(report: &mut ParseReport, context: &ParseContext, code: &str) {
    report.complete = false;
    common::push_diagnostic(&mut report.diagnostics, issue(&context.relative_path, code));
}

pub(crate) fn encrypted_report(metadata: SessionMetadata, path: &str) -> ParseReport {
    ParseReport {
        session: Some(metadata),
        complete: false,
        diagnostics: vec![issue(path, Diagnostic::TOOL_ENCRYPTED_BODY)],
        ..Default::default()
    }
}
