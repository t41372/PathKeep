//! Open at login and the menu bar icon (Settings → General).
//!
//! Commands: `get_desktop_integration`, `set_launch_at_login`,
//! `set_menu_bar_icon`, each returning [`DesktopIntegration`] as the OS has it
//! after the call. "Open at login" is not stored in PathKeep's config — the OS
//! login item is the only record. The menu bar preference is stored as
//! `AppConfig::menu_bar_icon` and restored at launch.
//!
//! ## Responsibilities
//! - Launch-time setup: restore the icon, decide whether the window shows.
//! - The commands above, and keeping the icon in step with config changes.
//! - The shared state the menu reads (status line, language).
//!
//! ## Not responsible for
//! - Drawing the menu (`tray.rs`), its text (`copy.rs`), backup status
//!   bookkeeping (`status.rs`), login items (`login_item.rs`), window
//!   behaviour (`window.rs`), quitting while work runs (`quit.rs`) or the
//!   macOS menu bar's own menus (`app_menu.rs`).
//!
//! ## Failure modes
//! Background startup shows a window or loses the tray when its preference is off.
//! Tests: desktop owner_process; startup_window tests cover login visibility.
//!
//! ## Threading
//! Menu updates are dispatched to the main thread and wait for it, and they
//! run while holding [`DesktopIntegrationState`]'s lock. So that lock must
//! never be taken on the main thread after setup: the commands are async,
//! and the menu click handler hands its work to another thread.
//!
//! The tray handle itself is created and dropped only on the main thread
//! (`tray.rs`); AppKit traps when a status item is torn down anywhere else.
//! Off the main thread, ask [`icon_shown`] instead of `tray_by_id`.

#[cfg(target_os = "macos")]
mod app_menu;
mod copy;
mod login_item;
mod quit;
#[cfg(target_os = "linux")]
mod resize_edges;
mod status;
mod tray;
mod window;

use std::{sync::Mutex, time::Duration};

use serde::Serialize;
use tauri::{AppHandle, Listener, Manager, Runtime};
use vault_core::AppConfig;

use crate::{command_error::CommandError, session::SessionState};
use copy::MenuLanguage;
use status::{ArchiveReadiness, BackupStatus, read_backup_status_from_disk};
use tray::TrayMenu;

// Used by `lib.rs` and the commands, which are compiled out of unit tests.
#[cfg_attr(test, allow(unused_imports))]
pub(crate) use login_item::LAUNCHED_AT_LOGIN_ARG;
#[cfg_attr(test, allow(unused_imports))]
// For the app's commands (not built under test) and the dev bridge.
#[cfg(feature = "devtools-bridge")]
pub(crate) use status::BACKUP_PROGRESS_EVENT;
#[cfg(not(test))]
pub(crate) use status::scheduled_backup_finished;
#[cfg(any(not(test), feature = "devtools-bridge"))]
pub(crate) use status::{BackupSource, run_backup};
#[cfg(all(debug_assertions, feature = "devtools-bridge"))]
pub(crate) use tray::start_menu_bar_backup;
#[cfg_attr(test, allow(unused_imports))]
pub(crate) use window::on_window_event;
// The menu bar's menu clicks (macOS); `setup` installs the menus.
#[cfg(all(target_os = "macos", not(test)))]
pub(crate) use app_menu::on_menu_event as on_app_menu_event;
// For lib.rs's exit hook and the quit commands (the app's and the dev bridge's).
#[cfg(feature = "devtools-bridge")]
pub(crate) use quit::QUIT_REQUEST_EVENT;
#[cfg_attr(test, allow(unused_imports))]
pub(crate) use quit::{
    QuitAnswer, QuitRequest, answer_quit_request, hold_quit, preserve_before_exit, quit_request,
};
// Used by the desktop entrypoint and the single-instance owner.
#[cfg(not(test))]
pub(crate) use window::{hide_e2e_window, show_main_window};
// Startup (every build: off macOS the main window is created without the system's title bar)
// and the dev bridge use the configured main window label.
#[cfg(any(not(test), feature = "devtools-bridge"))]
pub(crate) use window::MAIN_WINDOW;

/// How often the "12 min ago" text is redrawn (no I/O).
const RELABEL_INTERVAL: Duration = Duration::from_secs(60);
/// Periodically reconcile the menu with the persisted schedule ledger.
const LEDGER_EVERY_N_RELABELS: u32 = 5;

