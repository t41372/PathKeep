//! Responsibilities: serialized archive requests, read models and upgrade progress.
//! Not responsible for: storage, conversion or frontend rendering.
//! Failure modes: changed command fields, missing progress context or false completion.
//! Tests: worker and desktop bridge command contracts.

use super::ProgressLogEvent;
use serde::{Deserialize, Serialize};

/// Storage mode for the canonical archive database.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default, schemars::JsonSchema)]
pub enum ArchiveMode {
    #[serde(rename = "Plaintext", alias = "plaintext")]
    #[default]
    Plaintext,
    #[serde(rename = "Encrypted", alias = "encrypted")]
    Encrypted,
}

/// The most recent browsing backup that actually ran and finished.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinishedBrowsingBackup {
    pub finished_at: String,
    pub outcome: String,
}

/// High-level archive readiness/unlock status.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveStatus {
    pub initialized: bool,
    pub encrypted: bool,
    pub unlocked: bool,
    pub database_path: String,
    pub last_successful_backup_at: Option<String>,
    #[serde(default)]
    pub last_finished_backup: Option<FinishedBrowsingBackup>,
    pub warning: Option<String>,
}

/// Browser-managed retention boundary surfaced for honesty in the UI.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BrowserRetentionBoundary {
    pub kind: String,
    pub local_days: Option<u32>,
}

/// Discovered browser profile read model used before backup ingest.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserProfile {
    pub profile_id: String,
    pub profile_name: String,
    pub browser_family: String,
    pub browser_name: String,
    pub user_name: Option<String>,
    pub profile_path: String,
    pub history_path: Option<String>,
    pub favicons_path: Option<String>,
    pub history_exists: bool,
    pub history_readable: bool,
    pub access_issue: Option<String>,
    pub browser_version: Option<String>,
    pub history_file_name: String,
    pub history_bytes: u64,
    pub favicons_bytes: u64,
    pub supporting_bytes: u64,
    pub retention_boundary: BrowserRetentionBoundary,
}

/// A root that could not be enumerated, or a known profile whose history could not be read.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserDiscoveryIssue {
    pub browser_key: String,
    pub root_path: std::path::PathBuf,
    pub profile_id: Option<String>,
    pub code: String,
    #[serde(skip)]
    pub(crate) root_tag: String,
}

/// What discovery could establish about a saved selection on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BrowserAvailability {
    Readable,
    Missing,
    Denied,
    Unresolved,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectedBrowserSource {
    pub profile_id: String,
    pub availability: BrowserAvailability,
    pub last_known_display_name: Option<String>,
}

/// Visits one source profile has contributed to the archive.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceStats {
    /// Same id as `BrowserProfile.profile_id` (`chrome:Default`).
    pub profile_id: String,
    pub browser_name: String,
    pub profile_name: String,
    pub visit_count: i64,
    pub first_visit_at: Option<String>,
    pub last_visit_at: Option<String>,
}

/// One calendar week of visits to a single URL.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UrlWeeklyVisits {
    /// Local Monday of the week, `YYYY-MM-DD`.
    pub week_start: String,
    pub visits: i64,
}

/// Everything the History detail panel shows about one URL.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UrlDetail {
    pub url: String,
    pub title: Option<String>,
    pub domain: String,
    pub total_visits: i64,
    pub first_visit_at: Option<String>,
    pub last_visit_at: Option<String>,
    /// Browser names that recorded the URL, most visits first.
    pub browsers: Vec<String>,
    /// Sources that also recorded these visits, which count under one of `browsers`
    /// (`docs/architecture/same-visit-across-sources.md`).
    #[serde(default)]
    pub also_recorded_by: Vec<String>,
    /// Twelve entries, oldest first, ending with the current week.
    pub weekly_visits: Vec<UrlWeeklyVisits>,
}

/// One file or folder that "Delete all data" removes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WipeItem {
    pub path: String,
    /// Size on disk; folders are summed recursively.
    pub bytes: u64,
}

/// What "Delete all data" would remove, shown before the user types the confirmation word.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct WipePreview {
    pub items: Vec<WipeItem>,
    pub total_bytes: u64,
    /// Visible visits in the archive, from the last backup's cached totals when available.
    pub visit_count: i64,
    /// True when an archive key is stored in the system keychain and will be removed too.
    pub clears_keychain: bool,
    /// True when an automatic backup is installed in the OS scheduler; the wipe removes it after
    /// the files.
    #[serde(default)]
    pub removes_schedule: bool,
    /// What the scheduler reports installed: the LaunchAgent file, or the Task Scheduler task.
    #[serde(default)]
    pub schedule_items: Vec<String>,
}

