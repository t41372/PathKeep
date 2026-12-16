//! Browser discovery and staging boundary for locally installed profiles.
//!
//! `vault-core::chrome` is legacy-named, but its responsibility is broader than
//! Chromium alone: it turns host browser locations into `BrowserProfile` read
//! models and creates staging copies that the parser/archive pipeline can read
//! safely.
//!
//! The important boundary from the accepted docs is that parser code only sees
//! provided file paths. Discovery and staging live here, while
//! `browser-history-parser` stays ignorant of installed-browser heuristics and
//! live-file copying.

mod discovery;
mod paths;
mod staging;
pub(crate) use self::staging::stage_sqlite_file;

use crate::{
    browser_retention::retention_boundary_for_browser,
    config::ProjectPaths,
    models::BrowserProfile,
    utils::{file_sha256_hex, filesystem_safe_path_segment, now_rfc3339},
};
use anyhow::{Context, Result};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

pub use self::{
    discovery::{DiscoveredProfiles, discover_profiles},
    paths::{BrowserRoots, ProfileRoot},
    staging::stage_profile_snapshot,
};

#[cfg(test)]
use self::{discovery::fallback_chromium_profiles, staging::copy_database_with_sidecars};

// Detection coverage is informed by the browser location patterns used in 1History
// and browserexport, then adapted to this archive's Rust-native data model.
const CHROME_USER_DATA_OVERRIDE_ENV: &str = "CHB_CHROME_USER_DATA_DIR";
const FIREFOX_PROFILES_OVERRIDE_ENV: &str = "CHB_FIREFOX_PROFILES_DIR";
const SAFARI_ROOT_OVERRIDE_ENV: &str = "CHB_SAFARI_ROOT";

#[derive(Debug)]
/// Stable checksum record for one staged browser source file.
pub struct FileFingerprint {
    pub path: String,
    pub sha256: String,
}

#[derive(Debug)]
/// One staged browser profile snapshot ready for parser/archive ingest.
pub struct ProfileSnapshot {
    pub profile: BrowserProfile,
    pub temp_dir: TempDir,
    pub history_path: PathBuf,
    pub favicons_path: Option<PathBuf>,
    pub source_hashes: Vec<FileFingerprint>,
    /// When the browser's files were copied, in Unix milliseconds: what a download's row says is
    /// its state then, and a copy taken earlier never replaces what a later one saved.
    pub captured_at_ms: i64,
}

#[derive(Debug)]
/// A staged profile plus non-fatal diagnostics gathered while copying it.
///
/// `warnings` exists so a degraded staging path (an online snapshot that fell
/// back to a recovered raw copy because the live browser was busy) is recorded
/// on the backup run instead of vanishing — the caller folds it into the run's
/// warning ledger. Each entry is a coded [`crate::models::BackupWarning`] so
/// the Audit surface localizes the degradation; the snapshot-failure error
/// chain stays in `diagnostic`.
pub struct StagedProfile {
    pub snapshot: ProfileSnapshot,
    pub warnings: Vec<crate::models::BackupWarning>,
}

#[derive(Clone, Copy)]
struct ChromiumBrowserDefinition {
    key: &'static str,
    family: &'static str,
    name: &'static str,
}

#[derive(Clone, Copy)]
struct FirefoxBrowserDefinition {
    key: &'static str,
    name: &'static str,
}

const CHROMIUM_BROWSERS: [ChromiumBrowserDefinition; 11] = [
    ChromiumBrowserDefinition { key: "chrome", family: "chromium", name: "Google Chrome" },
    ChromiumBrowserDefinition { key: "chromium", family: "chromium", name: "Chromium" },
    ChromiumBrowserDefinition { key: "edge", family: "chromium", name: "Microsoft Edge" },
    ChromiumBrowserDefinition { key: "edge-dev", family: "chromium", name: "Microsoft Edge Dev" },
    ChromiumBrowserDefinition { key: "brave", family: "chromium", name: "Brave" },
    ChromiumBrowserDefinition { key: "vivaldi", family: "chromium", name: "Vivaldi" },
    ChromiumBrowserDefinition { key: "arc", family: "chromium", name: "Arc" },
    ChromiumBrowserDefinition { key: "atlas", family: "chromium", name: "ChatGPT Atlas" },
    ChromiumBrowserDefinition { key: "comet", family: "chromium", name: "Perplexity Comet" },
    ChromiumBrowserDefinition { key: "opera", family: "chromium", name: "Opera" },
    ChromiumBrowserDefinition { key: "opera-gx", family: "chromium", name: "Opera GX" },
];

const FIREFOX_BROWSERS: [FirefoxBrowserDefinition; 4] = [
    FirefoxBrowserDefinition { key: "firefox", name: "Firefox" },
    FirefoxBrowserDefinition { key: "librewolf", name: "LibreWolf" },
    FirefoxBrowserDefinition { key: "floorp", name: "Floorp" },
    FirefoxBrowserDefinition { key: "waterfox", name: "Waterfox" },
];

/// The products for which the platform supplies Chromium and Firefox installation roots.
pub fn browser_keys() -> impl Iterator<Item = &'static str> {
    CHROMIUM_BROWSERS.iter().map(|b| b.key).chain(FIREFOX_BROWSERS.iter().map(|b| b.key))
}

/// User-visible browser name for a persisted `browser_kind`, matching discovery's `browser_name`.
pub fn browser_display_name(browser_kind: &str) -> String {
    let known = CHROMIUM_BROWSERS
        .iter()
        .find(|definition| definition.key == browser_kind)
        .map(|definition| definition.name)
        .or_else(|| {
            FIREFOX_BROWSERS
                .iter()
                .find(|definition| definition.key == browser_kind)
                .map(|definition| definition.name)
        })
        .or((browser_kind == "safari").then_some("Safari"))
        .or((browser_kind == "takeout").then_some("Google Takeout"));
    known.map_or_else(|| browser_kind.to_string(), str::to_string)
}

#[cfg(test)]
mod tests;
