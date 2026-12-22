//! Separate evidence that could not be saved from limitations of an interpretation.
//! Native diagnostic samples remain available even when a run succeeds.
use crate::{Archive, Diagnostic, Harness, Result, adapters::devin};
use serde::Serialize;

impl Diagnostic {
    pub(crate) const UNSUPPORTED_FORMAT: &'static str = "unsupported-format";

    pub(super) const BATCH_CODES: [&str; 3] =
        ["provenance_byte_limit", "record-unrecognized", "record-invalid"];

    pub(super) fn tolerated_in_batch(&self) -> bool {
        Self::BATCH_CODES.contains(&self.code.as_str())
    }

    pub(crate) fn save_warning(&self) -> bool {
        match self.code.as_str() {
            // The selected scope or part of its enumeration was inaccessible.
            "root-missing"
            | "root-unreadable"
            | "root-changed"
            | "root_unreadable"
            | "root_changed"
            | "destination-unavailable"
            | "source_discovery_failed"
            | "source_capture_unavailable"
            | "source_unavailable"
            | "source_not_directory"
            | "source-directory-unreadable"
            | "source-entry-unreadable"
            | "codex-source-layout-unrecognized"
            | "codex-source-enumeration-failed"
            | "codex-source-not-directory"
            | "codex-source-unavailable"
            | devin::ROLLBACK_JOURNAL
            | devin::LINEAR_MESSAGES
            | devin::UNKNOWN_SCHEMA
            | devin::FOLDER_STORE
            | "invalid_session_id"
            | "deepseek-session-root-unreadable"
            | "deepseek-attachment-root-unreadable"
            | "deepseek-directory-unreadable"
            | "deepseek-directory-entry-unreadable"
            | "deepseek-session-root-invalid"
            | "deepseek-attachment-root-invalid"
            | "deepseek-directory-not-regular"
            | "source_depth_limit"
            | "deepseek-directory-depth-exceeded"
            | "non_utf8_path"
            | "source_path_unrepresentable"
            | "codex-source-path-unrepresentable"
            | "claude-non-utf8-path"
            | "source-path-outside-root"
            | "claude-source-layout-unrecognized"
            // Conversations the Claude app keeps in a folder PathKeep doesn't read.
            | "claude-unknown-store"
            | "task_layout_unrecognized"
            | "task_transcript_unavailable"
            // Not the git codes: a project's repository facts are extra, the conversation is
            // saved without them, and an unreadable .git is met again in every backup.
            | "sqlite_hidden_rowid_unavailable"
            | "lineage_missing"
            | "lineage_authority_unavailable"
            | "pi-local-output-limit"
            | "capture_warnings_omitted" => true,
            "attachment_not_retained" => {
                matches!(self.detail.as_deref(), Some("authority_unavailable" | "damaged"))
            }
            _ => false,
        }
    }

    pub(super) fn missing_attachment(&self) -> bool {
        self.code == "attachment_not_retained" && self.detail.as_deref() == Some("missing")
    }

    pub(crate) fn group_detail(&self) -> Option<&str> {
        self.detail.as_deref().filter(|detail| {
            self.code == "attachment_not_retained"
                || (self.code == "source_capture_unavailable" && *detail == "damaged")
        })
    }

    pub(crate) fn count_omitted_warning(&mut self, code: &str, detail: Option<&str>, count: u64) {
        if let Some(group) = self
            .omitted_warnings
            .iter_mut()
            .find(|g| g.code == code && g.detail.as_deref() == detail)
        {
            group.count += count;
        } else {
            self.omitted_warnings.push(crate::WarningReason {
                code: code.into(),
                detail: detail.map(str::to_owned),
                count,
            });
        }
    }

    pub(crate) fn omission(&self) -> bool {
        matches!(self.code.as_str(), "diagnostics_omitted" | "capture_warnings_omitted")
    }

    /// Only a parser that recognized a numeric, newer *format* sets this detail.
    pub(crate) fn future_version(&self) -> Option<&str> {
        matches!(self.code.as_str(), "pi-unsupported-version" | "deepseek-format-limited")
            .then_some(self.detail.as_deref())
            .flatten()
            .filter(|v| v.parse::<u64>().is_ok())
    }
}

/// A sampled save failure, with the selected source when capture reached it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveWarning {
    #[serde(flatten)]
    pub diagnostic: Diagnostic,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<Harness>,
}