/// What "Delete all data" did besides deleting the files, which it always does when it returns.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct WipeReport {
    /// True when an installed automatic backup was removed.
    pub schedule_removed: bool,
    /// Why removing the installed automatic backup failed. It is still installed.
    pub schedule_error: Option<String>,
}

/// Compact run-ledger summary used in lists and dashboards.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BackupRunOverview {
    pub id: i64,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub status: String,
    pub run_type: String,
    pub trigger: String,
    pub profile_scope: Vec<String>,
    pub manifest_hash: Option<String>,
    pub profiles_processed: usize,
    pub new_visits: usize,
    pub new_urls: usize,
    pub new_downloads: usize,
    /// Why a `failed` run failed (the full error chain). `None` for success/running rows. Surfaced so
    /// the Audit ledger never shows a failure without its reason — a silent failed backup is the one
    /// thing a backup tool must never do.
    pub error_message: Option<String>,
}

/// How one selected browser profile's backup ended. A browser that cannot be read does not stop
/// the others: the run saves what it can and says which ones it could not read.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum ProfileOutcome {
    /// Every row the backup read was saved.
    #[default]
    Complete,
    /// The profile's files could not be found or opened (permissions, a profile removed).
    Unavailable { code: String },
    /// The files opened but could not be read to the end; what was read before is saved.
    Failed { code: String },
}
impl ProfileOutcome {
    /// Warning and remediation surfaces translate this code, never diagnostic prose.
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Complete => None,
            Self::Unavailable { code } | Self::Failed { code } => Some(code),
        }
    }
}

/// Per-profile backup summary returned by one run.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BackupProfileSummary {
    #[serde(default)]
    pub outcome: ProfileOutcome,
    /// The worker must rebuild this profile's already published site flows.
    #[serde(skip)]
    pub corrected_arrival: bool,
    pub profile_id: String,
    pub new_visits: usize,
    /// New visits that another source already had (a Takeout import of the same visit): kept,
    /// and counted under that source (`docs/architecture/same-visit-across-sources.md`).
    #[serde(default)]
    pub same_visits: usize,
    /// Sources whose copies of visits this backup's own records now stand in for: they count
    /// fewer visits, and their Insights are built again.
    #[serde(default)]
    pub replaced_profiles: Vec<String>,
    pub new_urls: usize,
    pub new_downloads: usize,
    pub checkpoint_created: bool,
    /// Diagnostic English prose, index-aligned with [`Self::note_details`].
    pub notes: Vec<String>,
    /// Coded per-profile notes (parser warnings, search-term captures) so the
    /// run's warning ledger localizes them. Empty for summaries written before
    /// code-ification, in which case `notes` is the whole truth.
    #[serde(default)]
    pub note_details: Vec<BackupWarning>,
}

/// One non-fatal backup warning carried as a stable code plus typed params.
///
/// Why this exists: `BackupReport.warnings` ships English prose that lands in
/// the run ledger and the Audit run-detail view, so a `zh` user reads English.
/// `code` lets the front-end resolve localized copy and interpolate the typed
/// params; `message` stays the fallback. An empty `code` means the backend is
/// deliberately passing an opaque diagnostic through (staging fallbacks, git
/// errors) that has no localizable meaning of its own.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackupWarning {
    pub code: String,
    pub message: String,
    /// Primary count: URLs due, URLs enqueued, cache rows removed, …
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u64>,
    /// How many of `count` succeeded, for warnings that report an attempt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub succeeded: Option<u64>,
    /// Orphan blobs removed by a cache-hygiene pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blobs: Option<u64>,
    /// Bytes reclaimed by a cache-hygiene pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// Queue job id referenced by the warning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<i64>,
    /// Browser profile the warning is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    /// Raw error chain that stays untranslated because it is evidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<String>,
}

