//! Responsibilities: identify Codex attachment occurrences while deduplicating target work.
//! Not responsible for: opening paths or declaring missing attachments to be unread records.
use super::{ParseState, common};
use crate::{Diagnostic, Reference};
use serde_json::Value;

impl ParseState<'_> {
    pub(super) fn media(&mut self, value: &Value, ordinal: u64) {
        let ui_input =
            value["type"] == "event_msg" && value["payload"]["item"]["type"] == "UserMessage";
        crate::adapters::media::codex(value, |part, _, _| match part["type"].as_str() {
            Some("local_image" | "local_audio") if ui_input => {
                if let Some(path) = part["path"].as_str() {
                    self.native_input_path(path);
                }
            }
            Some("local_image" | "local_audio") => self.local_reference(part, "path"),
            Some("input_image" | "image" | "input_audio" | "audio") => {
                self.remote_media(part, ordinal);
            }
            Some("inputImage" | "inputAudio") => {
                if let Some(url) = part["imageUrl"].as_str().or(part["audioUrl"].as_str()) {
                    self.remote_url(url, ordinal);
                }
            }
            _ => {}
        });
    }

    /// These occurrences are still present on the native event. Only the
    /// unfulfilled ones enter the capture report and its occurrence index.
    pub(super) fn native_input_path(&mut self, path: &str) {
        if self.native_events && path.len() <= common::REFERENCE_TARGET_BYTES {
            self.event_references.push(Reference {
                kind: "attachment".into(),
                target: path.into(),
                end_byte_offset: None,
                end_ordinal_exclusive: None,
            });
        }
    }

    pub(super) fn remote_media(&mut self, part: &Value, ordinal: u64) {
        if let Some(id) = part["file_id"].as_str() {
            self.reference("remote", id, None, None);
            self.remote_notice(ordinal);
        }
        for key in ["image_url", "audio_url"] {
            if let Some(url) = part[key].as_str() {
                self.remote_url(url, ordinal);
            }
        }
    }

    pub(super) fn remote_url(&mut self, url: &str, ordinal: u64) {
        if !url.starts_with("data:") {
            self.reference("remote", url, None, None);
            self.remote_notice(ordinal);
        }
    }

    pub(super) fn remote_notice(&mut self, ordinal: u64) {
        common::push_diagnostic(
            &mut self.issues,
            Diagnostic {
                omitted_warnings: Vec::new(),
                code: "codex-remote-attachment-unavailable".into(),
                path: None,
                ordinal: Some(ordinal),
                detail: Some("remote".into()),
            },
        );
    }

    pub(super) fn local_reference(&mut self, value: &Value, key: &str) {
        if let Some(path) = value[key].as_str() {
            self.reference("attachment", path, None, None);
        }
    }

    pub(super) fn reference(
        &mut self,
        kind: &str,
        target: &str,
        end_byte_offset: Option<u64>,
        end_ordinal_exclusive: Option<u64>,
    ) {
        if target.len() > common::REFERENCE_TARGET_BYTES {
            self.issue("codex-reference-budget", None);
            return;
        }
        if kind != "lineage" {
            self.event_references.push(Reference {
                kind: kind.into(),
                target: target.into(),
                end_byte_offset,
                end_ordinal_exclusive,
            });
        }
        let identity = (kind.to_owned(), target.to_owned());
        if self.seen_references.contains(&identity) {
            return;
        }
        if common::push_reference(
            &mut self.references,
            Reference {
                kind: kind.into(),
                target: target.into(),
                end_byte_offset,
                end_ordinal_exclusive,
            },
            &mut self.issues,
        ) {
            self.seen_references.insert(identity);
        } else {
            self.complete = false;
        }
    }
}
