//! Responsibilities: enumerate Claude-owned transcript and artifact trees without opening records.
//! Not responsible for collecting arbitrary referenced paths or treating cloud caches as history.

use std::path::{Path, PathBuf};

use crate::{
    Result,
    adapters::{Adapter, common},
    model::*,
};

type ArtifactSink<'a> = &'a mut dyn FnMut(Artifact) -> Result<()>;

pub(super) fn discover(
    cancel: &crate::capture::Discovery,
    source: &SourceRoot,
    emit: ArtifactSink<'_>,
    issues: &mut Vec<Diagnostic>,
) -> Result<()> {
    let root = &source.root;
    let name = root.file_name().and_then(|name| name.to_str()).unwrap_or("");
    match name {
        "projects" => return projects(cancel, root, root, emit, issues).map(|_| ()),
        "claude-code-sessions" => {
            return collect(cancel, root, root, ArtifactKind::Metadata, emit, issues);
        }
        "local-agent-mode-sessions" => return cowork(cancel, root, root, emit, issues),
        "file-history" | "uploads" | "image-cache" | "paste-cache" | "images" => {
            return collect(cancel, root, root, ArtifactKind::Attachment, emit, issues);
        }
        _ => {}
    }
    let mut recognized = false;
    let projects_root = root.join("projects");
    if cancel.metadata(&projects_root).is_ok() {
        recognized = true;
        projects(cancel, root, &projects_root, emit, issues)?;
    }
    for directory in ["file-history", "uploads", "image-cache", "paste-cache", "plans"] {
        let path = root.join(directory);
        if cancel.metadata(&path).is_ok() {
            recognized = true;
            collect(cancel, root, &path, ArtifactKind::Attachment, emit, issues)?;
        }
    }
    for name in ["tasks", "history.jsonl"] {
        let path = root.join(name);
        if cancel.metadata(&path).is_ok() {
            recognized = true;
            collect(cancel, root, &path, ArtifactKind::Metadata, emit, issues)?;
        }
    }
    let metadata = root.join("claude-code-sessions");
    if cancel.metadata(&metadata).is_ok() {
        recognized = true;
        collect(cancel, root, &metadata, ArtifactKind::Metadata, emit, issues)?;
    }
    let local_agent = root.join("local-agent-mode-sessions");
    if cancel.metadata(&local_agent).is_ok() {
        recognized = true;
        cowork(cancel, root, &local_agent, emit, issues)?;
    }
    let default = crate::capture::claude_default_folder(root);
    // The app has added a folder of its own for each kind of conversation it keeps, so a
    // transcript anywhere else in its folder may be a store PathKeep doesn't read yet.
    // Claude Code keeps every conversation in `projects`; its other folders hold copies.
    let unknown = if default == Some(crate::capture::ClaudeFolder::App) {
        transcript_folders(cancel, root, &["claude-code-sessions", "local-agent-mode-sessions"])?
    } else {
        Vec::new()
    };
    for store in &unknown {
        issue(issues, "claude-unknown-store", store);
    }
    if !recognized && unknown.is_empty() && !nothing_yet(cancel, root, default)? {
        issue(issues, "claude-source-layout-unrecognized", root);
    }
    Ok(())
}

/// A default folder that holds nothing to back up yet. A folder named like the app's
/// conversation folders that PathKeep doesn't know may be where a newer app keeps them, so
/// the layout is still reported then, as it is for Claude Code's folder with a transcript in
/// it, or a folder that can't be listed.
fn nothing_yet(
    cancel: &crate::capture::Discovery,
    root: &Path,
    default: Option<crate::capture::ClaudeFolder>,
) -> Result<bool> {
    Ok(match default {
        Some(crate::capture::ClaudeFolder::App) => {
            cancel.reread_dir(root).is_ok_and(|mut entries| {
                entries.all(|entry| {
                    entry.is_ok_and(|entry| {
                        !entry.file_name().to_string_lossy().to_lowercase().ends_with("-sessions")
                    })
                })
            })
        }
        Some(crate::capture::ClaudeFolder::Home) => {
            cancel.reread_dir(root).is_ok() && transcript_folders(cancel, root, &[])?.is_empty()
        }
        None => false,
    })
}

/// The folders directly in `root`, other than `skip`, that hold a file named like a Claude
/// transcript (`<session uuid>.jsonl`) at any depth. Only names are read: the app's folder
/// also holds its sign-in state and caches, and nothing in it is opened. Links aren't followed
/// and folders that can't be listed are passed over; this only looks for a sign of
/// conversations kept where PathKeep doesn't read.
fn transcript_folders(
    cancel: &crate::capture::Discovery,
    root: &Path,
    skip: &[&str],
) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let Ok(entries) = cancel.reread_dir(root) else {
        return Ok(found);
    };
    for entry in entries.flatten() {
        if skip.iter().any(|name| entry.file_name() == *name)
            || !entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            continue;
        }
        let top = entry.path();
        let mut pending = vec![top.clone()];
        'walk: while let Some(folder) = pending.pop() {
            cancel.check()?;
            let Ok(entries) = cancel.reread_dir(&folder) else {
                continue;
            };
            for entry in entries.flatten() {
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => pending.push(entry.path()),
                    Ok(kind) if kind.is_file() && named_like_a_transcript(&entry.file_name()) => {
                        found.push(top);
                        break 'walk;
                    }
                    _ => {}
                }
            }
        }
    }
    found.sort();
    Ok(found)
}

