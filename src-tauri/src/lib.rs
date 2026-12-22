//! Responsibilities: desktop entrypoint, process wiring and commands including index pause.
//! Not responsible for: storage implementation or worker business operations.
//! Failure modes: clients enter GUI setup; second instances open databases; startup
//! listeners precede ownership. Tests: owner_process and desktop-bridge tests.
//!
//! This crate is the outermost backend boundary for the Tauri desktop app. It
//! decides whether the process should boot the GUI shell or run the worker CLI,
//! installs global plugins such as logging and updates, and wires the Tauri
//! command surface to the lower-level worker bridge.
//!
//! Important invariants from the accepted docs:
//!
//! - Tauri commands are transport glue, not the source of truth for archive or
//!   AI behavior.
//! - The worker CLI stays behaviorally aligned with the desktop command
//!   surface, so local automation and tests do not get a different backend.
//! - App Lock session setup happens before the renderer starts issuing archive
//!   reads.

#[cfg(any(not(test), feature = "devtools-bridge"))]
mod archive_access;
mod command_error;
mod commands;
#[cfg_attr(test, allow(dead_code))]
mod desktop_integration;
#[cfg(feature = "devtools-bridge")]
mod dev_ipc_bridge;
// In test builds the Tauri command layer is compiled out, so the wrappers only it calls go unused.
#[cfg_attr(test, allow(dead_code))]
mod file_manager;
mod idle_exit;
#[cfg(not(test))]
mod owner;
mod session;
#[cfg(test)]
mod test_support;
mod updater;
// Same for the worker bridge: most of it is called only by the command layer.
#[cfg_attr(test, allow(dead_code))]
mod worker_bridge;

use anyhow::Result;
#[cfg(not(test))]
use commands::*;
#[cfg(not(test))]
use session::SessionState;
use std::io::Write;
#[cfg(not(test))]
use tauri_plugin_log::{RotationStrategy, Target, TargetKind, TimezoneStrategy};

const PRODUCT_DISPLAY_NAME: &str = "PathKeep";

/// Launches the desktop process in either GUI or `--worker` mode.
pub fn entrypoint() -> Result<()> {
    let arguments = std::env::args().collect::<Vec<_>>();
    let payload = run_with_arguments(&arguments)?;
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    write_payload(&mut handle, payload)
}

/// Routes process arguments to the worker CLI or the GUI shell.
fn run_with_arguments(arguments: &[String]) -> Result<Option<String>> {
    if arguments.get(1).map(String::as_str) == Some("--worker") {
        return vault_worker::run_worker_cli(&arguments[2..]).map(Some);
    }
    run_app()?;
    Ok(None)
}

/// Writes a worker-mode JSON payload to stdout when one exists.
fn write_payload<W: Write>(writer: &mut W, payload: Option<String>) -> Result<()> {
    if let Some(payload) = payload {
        writeln!(writer, "{payload}")?;
    }
    Ok(())
}

