//! Responsibilities: reserve app ownership before startup and serve worker clients.
//! Not responsible for: database implementation, IPC framing or drawing windows.
//! Failure modes: second instance acquires lock; handoff loses arguments or foregrounds
//! background work; endpoint starts before session setup. Tests: owner_process.rs.
use crate::session::SessionState;
use std::{
    path::Path,
    sync::{Arc, Mutex},
};
use tauri::{AppHandle, Manager, Runtime};

#[derive(Clone, Default)]
pub(crate) struct LaunchState(Arc<Mutex<Vec<String>>>);

/// Single-instance callbacks run before the app setup closure in the losing process.
pub(crate) fn handoff<R: Runtime>(app: &AppHandle<R>, arguments: Vec<String>, _cwd: String) {
    let background = arguments.iter().any(|arg| {
        arg == "--background" || arg == crate::desktop_integration::LAUNCHED_AT_LOGIN_ARG
    });
    *app.state::<LaunchState>().0.lock().expect("launch state") = arguments;
    if !background {
        let app = app.clone();
        let handle = app.clone();
        let _ =
            app.run_on_main_thread(move || crate::desktop_integration::show_main_window(&handle));
    }
}

/// Retained in app state for its whole lifetime. Server joins before lock release.
pub(crate) struct OwnerService {
    _server: vault_owner_ipc::Server,
    _lock: Arc<vault_store::OwnerLock>,
}
impl OwnerService {
    pub(crate) fn start<R: Runtime>(
        app: AppHandle<R>,
        root: &Path,
        lock: Arc<vault_store::OwnerLock>,
        launches: LaunchState,
        background: bool,
        startup_windows: usize,
        activity: std::sync::Arc<crate::idle_exit::Activity>,
    ) -> anyhow::Result<Self> {
        let operation_lock = lock.clone();
        let server = vault_owner_ipc::Server::start(root, move |request, progress| {
            let _ownership = &operation_lock;
            let _request = activity.begin();
            let ping = request.method == "ping";
            let scheduled = (request.method == "backup"
                && request.params == serde_json::json!({ "dueOnly": true }))
            .then(chrono::Utc::now);
            let session = app.state::<SessionState>();
            let result =
                vault_worker::owner_requests::dispatch_with_session(request, progress, &session);
            if let Some(started) = scheduled {
                crate::desktop_integration::scheduled_backup_finished(
                    &app,
                    started,
                    result.as_ref().err(),
                );
            }
            let mut result = result?;
            if ping {
                result["background"] = background.into();
                result["startupWindows"] = startup_windows.into();
                result["lastLaunchArguments"] =
                    serde_json::json!(*launches.0.lock().expect("launch state"));
            }
            Ok(result)
        })?;
        Ok(Self { _server: server, _lock: lock })
    }
}

/// A failed endpoint cannot serve scheduled work. Show its diagnostic before exit.
pub(crate) fn startup_failure<R: Runtime>(
    app: &AppHandle<R>,
    paths: &vault_core::ProjectPaths,
    reason: &str,
) {
    use std::io::Write;
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    log::error!("owner endpoint unavailable: {reason}");
    let logged = (|| -> std::io::Result<()> {
        let mut file =
            std::fs::OpenOptions::new().create(true).append(true).open(&paths.rust_log_path)?;
        writeln!(file, "owner endpoint unavailable: {reason}")?;
        file.sync_all()
    })();
    if let Err(error) = logged {
        log::error!("could not persist startup diagnostic: {error}");
    }
    let exit = app.clone();
    app.dialog()
        .message(reason)
        .title("PathKeep")
        .kind(MessageDialogKind::Error)
        .show(move |_| exit.exit(1));
}
