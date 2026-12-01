//! Backup status for the menu bar and completion events for the window.
//!
//! Window and menu backups update the status through [`run_backup`]. When a
//! scheduled request finishes in the owner, the menu reads the outcome from
//! the schedule ledger and the window is notified, including on a due skip.
//! At launch, the archive and ledger restore the last known backup status.
//!
//! ## Responsibilities
//! - Keep the backup status the menu shows.
//! - Run a backup with progress events, a finished event and status updates.
//!
//! ## Not responsible for
//! - The backup itself (`vault-worker`), or drawing the menu (`tray.rs`).

use chrono::{DateTime, Utc};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use vault_core::{DataKind, KindState};

use super::copy::StatusLine;
use crate::{command_error::CommandError, worker_bridge};

/// Event carrying backup progress (existing contract, see `backup-progress.ts`).
pub(crate) const BACKUP_PROGRESS_EVENT: &str = "pathkeep://backup-progress";
/// Lets a window refresh when a backup finishes elsewhere in the app.
pub(crate) const BACKUP_FINISHED_EVENT: &str = "pathkeep://backup-finished";

/// Who started a backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum BackupSource {
    /// The window (`run_backup_now`).
    App,
    /// "Back up now" in the menu bar menu.
    MenuBar,
    /// The OS scheduler woke the worker with `backup --due-only`.
    Schedule,
}

/// Payload of [`BACKUP_FINISHED_EVENT`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BackupFinished {
    pub(crate) source: BackupSource,
    pub(crate) report: Option<vault_core::BackupReport>,
    pub(crate) error: Option<CommandError>,
    pub(crate) scheduled_attention_kinds: Vec<vault_core::DataKind>,
}

/// Whether the archive exists and could be read the last time we looked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ArchiveReadiness {
    NotSetUp,
    Ready,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy)]
struct Attention {
    kind: Option<DataKind>,
    at: DateTime<Utc>,
    partial: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct BackupStatus {
    running: usize,
    successes: BTreeMap<DataKind, DateTime<Utc>>,
    disabled: BTreeSet<DataKind>,
    local_failures: BTreeMap<Option<DataKind>, Attention>,
    scheduled_attention: Vec<Attention>,
    archive: ArchiveReadiness,
}

impl BackupStatus {
    fn latest_success(&self) -> Option<DateTime<Utc>> {
        self.successes
            .iter()
            .filter(|(kind, _)| !self.disabled.contains(*kind))
            .map(|(_, at)| *at)
            .max()
    }

    fn unresolved(&self, issue: &Attention) -> bool {
        match issue.kind {
            Some(kind) => {
                !self.disabled.contains(&kind)
                    && self.successes.get(&kind).is_none_or(|at| *at < issue.at)
            }
            None => self.latest_success().is_none_or(|at| at < issue.at),
        }
    }

    pub(crate) fn line(&self) -> StatusLine {
        if self.running > 0 {
            return StatusLine::BackingUp;
        }
        let mut pending = [None, Some(DataKind::Browsing), Some(DataKind::AgentHistory)]
            .into_iter()
            .filter_map(|kind| {
                self.scheduled_attention
                    .iter()
                    .filter(|issue| issue.kind == kind)
                    .chain(self.local_failures.get(&kind))
                    .max_by_key(|issue| issue.at)
                    .filter(|issue| self.unresolved(issue))
            })
            .collect::<Vec<_>>();
        if let Some(first) = pending.first() {
            let kind = first.kind.filter(|_| pending.iter().all(|issue| issue.kind == first.kind));
            return if pending.iter().all(|issue| issue.partial) {
                StatusLine::Partial(kind)
            } else {
                StatusLine::Failed(kind)
            };
        }
        if let Some(at) = self.latest_success() {
            return StatusLine::BackedUp(at);
        }
        match self.archive {
            ArchiveReadiness::NotSetUp => StatusLine::NotSetUp,
            ArchiveReadiness::Ready => StatusLine::NeverBackedUp,
            ArchiveReadiness::Unknown => StatusLine::Unknown,
        }
    }

    /// "Back up now" is offered unless a backup is running or there is no archive yet.
    pub(crate) fn can_back_up(&self) -> bool {
        self.running == 0 && self.archive != ArchiveReadiness::NotSetUp
    }

