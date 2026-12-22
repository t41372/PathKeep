//! Tauri commands for app bootstrap and session controls.

#[cfg(not(test))]
use super::blocking::run_blocking_command;
#[cfg(not(test))]
use crate::command_error::CommandError;
#[cfg(not(test))]
use crate::{session::SessionState, worker_bridge};
#[cfg(not(test))]
use tauri::State;

#[cfg(not(test))]
#[tauri::command]
/// Returns immutable build metadata shown in About/diagnostics surfaces.
///
/// Pure in-memory metadata (no I/O), so it stays a synchronous command.
pub(crate) fn app_build_info() -> vault_core::AppBuildInfo {
    worker_bridge::app_build_info_impl()
}

#[cfg(not(test))]
#[tauri::command]
/// Loads the desktop snapshot used to hydrate the shell after startup, off the UI thread.
///
/// Reads config + archive state from SQLite, so it runs on the blocking pool to avoid freezing the
/// WebView thread during startup hydration.
pub(crate) async fn app_snapshot(
    state: State<'_, SessionState>,
) -> Result<vault_core::AppSnapshot, CommandError> {
    let key_state = state.inner().clone();
    run_blocking_command("app_snapshot", move || worker_bridge::app_snapshot_impl(&key_state)).await
}

#[cfg(not(test))]
#[tauri::command]
/// Persists user config changes and returns the refreshed desktop snapshot, off the UI thread.
///
/// Also brings the menu bar menu in line with the saved config (language, icon on/off).
pub(crate) async fn save_config(
    app: tauri::AppHandle,
    config: vault_core::AppConfig,
    base_config: Option<vault_core::AppConfig>,
    state: State<'_, SessionState>,
) -> Result<vault_core::AppSnapshot, CommandError> {
    let key_state = state.inner().clone();
    run_blocking_command("save_config", move || {
        let snapshot = worker_bridge::save_config_with_base_impl(config, base_config, &key_state)?;
        crate::desktop_integration::config_saved(&app, &snapshot.config);
        Ok(snapshot)
    })
    .await
}

#[cfg(not(test))]
#[tauri::command]
/// Lists what "Delete all data" would remove, with sizes, off the UI thread.
pub(crate) async fn preview_wipe_all_data() -> Result<vault_core::WipePreview, CommandError> {
    run_blocking_command("preview_wipe_all_data", worker_bridge::preview_wipe_all_data_impl).await
}

#[cfg(not(test))]
#[tauri::command]
/// Deletes all PathKeep data once `confirmation` is the literal word "DELETE", off the UI thread.
/// The next `app_snapshot` reports the app as not initialized. The report says whether an
/// installed automatic backup was removed, or why it could not be.
pub(crate) async fn wipe_all_data(
    app: tauri::AppHandle,
    confirmation: String,
    state: State<'_, SessionState>,
) -> Result<vault_core::WipeReport, CommandError> {
    let session = state.inner().clone();
    run_blocking_command("wipe_all_data", move || {
        let report = worker_bridge::wipe_all_data_impl(&confirmation, &session)?;
        crate::desktop_integration::archive_wiped(&app);
        Ok(report)
    })
    .await
}

#[cfg(not(test))]
#[tauri::command]
/// Stores a session-only archive key without touching native keyrings.
pub(crate) async fn set_session_database_key(
    database_key: String,
    state: State<'_, SessionState>,
) -> Result<(), CommandError> {
    let session = state.inner().clone();
    run_blocking_command("set_session_database_key", move || {
        worker_bridge::set_session_database_key_impl(database_key, &session)
    })
    .await
}

#[cfg(not(test))]
#[tauri::command]
/// Clears the transient session database key cached by the desktop process.
pub(crate) async fn clear_session_database_key(
    state: State<'_, SessionState>,
) -> Result<(), CommandError> {
    let session = state.inner().clone();
    run_blocking_command("clear_session_database_key", move || {
        worker_bridge::clear_session_database_key_impl(&session)
    })
    .await
}