impl BackupWarning {
    /// Builds a coded warning the UI can localize.
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.to_string(), message: message.into(), ..Self::default() }
    }

    /// Wraps a warning PathKeep can only pass through verbatim.
    ///
    /// Kept explicit (rather than defaulting `code`) so a reader can tell an
    /// intentional diagnostic pass-through from a forgotten code.
    pub fn opaque(message: impl Into<String>) -> Self {
        Self { code: String::new(), message: message.into(), ..Self::default() }
    }

    /// Attaches the primary count a localized sentence interpolates.
    pub fn with_count(mut self, count: usize) -> Self {
        self.count = Some(count as u64);
        self
    }

    /// Attaches how many attempts succeeded.
    pub fn with_succeeded(mut self, succeeded: u32) -> Self {
        self.succeeded = Some(u64::from(succeeded));
        self
    }

    /// Attaches the orphan-blob and reclaimed-byte totals of a hygiene pass.
    pub fn with_reclaimed(mut self, blobs: usize, bytes: u64) -> Self {
        self.blobs = Some(blobs as u64);
        self.bytes = Some(bytes);
        self
    }

    /// Attaches the queue job id a localized sentence interpolates.
    pub fn with_job_id(mut self, job_id: i64) -> Self {
        self.job_id = Some(job_id);
        self
    }

    /// Attaches the browser profile a localized sentence interpolates.
    pub fn with_profile_id(mut self, profile_id: impl Into<String>) -> Self {
        self.profile_id = Some(profile_id.into());
        self
    }

    /// Attaches verbatim diagnostic evidence that must never be translated.
    pub fn with_diagnostic(mut self, diagnostic: impl Into<String>) -> Self {
        self.diagnostic = Some(diagnostic.into());
        self
    }
}

/// Collects the fallback message channel from a coded warning list.
///
/// Keeps `BackupReport.warnings` and persisted manifests byte-identical to the
/// pre-code-ification contract while `warning_details` carries the new codes.
pub fn backup_warning_messages(warnings: &[BackupWarning]) -> Vec<String> {
    warnings.iter().map(|warning| warning.message.clone()).collect()
}

/// Full backup/report payload returned by backup-like operations.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BackupReport {
    pub due_skipped: bool,
    /// Stable machine-readable reason for a scheduled no-op/defer.
    pub reason_code: Option<String>,
    pub reason: Option<String>,
    pub run: Option<BackupRunOverview>,
    pub profiles: Vec<BackupProfileSummary>,
    pub manifest_path: Option<String>,
    pub git_commit: Option<String>,
    pub warnings: Vec<String>,
    /// Coded mirror of `warnings`, index-aligned. Additive: older payloads and
    /// preview fixtures may omit it, and the UI then renders `warnings`.
    #[serde(default)]
    pub warning_details: Vec<BackupWarning>,
}

impl BackupReport {
    /// Appends one warning to both warning channels so they cannot drift.
    pub fn push_warning(&mut self, warning: BackupWarning) {
        self.warnings.push(warning.message.clone());
        self.warning_details.push(warning);
    }
}

/// Progress event streamed during a running backup.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BackupProgressEvent {
    pub phase: String,
    pub label: String,
    pub detail: String,
    pub step: usize,
    pub total_steps: usize,
    pub completed_profiles: usize,
    pub total_profiles: usize,
    pub profile_id: Option<String>,
    pub progress_current: Option<usize>,
    pub progress_total: Option<usize>,
    pub progress_percent: Option<f32>,
    pub log_lines: Vec<String>,
    pub source_label: Option<String>,
    pub processed_records: Option<usize>,
    pub total_records: Option<usize>,
    pub imported_records: Option<usize>,
    pub duplicate_records: Option<usize>,
    pub skipped_records: Option<usize>,
    pub log_events: Vec<ProgressLogEvent>,
}

impl BackupProgressEvent {
    /// Attaches one structured log event using the event's current counters.
    pub fn with_log_event(mut self, level: &str, code: &str) -> Self {
        self.log_events = vec![ProgressLogEvent {
            level: level.to_string(),
            code: code.to_string(),
            message: self.detail.clone(),
            source_label: self.source_label.clone().or_else(|| self.profile_id.clone()),
            diagnostic: None,
            processed_records: self.processed_records,
            total_records: self.total_records,
            imported_records: self.imported_records,
            duplicate_records: self.duplicate_records,
            skipped_records: self.skipped_records,
        }];
        self
    }
}

/// The distinct heavy phases a first-run archive upgrade works through.
///
/// A v0.2.0 → v0.3.0 upgrade on a large archive spends minutes inside
/// `ensure_archive_initialized` (index-build migrations, the `015`
/// registrable-domain backfill, and a full search-projection reprojection).
/// This enum names those phases so the shell can render an honest, per-phase
/// "Upgrading your archive…" screen instead of an opaque busy overlay.
///
/// `Intelligence` is surfaced by the cheap pre-check (`assess_archive_upgrade`)
/// for completeness; the intelligence plane forward-applies lazily on its own
/// first read, not inside `ensure_archive_initialized`, so the progress stream
/// does not emit it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArchiveUpgradePhase {
    StorageConversion,
    ContentVerification,
    SchemaMigration,
    RegistrableDomainBackfill,
    /// Legacy persisted phase; native search rebuilds report IndexerState instead.
    SearchReprojection,
    Intelligence,
    Finalizing,
}

