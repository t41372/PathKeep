//! Responsibilities: identify producer roots, cascade bodies and all files in their owned directories.
//! Not responsible for: following symlinks, decoding files or granting access to a reference.

use super::*;
use crate::ArtifactKind;
use std::path::Path;

pub(crate) fn uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

pub(crate) fn body(path: &str) -> Option<(&str, &str)> {
    let (dir, file) = path.split_once('/')?;
    let (id, extension) = file.rsplit_once('.')?;
    (matches!(dir, "conversations" | "conversations_precompact")
        && uuid(id)
        && matches!(extension, "db" | "pb"))
    .then_some((id, extension))
}

fn kind(path: &str) -> Option<ArtifactKind> {
    if body(path).is_some() {
        return Some(ArtifactKind::Transcript);
    }
    if path == "conversation_summaries.db" {
        return Some(ArtifactKind::Sqlite);
    }
    if matches!(path, "agyhub_summaries_proto.pb" | "jetbox_summaries_proto.pb")
        || path
            .strip_prefix("annotations/")
            .and_then(|p| p.strip_suffix(".pbtxt"))
            .is_some_and(uuid)
    {
        return Some(ArtifactKind::Metadata);
    }
    let mut dirs = path.splitn(3, '/');
    let tree = dirs.next()?;
    let id = dirs.next()?;
    let rest = dirs.next()?;
    if !uuid(id) {
        return None;
    }
    match tree {
        "browser_recordings" => Some(ArtifactKind::Attachment),
        "brain"
            if rest.starts_with(".system_generated/messages/")
                || rest.starts_with(".system_generated/swarm/")
                || rest.starts_with(".system_generated/subagents/")
                || rest.ends_with(".jsonl")
                || rest.ends_with(".metadata.json") =>
        {
            Some(ArtifactKind::Metadata)
        }
        "brain" => Some(ArtifactKind::Attachment),
        _ => None,
    }
}

pub(crate) fn owns_attachment(path: &Path) -> bool {
    let portable = path.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
    (portable.starts_with("brain/") || portable.starts_with("browser_recordings/"))
        && !portable.split('/').any(|p| p.eq_ignore_ascii_case(".git") || p == "..")
        && kind(&portable).is_some()
}

pub(super) fn discover(
    cancel: &crate::capture::Discovery,
    root: &SourceRoot,
    emit: &mut dyn FnMut(Artifact) -> Result<()>,
    issues: &mut Vec<Diagnostic>,
) -> Result<()> {
    let relative = |path: &Path| {
        path.strip_prefix(&root.root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/")
    };
    common::walk_selected(
        cancel,
        &root.root,
        &|path, dir| {
            let p = relative(path);
            if !dir {
                return kind(&p).is_some();
            }
            let mut parts = p.split('/');
            match (parts.next(), parts.next()) {
                (Some(""), None) => true,
                (
                    Some(
                        "brain"
                        | "browser_recordings"
                        | "annotations"
                        | "conversations"
                        | "conversations_precompact",
                    ),
                    None,
                ) => true,
                (Some("brain" | "browser_recordings"), Some(id)) => uuid(id),
                _ => false,
            }
        },
        &mut |path| {
            let relative_path = relative(&path);
            if let Some(kind) = kind(&relative_path) {
                emit(Artifact {
                    path,
                    relative_path,
                    kind,
                    current: true,
                    generation: None,
                    project_hint: None,
                })?;
            }
            Ok(())
        },
        issues,
    )
}

pub(crate) fn origin(root: &str) -> &'static str {
    match Path::new(root).file_name().and_then(|f| f.to_str()) {
        Some("antigravity") => "app",
        Some("antigravity-cli") => "cli",
        Some("antigravity-backup" | "antigravity-ide") => "ide",
        _ => "unknown",
    }
}