    pub(crate) fn started(&mut self) {
        self.running += 1;
    }

    fn finished(&mut self, status: &str, at: DateTime<Utc>) {
        self.running = self.running.saturating_sub(1);
        if status == "success" {
            self.record_success(DataKind::Browsing, at);
            self.archive = ArchiveReadiness::Ready;
        } else if status != "skipped" {
            self.record_incomplete(Attention {
                kind: Some(DataKind::Browsing),
                at,
                partial: status == "partial",
            });
        }
    }

    fn record_success(&mut self, kind: DataKind, at: DateTime<Utc>) {
        let latest = self.successes.entry(kind).or_insert(at);
        *latest = (*latest).max(at);
    }

    fn record_incomplete(&mut self, issue: Attention) {
        let latest = self.local_failures.entry(issue.kind).or_insert(issue);
        if issue.at >= latest.at {
            *latest = issue;
        }
    }

    pub(super) fn apply_policy(&mut self, policy: &vault_core::CapturePolicy) {
        self.disabled = [DataKind::Browsing, DataKind::AgentHistory]
            .into_iter()
            .filter(|&kind| policy.state(kind) == KindState::Off)
            .collect();
    }

    pub(crate) fn apply(&mut self, disk: DiskStatus) {
        if let Some(archive) = disk.archive {
            self.set_archive(archive);
        }
        if let Some(policy) = disk.policy {
            self.apply_policy(&policy);
        }
        if let Some(attention) = disk.scheduled_attention {
            self.scheduled_attention = attention;
        }
        for (kind, at) in disk.successes {
            self.record_success(kind, at);
        }
        if let Some(issue) = disk.owner_failure {
            self.record_incomplete(issue);
        }
        if let Some(issue) = disk.browsing_failure {
            self.record_incomplete(issue);
        }
    }

    pub(crate) fn archive(&self) -> ArchiveReadiness {
        self.archive
    }

    pub(crate) fn set_archive(&mut self, archive: ArchiveReadiness) {
        self.archive = archive;
    }
}

/// What the archive and the scheduled-backup ledger say about backups.
#[derive(Debug, Default)]
pub(crate) struct DiskStatus {
    archive: Option<ArchiveReadiness>,
    successes: Vec<(DataKind, DateTime<Utc>)>,
    browsing_failure: Option<Attention>,
    scheduled_attention: Option<Vec<Attention>>,
    owner_failure: Option<Attention>,
    policy: Option<vault_core::CapturePolicy>,
}

/// Reads the archive's backups and the scheduled-backup ledger. Blocking I/O; call it off the
/// main thread.
pub(crate) fn read_backup_status_from_disk(
    vault: Option<&vault_core::Vault>,
    include_archive: bool,
    request_error: Option<(DateTime<Utc>, &str)>,
) -> DiskStatus {
    let mut disk = DiskStatus {
        owner_failure: request_error.map(|_| Attention {
            kind: None,
            at: Utc::now(),
            partial: false,
        }),
        ..Default::default()
    };
    let Ok(paths) = vault_core::project_paths() else {
        return disk;
    };
    let Ok(config) = vault_core::load_config(&paths) else {
        return disk;
    };
    let browsing = vault.filter(|_| config.capture_policy.browsing != KindState::Off);
    if include_archive || vault.is_some() {
        match browsing.map(vault_core::archive_status).transpose().map(|status| {
            status.unwrap_or_else(|| vault_core::archive_availability(&paths, &config))
        }) {
            Ok(status) if !status.initialized => disk.archive = Some(ArchiveReadiness::NotSetUp),
            Ok(status) if vault.is_some() => {
                disk.archive = Some(ArchiveReadiness::Ready);
                if let Some(at) = status.last_successful_backup_at.as_deref().and_then(parse_time) {
                    disk.successes.push((DataKind::Browsing, at));
                }
                if let Some(Ok(Some((at, outcome)))) =
                    browsing.map(vault_core::last_finished_backup)
                    && outcome != "success"
                    && let Some(at) = parse_time(&at)
                {
                    disk.browsing_failure = Some(Attention {
                        kind: Some(DataKind::Browsing),
                        at,
                        partial: outcome == "partial",
                    });
                }
            }
            _ => disk.archive = Some(ArchiveReadiness::Unknown),
        }
    }
    if config.capture_policy.agent_history != KindState::Off
        && let Some(vault) = vault
        && let Ok(Some(at)) = vault_worker::data_kinds::backups::due_anchor(vault)
    {
        disk.successes.push((DataKind::AgentHistory, at));
    }
    // No wake time changes what is read here.
    if let Ok(ledger) = vault_core::load_schedule_attempt_ledger(
        &paths,
        config.schedule_check_interval_hours as f64,
        None,
    ) {
        if ledger.last_success_by_kind.is_empty()
            && let Some(at) = ledger.last_success_at.as_deref().and_then(parse_time)
        {
            disk.successes.push((DataKind::Browsing, at));
        }
        disk.successes.extend(
            ledger
                .last_success_by_kind
                .iter()
                .filter_map(|(&kind, at)| Some((kind, parse_time(at)?))),
        );
        disk.scheduled_attention = Some(
            ledger
                .health_issues
                .iter()
                .filter_map(|issue| {
                    let partial = match issue.code.as_str() {
                        "latest-attempt-incomplete" => true,
                        "latest-attempt-failed" | "worker-interrupted" => false,
                        _ => return None,
                    };
                    let id = issue.related_attempt_id.as_ref()?;
                    let attempt = ledger.attempts.iter().find(|a| &a.id == id)?;
                    let at =
                        parse_time(attempt.finished_at.as_deref().unwrap_or(&attempt.started_at))?;
                    Some(Attention { kind: issue.kind, at, partial })
                })
                .collect(),
        );
        // A finalised kind already owns its error. Keep the unscoped menu
        // failure only for a request whose terminal evidence could not be written.
        if let Some((started, message)) = request_error
            && ledger.attempts.iter().any(|attempt| {
                attempt.finished_at.is_some()
                    && attempt.detail.as_deref() == Some(message)
                    && parse_time(&attempt.started_at).is_some_and(|at| at >= started)
            })
        {
            disk.owner_failure = None;
        }
    }
    disk.policy = Some(config.capture_policy);
    disk
}

fn parse_time(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value).ok().map(|time| time.with_timezone(&Utc))
}

