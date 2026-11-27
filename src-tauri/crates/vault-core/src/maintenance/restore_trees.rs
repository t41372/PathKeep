//! Responsibilities: pick and stage the browsing folders a restore brings back from a copy that
//! holds them (a "Before an import" or "Before a restore" copy): the browser history file copies
//! in `raw-snapshots/` and `sidecars/`.
//! Not responsible for: swapping files or keeping what they replace; the install journal does both.

use crate::migration::safety_copies;
use anyhow::Result;
use std::path::{Path, PathBuf};
use vault_layout::{ArchiveLayout, RestorePolicy};
use vault_store::{ArchiveFileRole, CancelToken};

/// The folders, relative to the archive, that the restore replaces with the copy's.
///
/// A folder counts only when the copy holds a file in it. Every copy has the archive's empty
/// folders, created when its settings are written, and an empty one must not replace this
/// computer's. For `raw-snapshots/` the checkpoint folders come back one by one, and safety
/// copies on either side are left alone, as in an import.
pub(super) fn members(layout: ArchiveLayout, live: &Path, copy: &Path) -> Result<Vec<PathBuf>> {
    let mut members = Vec::new();
    for spec in vault_layout::artifacts_in(layout) {
        let relative = Path::new(spec.path.relative());
        let source = copy.join(relative);
        match spec.lifecycle.restore {
            RestorePolicy::ContainerIfPresent if has_files(&source)? => {
                members.push(relative.to_owned());
            }
            RestorePolicy::CheckpointsIfPresent if source.try_exists()? => {
                let (_, entries) = safety_copies::partition(&live.join(relative), &source)?;
                let mut held = false;
                for entry in &entries {
                    held |= has_files(&copy.join(entry))?;
                }
                if held {
                    members.extend(entries);
                }
            }
            _ => {}
        }
    }
    Ok(members)
}

fn has_files(root: &Path) -> Result<bool> {
    if !root.try_exists()? {
        return Ok(false);
    }
    for entry in walkdir::WalkDir::new(root).follow_root_links(false) {
        if !entry?.file_type().is_dir() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Copies each member from `from` to `to`. A member `from` doesn't have is left out of `to`, so
/// the install takes this computer's away into the "Before a restore" copy.
pub(super) fn copy_members(
    from: &Path,
    to: &Path,
    members: &[PathBuf],
    cancel: &CancelToken,
) -> Result<()> {
    for relative in members {
        let source = from.join(relative);
        // Opening the staging archive may have created this folder.
        super::install::remove(&to.join(relative))?;
        if !super::install::exists(&source)? {
            continue;
        }
        for entry in walkdir::WalkDir::new(&source).follow_root_links(false) {
            cancel.check()?;
            let entry = entry?;
            let target = to.join(entry.path().strip_prefix(from)?);
            if entry.file_type().is_dir() {
                std::fs::create_dir_all(target)?;
            } else {
                anyhow::ensure!(
                    entry.file_type().is_file(),
                    "unsupported browsing file {}",
                    entry.path().display()
                );
                vault_store::copy_archive_file(ArchiveFileRole::Browsing, entry.path(), &target)?;
            }
        }
    }
    Ok(())
}