/// State of the two Settings toggles, as the OS has it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DesktopIntegration {
    pub(crate) launch_at_login: bool,
    pub(crate) menu_bar_icon: bool,
    pub(crate) launch_at_login_supported: bool,
    pub(crate) menu_bar_icon_supported: bool,
}

/// What the menu shows. See the module header for the locking rule.
pub(crate) struct DesktopIntegrationState<R: Runtime>(Mutex<MenuState<R>>);

struct MenuState<R: Runtime> {
    menu: Option<TrayMenu<R>>,
    status: BackupStatus,
    language: MenuLanguage,
}

impl<R: Runtime> MenuState<R> {
    fn render(&self) {
        if let Some(menu) = &self.menu {
            menu.render(self.language, &self.status);
        }
    }
}

fn with_state<R: Runtime, T>(app: &AppHandle<R>, f: impl FnOnce(&mut MenuState<R>) -> T) -> T {
    if app.try_state::<DesktopIntegrationState<R>>().is_none() {
        app.manage(DesktopIntegrationState(Mutex::new(MenuState::<R> {
            menu: None,
            status: BackupStatus::default(),
            language: MenuLanguage::default(),
        })));
    }
    let state = app.state::<DesktopIntegrationState<R>>();
    let mut guard = state.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    f(&mut guard)
}

/// Applies `change` to the backup status and redraws the menu.
pub(crate) fn update_status<R: Runtime>(
    app: &AppHandle<R>,
    change: impl FnOnce(&mut BackupStatus),
) {
    with_state(app, |state| {
        change(&mut state.status);
        state.render();
    });
}

/// Whether the icon is on screen. Off the main thread, ask this rather than
/// `tray_by_id`: its handle wraps an `Rc` that is not safe to clone or drop
/// there.
fn icon_shown<R: Runtime>(app: &AppHandle<R>) -> bool {
    with_state(app, |state| state.menu.is_some())
}

/// Set once a start was refused. Nothing may open a window afterwards.
static START_REFUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn start_was_refused() -> bool {
    START_REFUSED.load(std::sync::atomic::Ordering::SeqCst)
}