#[cfg(not(test))]
/// Boots the desktop shell, installs plugins, and registers the command facade.
fn run_app() -> Result<()> {
    let session_state = SessionState::default();
    #[cfg(feature = "devtools-bridge")]
    let dev_bridge_state = session_state.clone();

    let opening_session = session_state.clone();
    let launched_at_login =
        std::env::args().any(|argument| argument == desktop_integration::LAUNCHED_AT_LOGIN_ARG);
    let background = std::env::args().any(|argument| argument == "--background");
    let launches = owner::LaunchState::default();
    let owner_session = session_state.clone();
    let mut context = tauri::generate_context!();
    let hide_e2e_window = desktop_integration::hide_e2e_window();
    for window in &mut context.config_mut().app.windows {
        if hide_e2e_window {
            window.visible = false;
            window.focus = false;
        }
        if background {
            window.create = false;
        }
        // Off macOS the app draws its own window buttons (`desktop_integration/window.rs`), so the
        // window is created without the system's title bar. Turned off after creation instead,
        // KWin on Wayland kept drawing its own title bar above the app's buttons.
        if cfg!(not(target_os = "macos")) && window.label == desktop_integration::MAIN_WINDOW {
            window.decorations = false;
        }
        #[cfg(debug_assertions)]
        if window.label == desktop_integration::MAIN_WINDOW
            && std::env::var("PATHKEEP_TEST_NO_MAIN_WINDOW").as_deref() == Ok("1")
        {
            window.create = false;
        }
    }
    // Isolate single-instance routing by user/data root, including test archives.
    // The persisted product paths still come exclusively from vault_core.
    let paths = vault_core::project_paths()?;
    // Decided before anything is created, locked, logged, recovered or unlocked in the data
    // folder. An archive this build may not use is left exactly as it was found: started in the
    // background the process exits with the reason, started by a person it says why and quits.
    let refusal = vault_core::admission::inspect(&paths.app_root).err();
    let handoff = vault_core::maintenance::rollback::pending(&paths.app_root);
    let missing = if refusal.is_none() {
        vault_core::maintenance::control_recovery::missing_released_store(&paths)?
    } else {
        None
    };
    let restricted = missing.is_some()
        || refusal.is_some()
        || !matches!(handoff, Ok(None))
        || std::env::args().any(|a| a == "--archive-recovery")
        || vault_worker::legacy_wipe_needs_confirmation(&paths);
    if restricted && background {
        if let Some(file) = &missing {
            anyhow::bail!("archive-store-missing: {}", file.display());
        }
        if handoff?.is_some() {
            anyhow::bail!(
                "archive-handoff-choice-required: choose whether to rejoin saved conversations"
            );
        }
        return Err(refusal.map(anyhow::Error::from).unwrap_or_else(|| {
            anyhow::anyhow!("archive-wipe-confirmation-required: confirm the unfinished deletion")
        }));
    }
    context.config_mut().identifier = vault_owner_ipc::instance_identifier(&paths.app_root);
    let builder = tauri::Builder::default().manage(launches.clone());
    // A refused start is not "the running PathKeep" for this data folder. If it were, a newer
    // build started while the dialog is still open would hand over to it and show nothing.
    let builder = if !restricted {
        builder.plugin(tauri_plugin_single_instance::init(owner::handoff))
    } else {
        builder
    };
    let builder = builder.plugin(tauri_plugin_dialog::init());
    // ⌘Q asks before quitting while work runs; AppKit's own Quit cannot. `desktop_integration`
    // installs the menus at setup, in the app's language (`app_menu.rs`).
    #[cfg(target_os = "macos")]
    let builder = builder
        .activate_ignoring_other_apps(!hide_e2e_window)
        .enable_macos_default_menu(false)
        .on_menu_event(desktop_integration::on_app_menu_event);
    // macOS writes its own login LaunchAgent; see `vault_platform::login_item`.
    #[cfg(not(target_os = "macos"))]
    let builder = builder.plugin(
        tauri_plugin_autostart::Builder::new()
            .app_name(vault_build::CURRENT.identity().autostart_name)
            .arg(desktop_integration::LAUNCHED_AT_LOGIN_ARG)
            .build(),
    );
    let app = builder
        .setup(move |app| {
            if vault_build::CURRENT.is_distribution() {
                app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            }
            if restricted {
                desktop_integration::enter_recovery(app.handle());
                #[cfg(feature = "devtools-bridge")]
                if let Some(bridge) = dev_ipc_bridge::maybe_launch(dev_bridge_state.clone())? {
                    bridge.attach_app(app.handle().clone()).map_err(tauri::Error::Anyhow)?;
                }
                return Ok(());
            }
            let paths = vault_core::project_paths().map_err(tauri::Error::Anyhow)?;
            let owner_lock = std::sync::Arc::new(vault_store::OwnerLock::acquire(&paths.app_root)
                .map_err(anyhow::Error::from).map_err(tauri::Error::Anyhow)?);
            owner_session.reserve_owner(owner_lock.clone());
            vault_core::config::ensure_paths(&paths).map_err(tauri::Error::Anyhow)?;
            install_panic_hook(&paths);
            app.handle().plugin(build_logging_plugin(&paths))?;
            // With the logger at Debug, Turso's per-page spans would otherwise each ask it.
            vault_store::route_engine_diagnostics_to_log();
            let conversation_events=app.handle().clone();
            vault_worker::data_kinds::backups::register_recovery_events(&owner_session,std::sync::Arc::new(move |name,payload|{
                let _=tauri::Emitter::emit(&conversation_events,name,payload);
            }));
            let index_events = app.handle().clone();
            let upgrade_events=app.handle().clone();
            vault_core::register_archive_upgrade_listener(move |event| {
                use tauri::Emitter;
                if let Err(error)=upgrade_events.emit(vault_core::ARCHIVE_UPGRADE_EVENT,&event) {
                    log::warn!("Could not report archive upgrade progress: {error}");
                }
            });
            vault_worker::register_ai_index_job_ended_listener(move |event| {
                use tauri::Emitter;
                if let Err(error) = index_events.emit(vault_core::AI_INDEX_JOB_ENDED_EVENT, &event) {
                    log::warn!("Could not emit AI index job end: {error}");
                }
            }).map_err(tauri::Error::Anyhow)?;
            // Before the archive opens: an app started from Finder may only open 256 files.
            match vault_platform::raise_open_file_limit() {
                Ok(limit) => log::info!("open-file limit: {limit}"),
                Err(error) => log::warn!("could not raise the open-file limit: {error}"),
            }
            // Before anything reads the config: a wipe the user confirmed but a crash cut short
            // is finished now. A failure is logged, not fatal; onboarding retries it.
            if let Err(error) = vault_worker::finish_interrupted_data_wipe() {
                log::error!(target: "pathkeep::data_wipe", "could not finish an interrupted data wipe: {error:#}");
            }
            // The control is read again, now under the owner lock. An archive that became
            // unusable since the first look is still not opened.
            let mut config = match vault_core::load_config(&paths) {
                Ok(config) => config,
                Err(error) => match error.downcast::<vault_core::admission::Refusal>() {
                    Ok(refusal) => {
                        if background { return Err(Box::new(refusal)); }
                        desktop_integration::enter_recovery(app.handle());
                        return Ok(());
                    }
                    Err(error) => return Err(tauri::Error::Anyhow(error).into()),
                },
            };
            vault_core::hydrate_app_lock_config(&paths, &mut config)
                .map_err(tauri::Error::Anyhow)?;
            vault_core::initialize_app_lock_session(&paths, &config)
                .map_err(tauri::Error::Anyhow)?;
            if config.initialized { opening_session.begin_startup(); }
            use tauri::Manager;
            // Bind before opening databases. Connected clients wait on the session,
            // so the client's connection deadline never limits a slow first open.
            let startup_windows = if background || launched_at_login {0} else {app.webview_windows().len()};
            let activity = std::sync::Arc::new(idle_exit::Activity::default());
            match owner::OwnerService::start(
                app.handle().clone(), &paths.app_root, owner_lock, launches,
                background, startup_windows, activity.clone(),
            ) {
                Ok(service) => { app.manage(service); }
                Err(error) => {
                    opening_session.abort_startup(format!("owner-endpoint-unavailable: {error:#}"));
                    owner::startup_failure(app.handle(),&paths,&format!("{error:#}"));
                    return Ok(());
                }
            }
            if config.initialized {
                tauri::async_runtime::spawn_blocking(move || {
                    if let Err(error)=opening_session.finish_startup() {log::warn!("archive awaits unlock: {error}");}
                });
            }
            desktop_integration::setup(app.handle(), &config, launched_at_login, background);
            // Started by a scheduled backup, the CLI or MCP: leave once that work is done.
            if background {
                idle_exit::watch(app.handle().clone(), owner_session, activity);
            }
            #[cfg(feature = "devtools-bridge")]
            let dev_bridge_handle = dev_ipc_bridge::maybe_launch(dev_bridge_state.clone())?;
            #[cfg(feature = "devtools-bridge")]
            if let Some(bridge) = &dev_bridge_handle {
                bridge.attach_app(app.handle().clone()).map_err(tauri::Error::Anyhow)?;
            }
            Ok(())
        })
        .manage(session_state)
        .on_window_event(desktop_integration::on_window_event)
        .invoke_handler({
            let dispatch: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
            enable_agent_history,
            start_backup,
            list_archive_runs,
            get_archive_run,
            list_background_tasks,
            get_task_summary,
            control_background_task,
            list_agent_sources,
            search_agent_conversations,
            find_in_agent_conversation,
            export_agent_conversation,
            cancel_agent_export,
            save_onboarding_choices,
            get_agent_viewer_preferences,
            get_agent_semantic_index,
            review_semantic_indexes,
            delete_semantic_indexes,
            preview_free_semantic_index,
            free_semantic_index,
            preview_free_agent_semantic_index,
            free_agent_semantic_index,
            control_agent_semantic_index,
            set_agent_viewer_preferences,
            get_agent_insights,
            get_agent_insights_preferences,
            set_agent_insights_preferences,
            list_agent_projects,
            get_agent_project,
            list_agent_project_suggestions,
            edit_agent_project,
            query_agent_palette,
            list_agent_conversations,
            get_agent_conversation_counts,
            get_agent_conversation,
            get_agent_conversation_info,
            read_agent_conversation_window,
            list_agent_conversation_branches,
            read_agent_record,
            read_agent_attachment,
            edit_agent_conversation,
            get_agent_overview,
            retry_agent_store,
            preview_archive_safety_copy,
            create_archive_safety_copy,
            preview_agent_history_repair,
            repair_agent_history,
            dismiss_agent_hint,
            list_data_kinds,
            set_data_kind_state,
            get_agent_settings,
            update_agent_sources,
            detect_data_sources,
            preview_agent_sources,
            cancel_agent_read,
            repair_archive_control, restart_after_archive_recovery,
            preview_archive_rollback, prepare_archive_rollback, resolve_archive_handoff,
            get_archive_access, get_storage_volume, take_wipe_notice, confirm_interrupted_wipe,
            app_build_info,
            app_snapshot,
            app_lock_status,
            save_config,
            preview_wipe_all_data,
            wipe_all_data,
            initialize_archive,
            assess_archive_upgrade,
            preview_rekey_archive,
            rekey_archive,
            reconcile_archive_encryption,
            preview_snapshot_restore,
            run_snapshot_restore,
            list_recovery_snapshots,
            run_full_archive_restore,
            preview_retention_prune,
            run_retention_prune,
            set_session_database_key,
            clear_session_database_key,
            set_app_lock_passcode,
            clear_app_lock_passcode,
            lock_app_session,
            unlock_app_session,
            run_backup_now,
            query_history,
            start_search,
            next_search_page,
            cancel_search,
            search_indexer_state,
            load_history_favicons,
            load_site_favicons,
            load_history_og_images,
            mark_og_images_shown,
            trigger_og_image_refetch,
            get_og_image_storage_stats,
            get_og_image_coverage_stats,
            clear_og_image_cache,
            run_og_image_cleanup,
            get_url_annotation,
            set_url_notes,
            replace_url_tags,
            list_url_annotations,
            search_url_annotations,
            set_star,
            unset_star,
            get_star_status,
            list_stars,
            get_star_counts,
            list_conversation_imports, undo_conversation_import,
            export_app_data,
            get_maintenance_progress,
            cancel_maintenance,
            preview_app_data_import,
            apply_app_data_import,
            load_dashboard_snapshot,
            load_source_stats,
            load_mcp_queries,
            load_recent_runs,
            load_import_batches,
            get_url_detail,
            get_related_pages,
            get_similar_searches,
            get_search_groups,
            load_audit_run_detail,
            export_history,
            get_export_progress,
            cancel_export,
            inspect_takeout,
            import_takeout,
            stop_import,
            inspect_browser_history,
            import_browser_history,
            preview_import_batch,
            revert_import_batch,
            restore_import_batch,
            preview_schedule,
            apply_schedule,
            remove_schedule,
            repair_schedule,
            schedule_status,
            doctor_report,
            repair_health,
            preview_clear_derived_intelligence,
            clear_derived_intelligence,
            keyring_status,
            keyring_get_database_key,
            unlock_archive_from_keychain,
            keyring_store_database_key,
            keyring_clear_database_key,
            store_ai_provider_api_key,
            clear_ai_provider_api_key,
            test_ai_provider_connection,
            list_ai_provider_models,
            load_ai_queue_status,
            list_ai_jobs,
            list_intelligence_jobs,
            run_ai_queue_jobs,
            replay_ai_job,
            cancel_ai_job,
            pause_ai_job,
            build_ai_index,
            reset_ai_index_build,
            estimate_reembed,
            search_ai_history,
            end_ai_history_search,
            ai_chat_send,
            ai_chat_cancel,
            ai_chat_context,
            download_static_embedding_model,
            get_model_download_state,
            cancel_ai_embedding_model_download,
            save_ai_conversation,
            list_ai_conversations,
            list_ai_messages,
            load_ai_conversation,
            delete_ai_conversation,
            rename_ai_conversation,
            export_ai_conversation,
            cancel_page_summaries,
            get_content_fetch_settings,
            set_content_fetch_settings,
            list_visit_enrichment,
            content_fetch_now,
            enqueue_content_fetch_working_set,
            run_core_intelligence_now,
            queue_core_intelligence_rebuild,
            set_site_category,
            get_insights_time_zone,
            get_sessions,
            get_session_detail,
            get_search_trails,
            get_trail_detail,
            get_navigation_path,
            get_hub_pages,
            get_search_engine_ranking,
            list_search_engine_rules,
            upsert_search_engine_rule,
            delete_search_engine_rule,
            get_top_search_concepts,
            get_frequent_searches,
            get_search_queries,
            get_query_families,
            get_search_families,
            get_query_family_detail,
            get_top_sites,
            get_sites_in_category,
            get_domain_trend,
            get_refind_pages,
            get_refind_page_detail,
            explain_refind,
            explain_entity,
            get_activity_mix,
            get_activity_mix_trend,
            get_digest_summary,
            get_intelligence_primary_overview,
            get_intelligence_secondary_overview,
            get_stable_sources,
            get_search_effectiveness,
            get_friction_signals,
            get_reopened_investigations,
            get_domain_deep_dive,
            get_day_insights,
            get_browsing_rhythm,
            get_discovery_trend,
            get_intelligence_embed_cards,
            get_intelligence_widget_snapshot,
            get_intelligence_public_snapshot,
            preview_intelligence_local_host,
            build_intelligence_local_host,
            get_on_this_day,
            get_breadth_index,
            get_habit_patterns,
            get_interrupted_habits,
            get_path_flows,
            get_observed_interactions,
            get_compare_sets,
            get_compare_set_detail,
            get_multi_browser_diff,
            load_intelligence_runtime,
            retry_intelligence_job,
            cancel_intelligence_job,
            preview_ai_integrations,
            record_frontend_error,
            open_path_in_file_manager,
            reveal_file,
            open_external_url,
            open_visited_page,
            system_clock,
            reveal_logs,
            check_for_app_update,
            download_and_install_app_update,
            relaunch_after_update,
            get_desktop_integration,
            set_launch_at_login,
            set_menu_bar_icon,
            get_quit_request,
            answer_quit_request
        ];
            move |invoke: tauri::ipc::Invoke<tauri::Wry>| {
                if desktop_integration::start_was_refused() && !archive_access::recovery_command(invoke.message.command()) {
                    invoke.resolver.reject(command_error::CommandError::recovery_only());
                    true
                } else { dispatch(invoke) }
            }
        })
        .build(context)?;
    #[cfg(target_os = "macos")]
    let app = {
        let mut app = app;
        if hide_e2e_window {
            // Tao applies the activation policy when its event loop starts, before Tauri setup.
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
        }
        app
    };
    app.run(|app, event| match event {
        // Every `AppHandle::exit` (the menu bar icon's and ⌘Q's Quit) and the last window
        // closing: running work gets its question first. An update's restart is not held.
        tauri::RunEvent::ExitRequested { code, api, .. }
            if code != Some(tauri::RESTART_EXIT_CODE) && desktop_integration::hold_quit(app) =>
        {
            api.prevent_exit();
        }
        tauri::RunEvent::ExitRequested { code, api, .. }
            if code != Some(tauri::RESTART_EXIT_CODE)
                && desktop_integration::preserve_before_exit(app, code) =>
        {
            api.prevent_exit();
        }
        // Clicking the Dock icon brings back a window hidden to the menu bar.
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen { .. } => desktop_integration::show_main_window(app),
        _ => {}
    });
    Ok(())
}