impl ArchiveUpgradePhase {
    /// Stable i18n key the shell maps to localized phase copy. Kept as a key
    /// (not English prose) so the copy is a shipping-contract translation, and
    /// stable so a phase never silently loses its label across renames.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::StorageConversion => "archiveUpgrade.phase.storageConversion",
            Self::ContentVerification => "archiveUpgrade.phase.contentVerification",
            Self::SchemaMigration => "archiveUpgrade.phase.schemaMigration",
            Self::RegistrableDomainBackfill => "archiveUpgrade.phase.registrableDomainBackfill",
            Self::SearchReprojection => "archiveUpgrade.phase.searchReprojection",
            Self::Intelligence => "archiveUpgrade.phase.intelligence",
            Self::Finalizing => "archiveUpgrade.phase.finalizing",
        }
    }
}

/// The event `ArchiveUpgradeProgress` goes out on, to the window and to the dev bridge's browsers.
pub const ARCHIVE_UPGRADE_EVENT: &str = "pathkeep://archive-upgrade";

/// Streamed progress for the first-run "Upgrading your archive…" experience.
///
/// `processed`/`total` are honest unit counts for the phases that HAVE a
/// countable unit (rows backfilled, documents reprojected, discrete migration
/// steps applied). Opaque single-statement work (an index build, the terminal
/// finalize) carries `0/0` as an explicit indeterminate marker rather than a
/// fabricated percentage. `done` marks the single terminal event so the shell
/// can dismiss the screen without inferring completion from the counters.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveUpgradeProgress {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    pub phase: ArchiveUpgradePhase,
    pub phase_label: String,
    pub processed: u64,
    pub total: u64,
    pub done: bool,
}

impl ArchiveUpgradeProgress {
    /// Builds a phase progress tick with honest processed/total counts.
    pub fn phase(phase: ArchiveUpgradePhase, processed: u64, total: u64) -> Self {
        Self {
            database: None,
            table: None,
            phase,
            phase_label: phase.label_key().to_string(),
            processed,
            total,
            done: false,
        }
    }

    /// The single terminal event: the upgrade finished and the shell may dismiss
    /// the screen. Counts are `0/0` — finalize is opaque, not a countable unit.
    pub fn finished() -> Self {
        Self {
            database: None,
            table: None,
            phase: ArchiveUpgradePhase::Finalizing,
            phase_label: ArchiveUpgradePhase::Finalizing.label_key().to_string(),
            processed: 0,
            total: 0,
            done: true,
        }
    }
}

/// One phase entry in the cheap upgrade pre-check breakdown.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveUpgradePhaseAssessment {
    pub phase: ArchiveUpgradePhase,
    pub phase_label: String,
    pub pending: bool,
    /// Whether the `ensure_archive_initialized_with_progress` stream emits live
    /// ticks for this phase. `true` for schema/backfill/reprojection; `false` for
    /// `Intelligence`, which forward-applies lazily outside the upgrade path — so
    /// the shell renders a non-streamed phase as an informational line, not a
    /// progress bar that would sit stuck at 0.
    pub streamed: bool,
    /// Rough unit total the phase will process (rows/documents/migration steps).
    /// `0` for a not-pending or opaque phase — never a fabricated estimate.
    pub estimated_total: u64,
}

/// Result of the cheap first-run upgrade pre-check (`assess_archive_upgrade`).
///
/// The shell calls this at bootstrap to decide whether to show the upgrade
/// screen at all: a fresh install or an already-migrated archive reports
/// `pending == false` (no screen), while a genuine version-behind archive with
/// data reports `pending == true` plus the per-phase breakdown that seeds the
/// progress UI's estimated totals. It must stay cheap — COUNTs only, never a
/// scan of blob columns or a schema bootstrap.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveUpgradeAssessment {
    #[serde(default)]
    pub conversion: Option<crate::conversion::Assessment>,
    pub pending: bool,
    pub current_schema_version: i64,
    pub target_schema_version: i64,
    pub phases: Vec<ArchiveUpgradePhaseAssessment>,
}

