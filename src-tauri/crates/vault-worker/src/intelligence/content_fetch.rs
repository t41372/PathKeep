//! Own the single page-summary worker and its wakeups. A hold on one host
//! must leave other hosts runnable. The core owns consent, ranking and storage.

use crate::context::load_unlocked_config;
use crate::job_runtime::{WorkerPool, maybe_spawn_worker_pool, worker_stopped};
use anyhow::Result;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};
use vault_core::{
    AppConfig, AppSnapshot, ContentFetchNowRequest, ContentFetchNowResult, ContentFetchSettings,
    VisitEnrichmentRecord, advance_content_fetch,
    content_fetch_schedule_eta_secs as core_content_fetch_schedule_eta_secs,
    content_fetch_settings as core_content_fetch_settings,
    enqueue_content_fetch_now as core_enqueue_content_fetch_now,
    enqueue_content_fetch_working_set as core_enqueue_content_fetch_working_set,
    list_visit_enrichment as core_list_visit_enrichment,
};

/// Single-worker content-fetch lane counter (LOW concurrency, 06 §5).
pub(super) static CONTENT_FETCH_WORKERS: WorkerPool = WorkerPool::new();

/// A status read is observational. The archive and control transitions own wakeups.
pub fn content_fetch_settings(vault: &vault_core::Vault) -> Result<ContentFetchSettings> {
    let config = load_unlocked_config(vault.paths())?;
    core_content_fetch_settings(&vault.with_config(config))
}

/// Persists the content-fetch consent settings (master switch + per-extractor + per-domain) and, when
/// turning the master switch ON, kicks the working-set enqueue + drain so fetching starts immediately.
///
/// Returns a fresh [`AppSnapshot`] so the shell sees the updated config. Writing the config is the
/// consent gate: nothing is fetched until `enabled` is true here (and persisted).
pub fn set_content_fetch_settings(
    vault: &vault_core::Vault,
    settings: &ContentFetchSettings,
) -> Result<AppSnapshot> {
    let read = load_unlocked_config(vault.paths())?;
    let mut config = read.clone();
    config.ai.content_fetch_enabled = settings.enabled;
    config.ai.content_fetch_extractors = settings.extractors.clone();
    config.ai.content_fetch_domains = settings.domains.clone();
    // Only these three, onto the control as it is when the save holds its gate.
    crate::app::save_user_config_with_vault(Some(vault), &config, Some(&read), None)
}

/// Apply the saved change even when it came through the general settings command.
pub(crate) fn reconcile_content_fetch(
    vault: &vault_core::Vault,
    before: &AppConfig,
    after: &AppConfig,
) -> Result<()> {
    let enabled = after.ai.content_fetch_enabled;
    if before.ai.content_fetch_enabled && !enabled {
        return cancel_page_summaries(vault);
    }
    if !enabled {
        return Ok(());
    }
    if !before.ai.content_fetch_enabled {
        core_enqueue_content_fetch_working_set(&vault.with_config(after.clone()), 512)?;
    }
    if !before.ai.content_fetch_enabled || before.ai.job_queue_paused != after.ai.job_queue_paused {
        maybe_spawn_content_fetch_drain(vault, after);
    }
    Ok(())
}

/// Prepare the same queue for normal startup, restore and move-file import.
/// A new batch and deletion of the retired queue can proceed together.
pub(crate) fn open_page_summaries(vault: &vault_core::Vault) {
    if let Err(error) = vault_core::prepare_page_summary_backlog(vault) {
        if vault.store().is_open() {
            eprintln!("Could not select page summaries: {error:#}");
        }
        return;
    }
    // The user may have paused or resumed while the archive was being scored.
    if let Ok(config) = vault_core::load_config(vault.paths()) {
        maybe_spawn_content_fetch_drain(vault, &config);
    }
    finish_cleanup(vault);
}

fn finish_cleanup(vault: &vault_core::Vault) {
    if let Err(error) = vault_core::finish_page_summary_backlog(vault)
        && vault.store().is_open()
    {
        eprintln!("Could not finish page summary cleanup: {error:#}");
    }
}

/// End the pass without revoking consent for visits from subsequent backups.
pub fn cancel_page_summaries(vault: &vault_core::Vault) -> Result<()> {
    let config = load_unlocked_config(vault.paths())?;
    vault_core::cancel_page_summaries(vault)?;
    let owner = vault.clone();
    std::thread::Builder::new()
        .name("page-summary-cleanup".into())
        .spawn(move || finish_cleanup(&owner))?;
    if CONTENT_FETCH_WORKERS.active() > 0 {
        maybe_spawn_content_fetch_drain(vault, &config);
    }
    Ok(())
}

/// Lists the stored content enrichment for one visit/history id (the detail-panel read, 06 §6).
pub fn list_visit_enrichment(
    vault: &vault_core::Vault,
    history_id: i64,
) -> Result<Vec<VisitEnrichmentRecord>> {
    let _config = load_unlocked_config(vault.paths())?;
    core_list_visit_enrichment(vault, history_id)
}