/// Called on the owner request thread after the worker has finalized the attempt.
/// The ledger accounts for both browsing and conversation backups. An error
/// can precede even the ledger write, so show it directly in the menu.
pub(crate) fn scheduled_backup_finished<R: Runtime>(
    app: &AppHandle<R>,
    started: DateTime<Utc>,
    error: Option<&vault_owner_ipc::RpcError>,
) {
    super::refresh_status_from_disk(app, error.map(|err| (started, err.message.as_str())));
    let _ = app.emit(
        BACKUP_FINISHED_EVENT,
        BackupFinished {
            source: BackupSource::Schedule,
            scheduled_attention_kinds: super::with_state(app, |s| {
                s.status
                    .scheduled_attention
                    .iter()
                    .filter(|a| s.status.unresolved(a))
                    .filter_map(|a| a.kind)
                    .collect()
            }),
            report: None,
            error: error.map(|e| CommandError::classified(e.message.clone())),
        },
    );
}

/// Runs one backup with progress events, updates the menu bar status, and
/// announces the result with [`BACKUP_FINISHED_EVENT`]. Blocking; call it off
/// the main thread.
pub(crate) fn run_backup<R: Runtime>(
    app: &AppHandle<R>,
    source: BackupSource,
    due_only: bool,
    kind_specific: bool,
) -> Result<vault_core::BackupReport, CommandError> {
    super::update_status(app, BackupStatus::started);
    let session = app.state::<crate::session::SessionState>();
    if matches!(source, BackupSource::MenuBar)
        && let Err(error) = vault_worker::data_kinds::backups::start_shared(&session, false)
    {
        log::warn!("Menu-bar conversation backup failed: {error:#}");
    }
    let result = worker_bridge::run_backup_now_impl(due_only, kind_specific, &session, |event| {
        let _ = app.emit(BACKUP_PROGRESS_EVENT, &event);
    });
    let outcome = match &result {
        Ok(report) if report.due_skipped => "skipped",
        Ok(report) => report.run.as_ref().map_or("failed", |run| run.status.as_str()),
        Err(_) => "failed",
    };
    let finished_at = result
        .as_ref()
        .ok()
        .and_then(|r| r.run.as_ref())
        .and_then(|run| run.finished_at.as_deref())
        .and_then(parse_time)
        .unwrap_or_else(Utc::now);
    super::update_status(app, |status| status.finished(outcome, finished_at));
    let _ = app.emit(
        BACKUP_FINISHED_EVENT,
        BackupFinished {
            source,
            scheduled_attention_kinds: vec![],
            report: result.as_ref().ok().cloned(),
            error: result.as_ref().err().cloned(),
        },
    );
    result
}