/// Disk-usage summary for archive-managed artifacts.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StorageSummary {
    #[serde(default)]
    pub model_bytes: u64,
    #[serde(default)]
    pub other_audit_bytes: u64,
    #[serde(default)]
    pub schedule_bytes: u64,
    #[serde(default)]
    pub integration_bytes: u64,
    #[serde(default)]
    pub retained_copy_bytes: u64,

    pub archive_database_bytes: u64,
    pub source_evidence_database_bytes: u64,
    pub search_database_bytes: u64,
    pub intelligence_database_bytes: u64,
    pub manifest_bytes: u64,
    pub snapshot_bytes: u64,
    pub export_bytes: u64,
    pub staging_bytes: u64,
    pub quarantine_bytes: u64,
    /// The semantic index's vectors and visit maps.
    pub semantic_sidecar_bytes: u64,
    pub intelligence_blob_bytes: u64,
    /// Ask's conversations.
    #[serde(default)]
    pub agent_database_bytes: u64,
    /// Agent conversations: what was captured and the conversations as they were read.
    #[serde(default)]
    pub agent_history_bytes: u64,
    /// The Agent conversations' search index.
    #[serde(default)]
    pub agent_history_search_bytes: u64,
}

/// Dashboard snapshot used by the archive home surface.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DashboardSnapshot {
    pub generated_at: String,
    pub total_profiles: usize,
    pub total_urls: usize,
    pub total_visits: usize,
    pub total_downloads: usize,
    pub last_successful_backup_at: Option<String>,
    /// Earliest visit_time_iso across every visible visit, or `None` when the
    /// archive has zero rows. The dashboard "Span" stat reads this to label
    /// archive coverage (e.g. "1y 2m") instead of the time since last backup,
    /// which was confusing for users with imported historical data.
    pub earliest_visit_at: Option<String>,
    /// Latest visit_time_iso across every visible visit. Pairs with
    /// `earliest_visit_at`; both are populated together or both are `None`.
    pub latest_visit_at: Option<String>,
    pub recent_runs: Vec<BackupRunOverview>,
    #[serde(default)]
    pub recent_runs_next_cursor: Option<i64>,
    pub storage: StorageSummary,
    pub next_action: Option<String>,
}

/// Request payload for replaying a checkpoint snapshot.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotRestoreRequest {
    pub snapshot_path: String,
}

/// Result of a one-click full-archive restore from a verified safety snapshot.
///
/// Exists so the Phase-D recovery GUI can report, in one transparent payload, exactly what the
/// headline restore did: which snapshot it reinstalled (and in which at-rest mode), where it
/// quarantined the broken canonical files it superseded, whether it had to rebuild an empty
/// source-evidence, and any non-fatal warnings — never a black-box "fixed it".
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FullArchiveRestoreReport {
    /// The `archive_restore` run-ledger row id recorded in the restored archive. `None` when the
    /// archive was already restored + reconciled + verified-healthy but the audit-run bookkeeping
    /// (ledger INSERT/UPDATE or manifest write) failed — that is downgraded to a `warnings` entry
    /// rather than failing an already-healed restore, so a `None` here always carries a matching
    /// warning.
    pub run_id: Option<i64>,
    /// The safety snapshot the canonical archive was restored from.
    pub restored_snapshot_path: String,
    /// The at-rest mode the restored canonical archive really opens in (config reconciled to match).
    pub restored_mode: ArchiveMode,
    /// The dated `quarantine/<ts>/` directory the superseded broken canonical files were moved into.
    pub quarantine_dir: String,
    /// True when a previous source-evidence database was quarantined and replaced with a fresh
    /// empty one consistent with the restored history-vault + config.
    pub source_evidence_rebuilt: bool,
    /// Non-fatal notes for the recovery screen (the FE localizes around them).
    pub warnings: Vec<String>,
    /// Why the archive this restore replaced, kept as a safety copy, could not be checked (sealed),
    /// when it could not. It is listed all the same ([`RecoverySnapshot::unchecked`]), and a restore
    /// from it checks it first; the user is told now rather than when the copy is needed.
    pub previous_copy_unchecked: Option<String>,
}

/// Keyless eligibility from the files listed in a copy. Selecting a candidate still verifies it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConversationRepairSource {
    #[default]
    CheckRequired,
    MissingEvidence,
    MissingReadModel,
    Unsealed,
}