pub(crate) fn restrict_to_recovery() {
    START_REFUSED.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// The recovery window owns no archive, log, scheduler, or owner service.
#[cfg(not(test))]
pub(crate) fn enter_recovery<R: Runtime>(app: &AppHandle<R>) {
    restrict_to_recovery();
    window::apply_startup_window(app, window::StartupWindow::Show);
}

pub(crate) fn archive_wiped<R: Runtime>(app: &AppHandle<R>) {
    update_status(app, |status| status.set_archive(ArchiveReadiness::NotSetUp));
}

fn menu_language(config: &AppConfig) -> MenuLanguage {
    MenuLanguage::resolve(&config.preferred_language, &vault_platform::preferred_ui_languages())
}

/// Launch-time setup, called from `lib.rs` before the window is shown.
pub(crate) fn setup<R: Runtime>(
    app: &AppHandle<R>,
    config: &AppConfig,
    launched_at_login: bool,
    background: bool,
) {
    let language = menu_language(config);
    with_state(app, |state| {
        state.language = language;
        state.status.apply_policy(&config.capture_policy);
    });
    for event in [vault_worker::data_kinds::POLICY_EVENT, "pathkeep://kind-backup-finished"] {
        let handle = app.clone();
        app.listen(event, move |_| {
            let handle = handle.clone();
            tauri::async_runtime::spawn_blocking(move || refresh_status_from_disk(&handle, None));
        });
    }
    #[cfg(target_os = "macos")]
    app_menu::install(app, language);
    let shown = (background || config.menu_bar_icon)
        && show_icon(app)
            .inspect_err(|error| log::warn!("menu bar icon: {}", error.message))
            .is_ok();
    let has_dock = cfg!(target_os = "macos");
    window::apply_startup_window(
        app,
        window::startup_window(launched_at_login || background, shown || background, has_dock),
    );
    if let Err(error) = login_item::refresh() {
        log::warn!("could not update the login item: {error:#}");
    }

    let app = app.clone();
    std::thread::spawn(move || {
        refresh_status_from_disk(&app, None);
        for tick in 1u32.. {
            std::thread::sleep(RELABEL_INTERVAL);
            if !icon_shown(&app) {
                continue;
            }
            if tick % LEDGER_EVERY_N_RELABELS == 0 {
                refresh_status_from_disk(&app, None);
            } else {
                with_state(&app, |state| state.render());
            }
        }
    });
}

/// Reads backup status from disk into the menu. Blocking; not on the main thread.
///
/// A live owner supplies the completion times of manual backups as well as scheduled
/// ones. The attempt ledger also remains available while the archive is locked.
fn refresh_status_from_disk<R: Runtime>(
    app: &AppHandle<R>,
    request_error: Option<(chrono::DateTime<chrono::Utc>, &str)>,
) {
    let include_archive =
        with_state(app, |state| state.status.archive() != ArchiveReadiness::Ready);
    let vault = app.try_state::<SessionState>().and_then(|session| session.current_vault());
    let disk = read_backup_status_from_disk(vault.as_ref(), include_archive, request_error);
    update_status(app, |status| status.apply(disk));
}

/// Keeps the menu in step after Settings saves the config: language, and the
/// icon itself if the saved value differs from what is on screen.
pub(crate) fn config_saved<R: Runtime>(app: &AppHandle<R>, config: &AppConfig) {
    let shown = icon_shown(app);
    if config.menu_bar_icon && !shown {
        if let Err(error) = show_icon(app) {
            log::warn!("menu bar icon: {}", error.message);
        }
    } else if !config.menu_bar_icon && shown {
        hide_icon(app);
    }
    let language = menu_language(config);
    let changed = with_state(app, |state| {
        state.status.apply_policy(&config.capture_policy);
        let changed = state.language != language;
        state.language = language;
        state.render();
        changed
    });
    #[cfg(target_os = "macos")]
    if changed {
        let handle = app.clone();
        if let Err(error) = app.run_on_main_thread(move || app_menu::install(&handle, language)) {
            log::warn!("could not rebuild the menu bar in the new language: {error}");
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = changed;
}

fn show_icon<R: Runtime>(app: &AppHandle<R>) -> Result<(), CommandError> {
    if icon_shown(app) {
        return Ok(());
    }
    if !vault_platform::menu_bar_icon_supported() {
        return Err(CommandError::internal(
            "This desktop has no menu bar / tray area PathKeep can use.",
        ));
    }
    let menu = tray::create(app)
        .map_err(|error| CommandError::internal(format!("creating the menu bar icon: {error}")))?;
    with_state(app, |state| {
        state.menu = Some(menu);
        state.render();
    });
    Ok(())
}

fn hide_icon<R: Runtime>(app: &AppHandle<R>) {
    with_state(app, |state| state.menu = None);
    tray::remove(app);
    // With the icon gone, a hidden window would leave no way back in.
    window::show_main_window(app);
}

/// `get_desktop_integration`. Blocking; not on the main thread.
pub(crate) fn desktop_integration<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<DesktopIntegration, CommandError> {
    Ok(DesktopIntegration {
        launch_at_login: login_item::enabled(app).map_err(|error| {
            CommandError::internal(format!("reading the login item: {error:#}"))
        })?,
        menu_bar_icon: icon_shown(app),
        launch_at_login_supported: true,
        menu_bar_icon_supported: vault_platform::menu_bar_icon_supported(),
    })
}

/// `set_launch_at_login`. Blocking; not on the main thread.
pub(crate) fn set_launch_at_login<R: Runtime>(
    app: &AppHandle<R>,
    enabled: bool,
) -> Result<DesktopIntegration, CommandError> {
    login_item::set_enabled(app, enabled)
        .map_err(|error| CommandError::internal(format!("changing the login item: {error:#}")))?;
    desktop_integration(app)
}

/// `set_menu_bar_icon`: shows or removes the icon, then saves the preference.
/// If saving fails the icon change is undone, so screen and config agree.
/// Blocking; not on the main thread.
pub(crate) fn set_menu_bar_icon<R: Runtime>(
    app: &AppHandle<R>,
    enabled: bool,
) -> Result<DesktopIntegration, CommandError> {
    let was_shown = icon_shown(app);
    if enabled {
        show_icon(app)?;
    } else {
        hide_icon(app);
    }
    if let Err(error) = save_menu_bar_icon(enabled) {
        if was_shown && !enabled {
            let _ = show_icon(app);
        } else if !was_shown && enabled {
            hide_icon(app);
        }
        return Err(CommandError::internal(format!("saving the menu bar setting: {error:#}")));
    }
    desktop_integration(app)
}

fn save_menu_bar_icon(enabled: bool) -> anyhow::Result<()> {
    let paths = vault_core::project_paths()?;
    let control = vault_core::ControlGate::acquire(&paths);
    let mut config = vault_core::load_config(&paths)?;
    if config.menu_bar_icon != enabled {
        config.menu_bar_icon = enabled;
        vault_core::save_config(&control, &config)?;
    }
    Ok(())
}