#[cfg(test)]
mod tests {
    //! What the menu says after a restart, read from a real archive and scheduled-backup ledger.
    //! Ways it can fail: a backup that saved only part, after the last one that saved everything,
    //! reads as "backed up" at the older time (a profile Safari never lets PathKeep read makes
    //! every backup partial, so the menu says "Never backed up" for good); a scheduled backup's
    //! outcome is never seen, as those backups do not go through `run_backup`; an older
    //! incomplete backup hides a newer success.
    use super::*;
    use crate::test_support::{PROJECT_ROOT_OVERRIDE_ENV, lock_env};
    use vault_core::ScheduledBackupAttemptOutcome::{Partial, Success};

    #[test]
    fn tray_attention_uses_the_enabled_kinds_own_success_time() {
        let mut status = BackupStatus::default();
        let failed = parse_time("2026-12-01T01:00:00Z").unwrap();
        let later = parse_time("2026-12-01T02:00:00Z").unwrap();
        status.scheduled_attention.push(Attention {
            kind: Some(DataKind::AgentHistory),
            at: failed,
            partial: true,
        });
        status.finished("success", later);
        assert_eq!(status.line(), StatusLine::Partial(Some(DataKind::AgentHistory)));
        let says = |language| super::super::copy::status_text(language, &status.line(), later);
        assert_eq!(
            says(super::super::copy::MenuLanguage::En),
            "Agent conversations: backup incomplete"
        );
        assert_eq!(says(super::super::copy::MenuLanguage::ZhTw), "Agent 對話備份未完成");
        let mut policy =
            vault_core::CapturePolicy { agent_history: KindState::Off, ..Default::default() };
        status.apply_policy(&policy);
        assert_eq!(status.line(), StatusLine::BackedUp(later));
        policy.agent_history = KindState::On;
        status.apply_policy(&policy);
        status.record_success(DataKind::AgentHistory, later);
        assert_eq!(status.line(), StatusLine::BackedUp(later));
    }

    fn after_restart(vault: &vault_core::Vault) -> StatusLine {
        let mut status = BackupStatus::default();
        status.apply(read_backup_status_from_disk(Some(vault), true, None));
        status.line()
    }

    #[test]
    fn after_a_restart_the_menu_says_how_the_newest_backup_ended() {
        let _env = lock_env();
        let root = tempfile::tempdir().unwrap();
        unsafe { std::env::set_var(PROJECT_ROOT_OVERRIDE_ENV, root.path()) };
        let paths = vault_core::project_paths().unwrap();
        let config = vault_core::AppConfig { initialized: true, ..Default::default() };
        vault_core::save_config(&vault_core::ControlGate::acquire(&paths), &config).unwrap();
        let vault = vault_core::Vault::open(paths.clone(), config, None).unwrap();
        vault
            .store()
            .write(vault_store::Db::Archive, vault_store::Priority::Interactive, |s| {
                for (finished, status) in
                    [("2026-10-31T10:00:00Z", "success"), ("2026-10-31T11:00:00Z", "partial")]
                {
                    s.execute(
                        "INSERT INTO runs(run_type,trigger,started_at,finished_at,status)
                         VALUES('backup','manual',?1,?1,?2)",
                        vault_store::params![finished, status],
                    )?;
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(
            after_restart(&vault),
            StatusLine::Partial(Some(DataKind::Browsing)),
            "the archive's newest run"
        );

        let scheduled = |outcome| {
            vault_core::ScheduleAttemptRecorder::begin(&paths)
                .unwrap()
                .finish(outcome, None, None, None)
                .unwrap()
        };
        scheduled(Success);
        assert!(matches!(after_restart(&vault), StatusLine::BackedUp(_)), "a newer success");
        scheduled(Partial);
        assert_eq!(after_restart(&vault), StatusLine::Partial(None), "a scheduled backup's");
    }
}