/// One verified full-archive safety snapshot the Phase-D recovery GUI can offer as a restore source.
///
/// Exists to give the recovery screen rich, keyless metadata (date / size / which op produced it /
/// whether it even opens) WITHOUT a full-DB scan, so the user picks a restore point from honest
/// information. `verified_openable` is a cheap header-only check; the authoritative keyed
/// `quick_check` runs at restore time.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RecoverySnapshot {
    #[serde(default)]
    pub data_kinds: Vec<String>,
    /// Stable identity for the FE list — the snapshot's display path.
    pub id: String,
    /// The snapshot file's path (the value a restore request echoes back).
    pub path: String,
    /// RFC 3339 creation time from the file mtime (`None` when the mtime is unreadable).
    pub created_at: Option<String>,
    /// On-disk size in bytes: every file of a native copy, the database file of an old-format one.
    pub size_bytes: u64,
    /// KEYLESS header-only openability signal (never a b-tree walk). For an encrypted snapshot
    /// this is structural-only (size); the authoritative keyed `quick_check` runs at restore. The
    /// archive a restore or an import replaced counts when it has no seal (an error while sealing
    /// it): the restore seals it first. False when its control cannot be read, so it cannot be
    /// sealed.
    pub verified_openable: bool,
    /// An archive a restore or an import replaced, kept without its seal (an error while sealing
    /// it): nothing has checked it yet. A restore from it checks it first and refuses it when that
    /// fails, so the screens say so instead of offering it as checked.
    pub unchecked: bool,
    #[serde(default)]
    pub conversations_unreadable: bool,
    #[serde(default)]
    pub conversation_repair_source: ConversationRepairSource,
    /// KEYLESS at-rest signal: the snapshot file is SQLCipher-encrypted on disk (header is a random
    /// salt, not the SQLite plaintext magic). When true the recovery UI must ask for the archive key
    /// before it can verify + restore — `verified_openable` is only a size heuristic for these.
    pub encrypted: bool,
    /// Which whole-archive rewrite produced it. A native copy of the archive a restore or an
    /// import replaced says `"restore"` or `"import"`, any other native copy `"maintenance"`; an
    /// old-format one `"rekey"`, `"reconcile"`, `"import"`, `"periodic"`, or `"unknown"` for an
    /// unexpected bucket.
    pub source_op: String,
    /// Short English fallback descriptor; the FE localizes it.
    pub label: String,
}

/// Preview payload for a checkpoint restore before execution.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotRestorePreview {
    pub snapshot_path: String,
    pub snapshot_kind: String,
    pub source_run_id: Option<i64>,
    pub source_profile_id: Option<String>,
    pub source_browser_name: Option<String>,
    pub created_at: Option<String>,
    pub reason: Option<String>,
    pub execute_supported: bool,
    pub estimated_visits: usize,
    pub estimated_urls: usize,
    pub estimated_downloads: usize,
    pub warnings: Vec<String>,
}

/// One retention bucket that can be previewed or pruned explicitly.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RetentionBucket {
    pub id: String,
    pub bytes: u64,
    pub item_count: usize,
    pub paths: Vec<String>,
}

/// One safety copy "Free up space" lists on its own, so the user picks which copies go. The newest
/// is no different: right after a restore or an import it is the archive that was replaced, as
/// big as the archive, and the user may want that space back.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RetentionCopy {
    /// The path the restore list shows it under; a prune request names it by this.
    pub path: String,
    /// The operation it was made before ([`RecoverySnapshot::source_op`]).
    pub source_op: String,
    /// When it was made, RFC 3339.
    pub created_at: Option<String>,
    /// Every file of the copy: what deleting it frees.
    pub bytes: u64,
    /// Whether a restore offers it ([`RecoverySnapshot::verified_openable`]).
    pub restorable: bool,
    /// Whether nothing has checked it yet ([`RecoverySnapshot::unchecked`]).
    pub unchecked: bool,
    #[serde(default)]
    pub conversations_unreadable: bool,
}

/// Preview payload for retention pruning.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RetentionPreview {
    /// The `snapshots` bucket is what the snapshots folder holds besides the listed copies.
    pub buckets: Vec<RetentionBucket>,
    /// The safety copies, as the restore list orders them.
    #[serde(default)]
    pub copies: Vec<RetentionCopy>,
    /// Diagnostic English prose kept only as the last-resort fallback when a
    /// warning has no matching catalog entry on the shell side.
    pub warnings: Vec<String>,
    /// Stable warning codes aligned index-for-index with [`Self::warnings`].
    ///
    /// This exists so the shell never has to match on backend English prose to
    /// localize a retention warning: a punctuation edit on the Rust side must
    /// not silently degrade translated copy back to English.
    #[serde(default)]
    pub warning_codes: Vec<String>,
}

/// Stable code for "pruning snapshots drops saved restore checkpoints".
pub const RETENTION_WARNING_SNAPSHOT_PRUNE_REMOVES_CHECKPOINTS: &str =
    "snapshot-prune-removes-checkpoints";

/// Stable code for "export pruning only touches local files".
pub const RETENTION_WARNING_EXPORT_PRUNE_LOCAL_ONLY: &str = "export-prune-local-only";

