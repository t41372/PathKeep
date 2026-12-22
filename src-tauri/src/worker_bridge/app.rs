//! Worker-bridge helpers for app bootstrap and session controls.

use crate::command_error::CommandError;
use crate::{
    PRODUCT_DISPLAY_NAME,
    session::{SessionState, update_session_key},
};
use vault_core::{AppConfig, SetAppLockPasscodeRequest, UnlockAppSessionRequest};

use super::worker_result;

/// Builds the immutable desktop build-info payload.
pub(crate) fn app_build_info_impl() -> vault_core::AppBuildInfo {
    vault_core::AppBuildInfo {
        product_name: PRODUCT_DISPLAY_NAME.to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        git_commit_short: option_env!("BHB_GIT_COMMIT_SHORT").unwrap_or("unknown").to_string(),
        git_commit_full: option_env!("BHB_GIT_COMMIT_FULL").unwrap_or("unknown").to_string(),
        git_dirty: option_env!("BHB_GIT_DIRTY").unwrap_or("false") == "true",
    }
}

/// Loads the current worker-composed desktop snapshot.
pub(crate) fn app_snapshot_impl(
    state: &SessionState,
) -> Result<vault_core::AppSnapshot, CommandError> {
    let key = state.get_key()?;
    let vault = state.current_vault();
    worker_result(vault_worker::app_snapshot_with_vault(vault.as_ref(), key.as_deref()))
}

#[cfg_attr(test, allow(dead_code))]
/// Lists what "Delete all data" would remove.
pub(crate) fn preview_wipe_all_data_impl() -> Result<vault_core::WipePreview, CommandError> {
    worker_result(vault_worker::preview_data_wipe())
}

#[cfg_attr(test, allow(dead_code))]
/// Deletes all PathKeep data and forgets the session's archive key, which now opens nothing.
pub(crate) fn wipe_all_data_impl(
    confirmation: &str,
    state: &SessionState,
) -> Result<vault_core::WipeReport, CommandError> {
    let report = worker_result(state.wipe(confirmation))?;
    update_session_key(state, None)?;
    Ok(report)
}

/// Persists app config and returns the refreshed snapshot.
///
/// `base_config` is the snapshot the caller edited. When present, the worker
/// applies only the caller's delta so a stale full config cannot erase a
/// preference that landed after the caller took its snapshot; `None` keeps the
/// full-replace semantics non-UI callers (which have no shell snapshot) want.
pub(crate) fn save_config_with_base_impl(
    config: AppConfig,
    base_config: Option<AppConfig>,
    state: &SessionState,
) -> Result<vault_core::AppSnapshot, CommandError> {
    let was_paused = vault_core::project_paths()
        .and_then(|paths| vault_core::load_config(&paths))
        .map(|saved| saved.ai.job_queue_paused)
        .ok();
    let snapshot = super::data_kinds::settings_result(vault_worker::save_user_config_with_vault(
        state.current_vault().as_ref(),
        &config,
        base_config.as_ref(),
        state.get_key()?.as_deref(),
    ))?;
    if was_paused != Some(snapshot.config.ai.job_queue_paused) {
        state.notify_queue_controls_changed();
    }
    Ok(snapshot)
}

/// Caches a session-only database key in the in-process Tauri state.
pub(crate) fn set_session_database_key_impl(
    database_key: String,
    state: &SessionState,
) -> Result<(), CommandError> {
    Ok(update_session_key(state, Some(database_key))?)
}

/// Clears the session-only database key from the in-process Tauri state.
pub(crate) fn clear_session_database_key_impl(state: &SessionState) -> Result<(), CommandError> {
    worker_result(state.close_vault())
}
#[cfg_attr(test, allow(dead_code))]
/// Loads the current App Lock status from the worker layer.
pub(crate) fn app_lock_status_impl() -> Result<vault_core::AppLockStatus, CommandError> {
    worker_result(vault_worker::load_app_lock_status())
}

#[cfg_attr(test, allow(dead_code))]
/// Configures the App Lock passcode and returns the updated lock state.
pub(crate) fn set_app_lock_passcode_impl(
    request: SetAppLockPasscodeRequest,
) -> Result<vault_core::AppLockStatus, CommandError> {
    worker_result(vault_worker::configure_app_lock_passcode(&request))
}

#[cfg_attr(test, allow(dead_code))]
/// Removes the App Lock passcode and returns the updated lock state.
pub(crate) fn clear_app_lock_passcode_impl() -> Result<vault_core::AppLockStatus, CommandError> {
    worker_result(vault_worker::remove_app_lock_passcode())
}

#[cfg_attr(test, allow(dead_code))]
/// Locks the current UI session for the supplied reason, if any.
pub(crate) fn lock_app_session_impl(
    reason: Option<String>,
) -> Result<vault_core::AppLockStatus, CommandError> {
    let status = worker_result(vault_worker::lock_app_ui_session(reason.as_deref()))?;
    Ok(status)
}

#[cfg_attr(test, allow(dead_code))]
/// Unlocks the current UI session through the worker contract.
pub(crate) fn unlock_app_session_impl(
    request: UnlockAppSessionRequest,
    state: &SessionState,
) -> Result<vault_core::AppLockStatus, CommandError> {
    let status = worker_result(vault_worker::unlock_app_ui_session(&request))?;
    state.resume_page_summaries();
    Ok(status)
}
