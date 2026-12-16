//! Where the browsing semantic index and what earlier versions left of theirs sit on disk,
//! and the stable provider/model name an index's folder is named by.
//!
//! ## Responsibilities
//! - Derive the stable provider/model name each index folder is named by.
//! - Name the folders of the semantic storage bucket and report the bytes they take.
//!
//! ## Not responsible for
//! - Storing or searching vectors (`ai::page_vectors`).
//!
//! ## Dependencies
//! - Uses `ProjectPaths` for the existing sidecar directory contract.
//! - Uses `sha256_hex` to preserve stable provider/model naming.
//!
//! ## Performance notes
//! - This module is filesystem-only. It must not pull a vector database or its dependencies
//!   into the build.

use crate::{config::ProjectPaths, utils::sha256_hex};
use anyhow::Result;
use std::path::{Path, PathBuf};

/// The bytes the semantic index takes on disk, for Settings → Storage: its vectors and visit
/// maps, and anything earlier versions left in the old sidecar folder.
pub fn sidecar_storage_bytes(paths: &ProjectPaths) -> u64 {
    storage_roots(paths).map(|root| artifact_size(&root)).sum()
}

pub(super) fn storage_roots(paths: &ProjectPaths) -> impl Iterator<Item = PathBuf> + '_ {
    vault_layout::usage_members(vault_layout::ArchiveLayout::NEWEST)
        .filter(|s| s.lifecycle.usage.bucket == Some(vault_layout::UsageBucket::Semantic))
        .map(|s| paths.artifact_path(s.id))
}

/// Derives the stable file name for one provider/model pair.
///
/// Each model's index has its own folder of this name, so vectors of different models never
/// share a file. Changing it orphans every existing index.
pub fn provider_table_name(provider_id: &str, model: &str) -> String {
    let provider = provider_id
        .chars()
        .map(|value| if value.is_ascii_alphanumeric() { value } else { '_' })
        .collect::<String>();
    let digest = sha256_hex(format!("{provider_id}::{model}").as_bytes());
    format!("pathkeep_{provider}_{}", &digest[..12])
}

/// Preserves the semantic reader's treatment of a root that is itself a regular file.
pub(crate) fn artifact_size(path: &Path) -> u64 {
    walkdir::WalkDir::new(path)
        .follow_root_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .filter_map(|entry| entry.metadata().ok())
        .map(|meta| meta.len())
        .sum()
}