/// Request payload for retention pruning.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RetentionPruneRequest {
    pub bucket_ids: Vec<String>,
    /// Safety copies to delete, by their listed paths.
    #[serde(default)]
    pub copies: Vec<String>,
}

/// Result payload for a retention-prune execution.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RetentionPruneResult {
    pub run_id: Option<i64>,
    pub deleted_bytes: u64,
    pub deleted_files: usize,
    pub buckets: Vec<RetentionBucket>,
    pub warnings: Vec<String>,
}

/// History query contract used by archive recall and export surfaces.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryQuery {
    pub q: Option<String>,
    pub profile_id: Option<String>,
    pub browser_kind: Option<String>,
    pub domain: Option<String>,
    pub start_time_ms: Option<i64>,
    pub end_time_ms: Option<i64>,
    pub sort: Option<String>,
    pub limit: Option<u32>,
    pub page: Option<u32>,
    pub cursor: Option<String>,
    pub regex_mode: Option<bool>,
    /// `Some(false)` skips the exact match count. Paged lists need it off: the count walks every
    /// matching visit, which is seconds on a 14M-row archive.
    #[serde(default)]
    pub include_total: Option<bool>,
    /// `Some(true)` returns one row per page (URL) instead of one per visit: the page's most recent
    /// matching visit, with `visit_count` set to how many visits matched. Only applies with search
    /// text (keyword or regex); browsing without text always lists visits. Pages are read with
    /// `cursor`; `page` is ignored. Regex is scanned in chunks, so the same page can come back in a
    /// later chunk with the visits found there; add its `visit_count`s together.
    #[serde(default)]
    pub group_by_url: Option<bool>,
    /// Search text only. `Some(true)` keeps the search open after this page so `next_cursor` can
    /// read the next one; the caller pages on or releases it with `cancel_search`. Otherwise the
    /// search ends with this page and `next_cursor` is null (`has_next` still says whether more
    /// pages match): a caller that reads one page must not leave a session holding an index
    /// reader and a reader connection.
    #[serde(default)]
    pub continuation: Option<bool>,
}

impl Default for HistoryQuery {
    /// Returns the default archive recall settings used by the shell.
    fn default() -> Self {
        Self {
            q: None,
            profile_id: None,
            browser_kind: None,
            domain: None,
            start_time_ms: None,
            end_time_ms: None,
            sort: None,
            limit: Some(150),
            page: None,
            cursor: None,
            regex_mode: Some(false),
            include_total: None,
            group_by_url: None,
            continuation: None,
        }
    }
}

/// One favicon payload returned alongside a visible history row.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryFavicon {
    pub data_url: String,
}

/// A site's icon, for screens that list sites rather than visits (Insights).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteFavicon {
    pub domain: String,
    pub favicon: Option<HistoryFavicon>,
}

/// One batch favicon lookup entry used by Explorer's post-reveal icon hydration path.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryFaviconLookupEntry {
    pub profile_id: String,
    pub url: String,
    #[serde(default)]
    pub visit_time: i64,
}

/// One resolved favicon payload returned by the lazy Explorer icon lookup command.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryFaviconLookupResult {
    pub profile_id: String,
    pub url: String,
    pub visit_time: i64,
    pub favicon: Option<HistoryFavicon>,
}

/// One og:image payload returned alongside a card-mode history row.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryOgImage {
    pub data_url: String,
}

/// One batch og:image lookup entry used by the card-mode hydration path.
///
/// Unlike favicon lookup the lookup key is page-URL only — there is no
/// visit-time scoping because the og:image describes the page itself, and
/// no profile partitioning because the cache is shared across browsers.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryOgImageLookupEntry {
    pub url: String,
}

/// One resolved og:image payload returned by the lazy card-mode lookup command.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryOgImageLookupResult {
    pub url: String,
    pub og_image: Option<HistoryOgImage>,
    pub fetch_status: String,
}

/// Counts and bytes reported by the og:image storage stats command.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OgImageStorageStats {
    pub row_count: i64,
    pub blob_count: i64,
    pub total_bytes: i64,
    pub oldest_fetched_at: Option<String>,
}

/// Coverage of og:image fetching across the archive's web pages, surfaced in
/// Settings → Link previews. Raw counts only — the UI derives the percentages so
/// it can present both coverage (of all eligible pages) and the success rate (of
/// pages actually checked) honestly.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OgImageCoverageStats {
    /// Distinct HTTPS pages in the archive — the eligible denominator. Only
    /// https is counted: the fetcher never fetches http:// (it short-circuits to
    /// `parse_error`), so http pages can never carry a preview.
    pub eligible_pages: i64,
    /// Distinct HTTPS pages an og:image fetch has been attempted for.
    pub attempted_pages: i64,
    /// Pages with a successfully fetched og:image (`fetch_status = 'ok'`).
    pub pages_with_image: i64,
}