fn named_like_a_transcript(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_suffix(".jsonl"))
        .is_some_and(|stem| stem.len() == 36 && uuid::Uuid::try_parse(stem).is_ok())
}

fn transcript_name(name: &str) -> bool {
    name.ends_with(".jsonl") || name.contains(".jsonl.superseded-")
}

fn projects(
    cancel: &crate::capture::Discovery,
    root: &Path,
    tree: &Path,
    emit: ArtifactSink<'_>,
    issues: &mut Vec<Diagnostic>,
) -> Result<u64> {
    if !tree_is_direct(cancel, root, tree, issues) {
        return Ok(0);
    }
    let mut current_main_transcripts = 0;
    // Traversal owns its diagnostics so the callback may also report path conversion failures.
    let mut traversal_issues = Vec::new();
    common::walk_files_cancellable(
        cancel,
        tree,
        &mut |path| {
            let Ok(relative) = path.strip_prefix(tree) else {
                return Ok(());
            };
            let parts: Vec<_> = relative.components().map(|part| part.as_os_str()).collect();
            let Some(filename) = path.file_name().and_then(|value| value.to_str()) else {
                issue(issues, "claude-non-utf8-path", &path);
                return Ok(());
            };
            let kind = if parts.len() == 2 && transcript_name(filename) {
                Some(ArtifactKind::Transcript)
            } else if parts.len() == 2 {
                Some(ArtifactKind::Metadata)
            } else if parts.len() >= 3 && parts[1] != "memory" {
                if parts.get(2).is_some_and(|part| *part == "subagents") {
                    if filename.starts_with("agent-") && transcript_name(filename) {
                        Some(ArtifactKind::Transcript)
                    } else {
                        Some(ArtifactKind::Metadata)
                    }
                } else {
                    Some(ArtifactKind::Attachment)
                }
            } else {
                None
            };
            if let Some(kind) = kind {
                if parts.len() == 2
                    && matches!(kind, ArtifactKind::Transcript)
                    && super::ClaudeAdapter.publishes_transcript(filename)
                    && !filename.starts_with("agent-")
                {
                    current_main_transcripts += 1;
                }
                artifact(root, path, kind, emit, issues)?;
            }
            Ok(())
        },
        &mut traversal_issues,
    )?;
    for diagnostic in traversal_issues {
        common::push_diagnostic(issues, diagnostic);
    }
    Ok(current_main_transcripts)
}

fn collect(
    cancel: &crate::capture::Discovery,
    root: &Path,
    tree: &Path,
    kind: ArtifactKind,
    emit: ArtifactSink<'_>,
    issues: &mut Vec<Diagnostic>,
) -> Result<()> {
    if !tree_is_direct(cancel, root, tree, issues) {
        return Ok(());
    }
    let mut traversal_issues = Vec::new();
    common::walk_files_cancellable(
        cancel,
        tree,
        &mut |path| artifact(root, path, kind, emit, issues),
        &mut traversal_issues,
    )?;
    for diagnostic in traversal_issues {
        common::push_diagnostic(issues, diagnostic);
    }
    Ok(())
}

fn cowork(
    cancel: &crate::capture::Discovery,
    root: &Path,
    tree: &Path,
    emit: ArtifactSink<'_>,
    issues: &mut Vec<Diagnostic>,
) -> Result<()> {
    // Enumerating account/org directories keeps plugin caches outside the session collection.
    children(cancel, tree, issues, &mut |account, issues| {
        if !cancel.metadata(&account).is_ok_and(|m| m.is_dir()) {
            return Ok(());
        }
        children(cancel, &account, issues, &mut |workspace, issues| {
            if !cancel.metadata(&workspace).is_ok_and(|m| m.is_dir()) {
                return Ok(());
            }
            children(cancel, &workspace, issues, &mut |path, issues| {
                let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                    issue(issues, "claude-non-utf8-path", &path);
                    return Ok(());
                };
                if !name.starts_with("local_") {
                    return Ok(());
                }
                if cancel.metadata(&path).is_ok_and(|m| m.is_file()) && name.ends_with(".json") {
                    artifact(root, path, ArtifactKind::Metadata, emit, issues)
                } else if cancel.metadata(&path).is_ok_and(|m| m.is_dir()) {
                    cowork_body(cancel, root, &path, emit, issues)
                } else {
                    Ok(())
                }
            })
        })
    })
}