#[cfg(test)]
/// Test stub that avoids constructing a real Tauri runtime.
fn run_app() -> Result<()> {
    Ok(())
}

#[cfg(not(test))]
/// Builds the rotating frontend/Rust log sinks used by the desktop app.
fn build_logging_plugin<R: tauri::Runtime>(
    paths: &vault_core::ProjectPaths,
) -> tauri::plugin::TauriPlugin<R> {
    let frontend_logs = paths.logs_dir.clone();
    let rust_logs = paths.logs_dir.clone();

    tauri_plugin_log::Builder::new()
        .clear_targets()
        .level(tauri_plugin_log::log::LevelFilter::Info)
        .level_for("pathkeep_desktop", tauri_plugin_log::log::LevelFilter::Debug)
        .level_for("vault_core", tauri_plugin_log::log::LevelFilter::Debug)
        .level_for("vault_worker", tauri_plugin_log::log::LevelFilter::Debug)
        // Every segment flush, merge and file delete is an INFO line: a search index build
        // filled rust.log with them and pushed the app's own lines out of the rotation.
        .level_for("tantivy", tauri_plugin_log::log::LevelFilter::Warn)
        // The HTML parser warns "foster parenting not implemented" for many of the pages whose
        // text is fetched, dozens of times a second: on 2026-11-13 those were the only lines
        // left in rust.log, which keeps five files of 40 KB.
        .level_for("html5ever", tauri_plugin_log::log::LevelFilter::Error)
        .rotation_strategy(RotationStrategy::KeepSome(5))
        .timezone_strategy(TimezoneStrategy::UseLocal)
        .target(
            Target::new(TargetKind::Folder { path: rust_logs, file_name: Some("rust".into()) })
                .filter(|metadata| {
                    !metadata.target().starts_with(tauri_plugin_log::WEBVIEW_TARGET)
                }),
        )
        .target(
            Target::new(TargetKind::Folder {
                path: frontend_logs,
                file_name: Some("frontend".into()),
            })
            .filter(|metadata| metadata.target().starts_with(tauri_plugin_log::WEBVIEW_TARGET)),
        )
        .target(Target::new(TargetKind::Webview))
        .build()
}

#[cfg(not(test))]
/// Installs a one-time panic hook that persists Rust crash reports to disk.
fn install_panic_hook(paths: &vault_core::ProjectPaths) {
    use std::sync::OnceLock;

    static PANIC_HOOK_INSTALLED: OnceLock<()> = OnceLock::new();
    if PANIC_HOOK_INSTALLED.get().is_some() {
        return;
    }

    let panic_paths = paths.clone();
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        match vault_core::record_rust_panic(&panic_paths, panic_info) {
            Ok(summary) => {
                log::error!(
                    target: "crash",
                    "Captured rust panic at {}: {}",
                    summary.path,
                    summary.message
                );
            }
            Err(error) => {
                eprintln!("PathKeep failed to persist a panic report: {error:#}");
            }
        }
        previous_hook(panic_info);
    }));
    let _ = PANIC_HOOK_INSTALLED.set(());
}