#[derive(Clone, Debug, Serialize)]
struct WarningGroup {
    tool: Option<Harness>,
    #[serde(flatten)]
    reason: crate::WarningReason,
}

/// Run-level counts separate failures to retain evidence from notes about its use.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureOutcome {
    pub warning_count: u64,
    warning_groups: Vec<WarningGroup>,
    pub note_count: u64,
    pub new_note_count: u64,
    pub warnings: Vec<SaveWarning>,
    pub deferred_count: u64,
    pub deferred: Vec<DeferredItem>,
}

/// The reference subject stays redacted even if its native target is an absolute path.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeferredItem {
    pub code: &'static str,
    pub subject: &'static str,
    pub path: Option<String>,
    pub root_id: String,
    pub tool: Harness,
    pub earlier_copy_kept: bool,
}

impl CaptureOutcome {
    pub(super) fn defer(&mut self, item: DeferredItem) {
        self.deferred_count += 1;
        if self.deferred.len() < crate::adapters::common::DIAGNOSTIC_SAMPLES {
            self.deferred.push(item);
        }
    }

    pub(super) fn warning(&mut self, issue: &Diagnostic, scope: Option<(&str, Harness)>) {
        let count = if issue.omission() {
            issue.detail.as_deref().and_then(|n| n.parse().ok()).unwrap_or(1)
        } else {
            1
        };
        self.warning_count = self.warning_count.saturating_add(count);
        let tool = scope.map(|(_, tool)| tool);
        if issue.omission() {
            for group in &issue.omitted_warnings {
                self.add_group(tool, &group.code, group.detail.as_deref(), group.count);
            }
        } else {
            self.add_group(tool, &issue.code, issue.group_detail(), 1);
        }
        if self.warnings.len() < crate::adapters::common::DIAGNOSTIC_SAMPLES {
            self.warnings.push(SaveWarning {
                diagnostic: issue.clone(),
                root_id: scope.map(|(id, _)| id.to_owned()),
                tool: scope.map(|(_, tool)| tool),
            });
        }
    }

    fn add_group(&mut self, tool: Option<Harness>, code: &str, detail: Option<&str>, count: u64) {
        if let Some(group) = self.warning_groups.iter_mut().find(|g| {
            g.tool == tool && g.reason.code == code && g.reason.detail.as_deref() == detail
        }) {
            group.reason.count += count;
        } else {
            self.warning_groups.push(WarningGroup {
                tool,
                reason: crate::WarningReason {
                    code: code.into(),
                    detail: detail.map(str::to_owned),
                    count,
                },
            });
        }
    }

    pub(super) fn observe(
        &mut self,
        archive: &Archive,
        run: i64,
        root: &str,
        tool: Harness,
        file: Option<&str>,
        issues: &[Diagnostic],
    ) -> Result<()> {
        let mut notes = Vec::new();
        for issue in issues {
            if issue.save_warning() {
                self.warning(issue, Some((root, tool)));
            } else if !issue.omission() {
                notes.push(issue.clone());
            }
        }
        if !notes.is_empty() {
            let (seen, fresh) = archive.record_capture_notes(run, root, tool, file, notes)?;
            self.note_count += seen;
            self.new_note_count += fresh;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct RootOutcome {
    changed_root: bool,
    unreadable: bool,
    unknown: bool,
    pub(super) changing: bool,
}
impl RootOutcome {
    pub fn include(&mut self, issues: &[Diagnostic]) {
        for issue in issues {
            self.changed_root |= issue.code == "root_changed";
            self.unreadable |= issue.save_warning();
            self.unknown |= issue.code.contains("unsupported")
                || matches!(
                    issue.code.as_str(),
                    "deepseek-format-limited"
                        | "session_metadata_unavailable"
                        | "source_decompression_failed"
                );
            self.changing |= matches!(
                issue.code.as_str(),
                "source_changed_during_capture" | "first_record_in_progress" | "incomplete_tail"
            );
        }
    }
    pub fn state(&self) -> &'static str {
        if self.changed_root {
            "root-changed"
        } else if self.unreadable {
            "unreadable"
        } else if self.unknown {
            "unknown-format"
        } else if self.changing {
            "changing"
        } else {
            "available"
        }
    }
}