/// Triggers the manual "fetch now" PME for one URL, then starts the drain so it runs promptly.
pub fn content_fetch_now(
    vault: &vault_core::Vault,
    request: &ContentFetchNowRequest,
) -> Result<ContentFetchNowResult> {
    let config = load_unlocked_config(vault.paths())?;
    let result = core_enqueue_content_fetch_now(&vault.with_config(config.clone()), request)?;
    if result.state == "queued" {
        maybe_spawn_content_fetch_drain(vault, &config);
    }
    Ok(result)
}

/// Enqueues the prioritized working set for content fetch (the 06 §5 bulk hook) + starts the drain.
///
/// Returns the number of jobs enqueued. A no-op (returns 0) when the master switch is off.
pub fn enqueue_content_fetch_working_set(vault: &vault_core::Vault, limit: usize) -> Result<usize> {
    let config = load_unlocked_config(vault.paths())?;
    let enqueued =
        core_enqueue_content_fetch_working_set(&vault.with_config(config.clone()), limit)?;
    if enqueued > 0 {
        maybe_spawn_content_fetch_drain(vault, &config);
    }
    Ok(enqueued)
}

// A wake can carry a different owner after a restore or reopen. The pool
// retries its closure on a concurrent wake, so take the latest handle each pass.
static REQUESTED: Mutex<Option<vault_core::Vault>> = Mutex::new(None);

pub(crate) fn maybe_spawn_content_fetch_drain(vault: &vault_core::Vault, config: &AppConfig) {
    if (!config.ai.content_fetch_enabled || config.ai.job_queue_paused)
        && CONTENT_FETCH_WORKERS.active() == 0
    {
        return;
    }
    *REQUESTED.lock().unwrap() = Some(vault.clone());
    maybe_spawn_worker_pool("pathkeep-content-fetch", &CONTENT_FETCH_WORKERS, 1, || {
        let Some(vault) = REQUESTED.lock().unwrap().take() else {
            return;
        };
        if let Err(error) = drain(&vault) {
            eprintln!("PathKeep could not drain content-fetch work: {error:#}");
        }
    });
}

fn interrupted(vault: &vault_core::Vault) -> bool {
    worker_stopped() || !vault.store().is_open() || REQUESTED.lock().unwrap().is_some()
}

/// A newly eligible site, a control change or a replacement archive breaks a
/// deferred wait. No query or queue write runs during the wait itself.
fn drain(vault: &vault_core::Vault) -> Result<()> {
    // Scan pre-archive offers once per wake, never once per fetched page.
    let mut reoffer = true;
    while !interrupted(vault) {
        let Ok(config) = load_unlocked_config(vault.paths()) else {
            break;
        };
        if !config.initialized || !config.ai.content_fetch_enabled || config.ai.job_queue_paused {
            break;
        }
        let current = vault.with_config(config);
        if reoffer {
            vault_core::reoffer_archived_candidates(&current)?;
            reoffer = false;
            continue;
        }
        if advance_content_fetch(&current)? {
            continue;
        }
        let Some(seconds) = core_content_fetch_schedule_eta_secs(&current)? else {
            break;
        };
        let until = Instant::now() + Duration::from_secs(seconds);
        while !interrupted(vault) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(100)));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{PROJECT_ROOT_OVERRIDE_ENV, lock_env, restore_env_var};
    use vault_core::{ArchiveMode, ContentFetchNowRequest, Vault};

    struct Fixture {
        vault: Vault,
        previous: Option<std::ffi::OsString>,
        _guard: crate::tests::EnvGuard,
    }
    impl Fixture {
        fn new(config: AppConfig) -> Self {
            let guard = lock_env();
            let vault = Vault::open_temp().unwrap().with_config(config);
            vault_core::save_config(
                &vault_core::ControlGate::acquire(vault.paths()),
                vault.config(),
            )
            .unwrap();
            let previous = std::env::var_os(PROJECT_ROOT_OVERRIDE_ENV);
            unsafe {
                std::env::set_var(PROJECT_ROOT_OVERRIDE_ENV, &vault.paths().app_root);
            }
            Self { vault, previous, _guard: guard }
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            restore_env_var(PROJECT_ROOT_OVERRIDE_ENV, self.previous.as_deref());
        }
    }
    fn consenting_config() -> AppConfig {
        let mut config = AppConfig {
            initialized: true,
            archive_mode: ArchiveMode::Plaintext,
            ..Default::default()
        };
        config.ai.content_fetch_enabled = true;
        config
    }
    fn request(url: &str) -> ContentFetchNowRequest {
        ContentFetchNowRequest { history_id: None, profile_id: None, url: url.into(), title: None }
    }
    #[test]
    fn with_content_fetch_off_nothing_is_queued() {
        let mut config = consenting_config();
        config.ai.content_fetch_enabled = false;
        config.ai.job_queue_paused = true;
        let fixture = Fixture::new(config);
        let vault = &fixture.vault;
        let off = content_fetch_settings(vault).unwrap();
        assert!(!off.enabled);
        assert_eq!(off.queued_jobs, 0);
        assert_eq!(
            content_fetch_now(vault, &request("https://github.com/o/r")).unwrap().state,
            "disabled"
        );
        assert_eq!(enqueue_content_fetch_working_set(vault, 10).unwrap(), 0);
        assert_eq!(content_fetch_settings(vault).unwrap().queued_jobs, 0);
    }
}

#[cfg(test)]
use vault_core::drain_one_content_fetch_job;
#[cfg(test)]
mod page_summaries;