#[cfg(not(test))]
#[tauri::command]
/// Returns the current App Lock session status, off the UI thread.
///
/// Reads the lock-state file from disk, so it runs on the blocking pool.
pub(crate) async fn app_lock_status() -> Result<vault_core::AppLockStatus, CommandError> {
    run_blocking_command("app_lock_status", worker_bridge::app_lock_status_impl).await
}

#[cfg(not(test))]
#[tauri::command]
/// Configures or rotates the App Lock passcode for future UI sessions, off the UI thread.
///
/// Runs the passcode KDF and writes the lock secret — both blocking work that must stay off the
/// WebView thread.
pub(crate) async fn set_app_lock_passcode(
    request: vault_core::SetAppLockPasscodeRequest,
) -> Result<vault_core::AppLockStatus, CommandError> {
    run_blocking_command("set_app_lock_passcode", move || {
        worker_bridge::set_app_lock_passcode_impl(request)
    })
    .await
}

#[cfg(not(test))]
#[tauri::command]
/// Removes the App Lock passcode and returns the updated lock status, off the UI thread.
pub(crate) async fn clear_app_lock_passcode() -> Result<vault_core::AppLockStatus, CommandError> {
    run_blocking_command("clear_app_lock_passcode", worker_bridge::clear_app_lock_passcode_impl)
        .await
}

#[cfg(not(test))]
#[tauri::command]
/// Locks the current UI session without changing archive encryption state, off the UI thread.
pub(crate) async fn lock_app_session(
    reason: Option<String>,
) -> Result<vault_core::AppLockStatus, CommandError> {
    run_blocking_command("lock_app_session", move || worker_bridge::lock_app_session_impl(reason))
        .await
}

#[cfg(not(test))]
#[tauri::command]
/// Attempts to unlock the current UI session with the provided credentials, off the UI thread.
///
/// Verifies the passcode via the KDF (deliberately expensive), so it must run on the blocking pool.
pub(crate) async fn unlock_app_session(
    request: vault_core::UnlockAppSessionRequest,
    state: State<'_, SessionState>,
) -> Result<vault_core::AppLockStatus, CommandError> {
    let session = state.inner().clone();
    run_blocking_command("unlock_app_session", move || {
        worker_bridge::unlock_app_session_impl(request, &session)
    })
    .await
}

#[cfg(not(test))]
#[tauri::command]
pub(crate) async fn get_archive_access(
    state: State<'_, SessionState>,
) -> Result<crate::archive_access::Access, CommandError> {
    let session = state.inner().clone();
    run_blocking_command("get_archive_access", move || crate::archive_access::access(&session))
        .await
}

#[cfg(not(test))]
#[tauri::command]
pub(crate) async fn get_storage_volume(
    folder: Option<std::path::PathBuf>,
) -> Result<serde_json::Value, CommandError> {
    run_blocking_command("get_storage_volume", move || {
        crate::archive_access::storage_volume(folder)
    })
    .await
}

#[cfg(not(test))]
#[tauri::command]
pub(crate) async fn confirm_interrupted_wipe(confirmation: String) -> Result<bool, CommandError> {
    run_blocking_command("confirm_interrupted_wipe", move || {
        vault_worker::confirm_interrupted_wipe(&confirmation)
            .map_err(|e| CommandError::from_backend(&e))
    })
    .await
}

#[cfg(not(test))]
#[tauri::command]
pub(crate) fn take_wipe_notice()
-> Result<Vec<vault_core::maintenance::notices::RecoveryNotice>, CommandError> {
    crate::archive_access::notices()
}

#[cfg(not(test))]
#[tauri::command]
pub(crate) async fn repair_archive_control(
    state: State<'_, SessionState>,
    repair: crate::archive_access::Repair,
    current_password: Option<String>,
) -> Result<(), CommandError> {
    let session = state.inner().clone();
    run_blocking_command("repair_archive_control", move || {
        crate::archive_access::repair(&session, repair, current_password)
    })
    .await
}

#[cfg(not(test))]
#[tauri::command]
pub(crate) fn restart_after_archive_recovery(app: tauri::AppHandle) {
    app.request_restart();
}