fn cowork_body(
    cancel: &crate::capture::Discovery,
    root: &Path,
    body: &Path,
    emit: ArtifactSink<'_>,
    issues: &mut Vec<Diagnostic>,
) -> Result<()> {
    let projects_root = body.join(".claude/projects");
    let transcript_count = if cancel.metadata(&projects_root).is_ok() {
        projects(cancel, root, &projects_root, emit, issues)?
    } else {
        0
    };
    let audit = body.join("audit.jsonl");
    if cancel.metadata(&audit).is_ok() {
        let kind =
            if transcript_count == 0 { ArtifactKind::Transcript } else { ArtifactKind::Metadata };
        collect(cancel, root, &audit, kind, emit, issues)?;
    }
    let audit_key = body.join(".audit-key");
    if cancel.metadata(&audit_key).is_ok() {
        collect(cancel, root, &audit_key, ArtifactKind::Metadata, emit, issues)?;
    }
    for directory in [
        "uploads",
        "outputs",
        ".claude/file-history",
        ".claude/paste-cache",
        ".claude/image-cache",
        ".claude/uploads",
        ".claude/plans",
    ] {
        let path = body.join(directory);
        if cancel.metadata(&path).is_ok() {
            collect(cancel, root, &path, ArtifactKind::Attachment, emit, issues)?;
        }
    }
    let tasks = body.join(".claude/tasks");
    if cancel.metadata(&tasks).is_ok() {
        collect(cancel, root, &tasks, ArtifactKind::Metadata, emit, issues)?;
    }
    Ok(())
}

fn children(
    cancel: &crate::capture::Discovery,
    root: &Path,
    issues: &mut Vec<Diagnostic>,
    visit: &mut dyn FnMut(PathBuf, &mut Vec<Diagnostic>) -> Result<()>,
) -> Result<()> {
    let metadata = match cancel.metadata(root) {
        Ok(metadata) => metadata,
        Err(_) => {
            issue(issues, "source-directory-unreadable", root);
            return Ok(());
        }
    };
    if metadata.file_type().is_symlink() {
        issue(issues, "source-symlink-skipped", root);
        return Ok(());
    }
    let entries = match cancel.read_dir(root) {
        Ok(entries) => entries,
        Err(_) => {
            issue(issues, "source-directory-unreadable", root);
            return Ok(());
        }
    };
    for entry in entries {
        cancel.visited_entry()?;
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => {
                issue(issues, "source-directory-unreadable", root);
                continue;
            }
        };
        match entry.file_type() {
            Ok(kind) if kind.is_symlink() => issue(issues, "source-symlink-skipped", &entry.path()),
            Ok(kind) if kind.is_file() || kind.is_dir() => visit(entry.path(), issues)?,
            Ok(_) => issue(issues, "source-special-file-skipped", &entry.path()),
            Err(_) => issue(issues, "source-entry-unreadable", &entry.path()),
        }
    }
    Ok(())
}

fn artifact(
    root: &Path,
    path: PathBuf,
    kind: ArtifactKind,
    emit: ArtifactSink<'_>,
    issues: &mut Vec<Diagnostic>,
) -> Result<()> {
    let relative = path.strip_prefix(root).ok().and_then(|path| {
        path.components().map(|part| part.as_os_str().to_str()).collect::<Option<Vec<_>>>()
    });
    let Some(parts) = relative else {
        issue(issues, "claude-non-utf8-path", &path);
        return Ok(());
    };
    let relative_path = parts.join("/");
    let current = super::ClaudeAdapter.publishes_transcript(&relative_path);
    emit(Artifact { path, relative_path, kind, project_hint: None, generation: None, current })
}

fn issue(issues: &mut Vec<Diagnostic>, code: &str, path: &Path) {
    common::push_diagnostic(
        issues,
        Diagnostic {
            omitted_warnings: Vec::new(),
            code: code.into(),
            path: Some(path.to_string_lossy().into_owned()),
            ordinal: None,
            detail: None,
        },
    );
}

fn tree_is_direct(
    cancel: &crate::capture::Discovery,
    root: &Path,
    tree: &Path,
    issues: &mut Vec<Diagnostic>,
) -> bool {
    let Ok(relative) = tree.strip_prefix(root) else {
        issue(issues, "source-path-outside-root", tree);
        return false;
    };
    let mut path = root.to_path_buf();
    for component in std::iter::once(None).chain(relative.components().map(Some)) {
        if let Some(component) = component {
            path.push(component);
        }
        match cancel.metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                issue(issues, "source-symlink-skipped", &path);
                return false;
            }
            Ok(_) => {}
            Err(_) => {
                issue(issues, "source-entry-unreadable", &path);
                return false;
            }
        }
    }
    true
}