/// Cleanup mode chosen by the user. Default is `Off` — cache grows unbounded
/// and only manual "Clear cache" clears it.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema,
)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum OgImageCleanupMode {
    #[default]
    Off,
    /// Delete rows older than `max_age_days`.
    TimeTtl { max_age_days: u32 },
    /// Delete oldest-fetched rows until total bytes drop below `max_bytes`.
    SizeCap { max_bytes: u64 },
    /// Delete least-recently-shown rows until total bytes drop below `max_bytes`.
    Lru { max_bytes: u64 },
}

/// Outcome of one cleanup pass — reported back to the UI so the user sees
/// how many rows/blobs were evicted and how many bytes were reclaimed.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OgImageCleanupReport {
    pub deleted_rows: i64,
    pub deleted_blobs: i64,
    pub reclaimed_bytes: i64,
}

/// One visible visit row returned by archive recall.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: i64,
    pub profile_id: String,
    pub url: String,
    pub title: Option<String>,
    pub domain: String,
    pub favicon: Option<HistoryFavicon>,
    pub visited_at: String,
    pub visit_time: i64,
    pub duration_ms: Option<i64>,
    pub transition: Option<i64>,
    pub source_visit_id: i64,
    pub app_id: Option<String>,
    /// Capped excerpt of the matched URL's enrichment text (W-ENRICH-1, 06 §6).
    ///
    /// Populated ONLY by the lexical-search recall path, and only when the
    /// matched `search_documents` row carries non-empty enrichment text (a
    /// content-fetch summary + GitHub topics/desc). Plain browse, regex, and
    /// fuzzy-fallback rows leave this `None` so the Explorer affordance stays
    /// suppressed outside keyword search. `#[serde(default)]` keeps older
    /// payloads (and preview fixtures) that omit it deserializable.
    #[serde(default)]
    pub enrichment_excerpt: Option<String>,
    /// Set only on rows of a `group_by_url` query: how many visits to this page matched the
    /// search and filters. The row itself is the most recent of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visit_count: Option<u64>,
}

/// Paginated history-query response.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryQueryResponse {
    #[serde(default)]
    pub search_state: Option<crate::search::SearchCoverage>,
    /// Exact matching pages, or this page's size when include_total is false.
    pub total: usize,
    /// False when the caller asked for `include_total: false`.
    #[serde(default = "default_total_exact")]
    pub total_exact: bool,
    /// For `group_by_url` queries with a total: the matching visits across all `total` pages.
    /// `None` otherwise.
    #[serde(default)]
    pub total_visits: Option<usize>,
    pub items: Vec<HistoryEntry>,
    pub page: usize,
    pub page_size: usize,
    pub page_count: usize,
    pub has_previous: bool,
    pub has_next: bool,
    pub next_cursor: Option<String>,
    /// A search whose exact words matched no page: these are pages spelled close to the query.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub similar_spellings: bool,
}

fn default_total_exact() -> bool {
    true
}

impl Default for HistoryQueryResponse {
    fn default() -> Self {
        Self {
            search_state: None,
            total: 0,
            total_exact: true,
            total_visits: None,
            items: Vec::new(),
            page: 1,
            page_size: 0,
            page_count: 1,
            has_previous: false,
            has_next: false,
            next_cursor: None,
            similar_spellings: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Html,
    Markdown,
    Text,
    Jsonl,
}

impl ExportFormat {
    /// The file extension an export in this format is saved with.
    pub const fn extension(&self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Markdown => "md",
            Self::Text => "txt",
            Self::Jsonl => "jsonl",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequest {
    #[serde(default)]
    pub export_id: Option<String>,
    pub query: HistoryQuery,
    pub format: ExportFormat,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub format: ExportFormat,
    pub path: String,
    pub count: usize,
}

/// Pollable lifecycle of an export; finishing protects the durable publication barrier.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ExportState {
    Running,
    Finishing,
    Done,
    Cancelled,
    Failed,
}

/// Small in-memory snapshot shared by Tauri and the polling-only dev bridge.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportProgress {
    pub export_id: String,
    pub state: ExportState,
    pub rows_written: u64,
    /// Cached archive-wide estimate, also for filtered exports; never a pre-export COUNT(*).
    pub total_rows: Option<u64>,
    pub bytes_written: u64,
    pub started_at: String,
    pub error: Option<String>,
}
