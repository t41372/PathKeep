//! Failure modes: payload drift, cancelled maintenance reported as successful or progress blocked
//! behind SQL work.
//!
//! Command dispatcher for the dev-only IPC bridge.
//!
//! Responsibilities:
//!
//! - Map desktop commands, including index pause, to their worker bridge adapters.
//! - Decode command payload DTOs without changing the browser automation JSON shape.
//! - Keep updater and file-manager calls inside the desktop facade boundary.
//!
//! Not responsible for:
//!
//! - Starting the localhost HTTP listener or configuring CORS.
//! - Defining payload DTO field names.
//! - Exposing a production remote-control API.
//!
//! ## Dependencies
//!
//! - Parent bridge state for the live app handle and session key.
//! - `worker_bridge` for the real desktop command implementations.
//! - `file_manager` / `updater` for desktop-layer helpers that do not belong in `vault-worker`.
//!
//! ## Performance notes
//!
//! Dispatch only decodes small command envelopes, and runs on the blocking pool
//! (`router::bridge_invoke`), so a long command here holds up nothing else.

use crate::command_error::CommandError;
use crate::{desktop_integration, file_manager, session::session_key, updater, worker_bridge};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use vault_core::{
    AiChatSendRequest, AiIndexRequest, AiProviderConnectionTestRequest, AiSearchRequest,
    CategoryFilteredDateRangeRequest, CompareSetDetailRequest, CoreIntelligenceRebuildRequest,
    DayInsightsRequest, DomainDeepDiveRequest, DomainTrendRequest, EntityExplanationRequest,
    ExplainRefindRequest, FrequentSearchesRequest, FrontendErrorReportRequest,
    GranularityDateRangeRequest, IntelligenceEmbedCardsRequest, IntelligenceLocalHostRequest,
    ListAgentConversationsRequest, PagedDateRangeRequest, PathFlowRequest, ProfileScopedRequest,
    QueryFamilyDetailRequest, RefindPageDetailRequest, RefindPagesRequest,
    RenameAgentConversationRequest, RetentionPruneRequest, SaveAgentConversationRequest,
    ScopedDateRangeRequest, SearchEffectivenessRequest, SearchEngineRuleInput,
    SearchQueryListRequest, SearchTrailQueryRequest, SetAppLockPasscodeRequest,
    SnapshotRestoreRequest, TopSearchConceptsRequest, TopSitesRequest, UnlockAppSessionRequest,
};
use vault_worker::RekeyRequest;

use super::{DevIpcAppHandle, DevIpcBridgeState, payloads::*};

/// Calls the mirrored desktop command while preserving the production command names.
///
/// `command` must be one of the existing Tauri command strings exposed through
/// the devtools bridge. `payload` is decoded into the same request wrapper used
/// by that command; unknown commands and serde failures return the JSON error
/// text expected by the router-level envelope.
pub(in crate::dev_ipc_bridge) async fn dispatch_command(
    state: &DevIpcBridgeState,
    command: &str,
    payload: Value,
) -> Result<Value, CommandError> {
    if crate::desktop_integration::start_was_refused()
        && !crate::archive_access::recovery_command(command)
    {
        return Err(CommandError::recovery_only());
    }
    macro_rules! json_value {
        ($value:expr) => {
            to_json_value($value)
        };
    }

    if matches!(
        command,
        "start_search" | "next_search_page" | "cancel_search" | "search_indexer_state"
    ) {
        return super::search::dispatch(state, command, payload).await;
    }
    // Debug builds only: quits the way the close button (`window`) or ⌘Q and the menu bar icon's
    // Quit (`app`) do, through the same handlers, because a browser cannot press either.
    #[cfg(debug_assertions)]
    if command == "debug_request_quit" {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "kebab-case")]
        enum Via {
            Window,
            App,
        }
        #[derive(serde::Deserialize)]
        struct Request {
            via: Via,
        }
        let Request { via } = parse_payload::<Request>(payload)?;
        let app = require_app_handle(state)?;
        match via {
            Via::Window => {
                use tauri::Manager;
                let window = app
                    .get_webview_window(desktop_integration::MAIN_WINDOW)
                    .ok_or_else(|| CommandError::internal("There is no window to close."))?;
                window.close().map_err(|error| CommandError::internal(error.to_string()))?;
            }
            Via::App => app.exit(0),
        }
        return Ok(Value::Null);
    }
    // A browser cannot click the native menu bar icon's "Back up now" item.
    #[cfg(debug_assertions)]
    if command == "debug_menu_bar_backup" {
        desktop_integration::start_menu_bar_backup(require_app_handle(state)?);
        return Ok(Value::Null);
    }
    #[cfg(debug_assertions)]
    if command == "debug_set_search_indexer_paused" {
        #[derive(serde::Deserialize)]
        struct Paused {
            paused: bool,
        }
        let Paused { paused } = parse_payload::<Paused>(payload)?;
        worker_bridge::debug_set_search_indexer_paused_impl(&state.session, paused)?;
        return Ok(Value::Null);
    }
    #[cfg(debug_assertions)]
    if command == "debug_hold_similar_spellings" {
        #[derive(serde::Deserialize)]
        struct Held {
            held: bool,
        }
        let Held { held } = parse_payload::<Held>(payload)?;
        worker_bridge::debug_hold_similar_spellings_impl(&state.session, held)?;
        return Ok(Value::Null);
    }
    #[cfg(debug_assertions)]
    if command == "debug_semantic_index_manifest" {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Named {
            provider_id: String,
            model: String,
            name: String,
        }
        let Named { provider_id, model, name } = parse_payload::<Named>(payload)?;
        let manifest = worker_bridge::debug_semantic_index_manifest_impl(
            &state.session,
            &provider_id,
            &model,
            &name,
        )?;
        return Ok(manifest.unwrap_or(Value::Null));
    }
    #[cfg(debug_assertions)]
    if command == "debug_semantic_index_mark_older_text" {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Index {
            provider_id: String,
            model: String,
        }
        let Index { provider_id, model } = parse_payload::<Index>(payload)?;
        let named = worker_bridge::debug_semantic_index_mark_older_text_impl(
            &state.session,
            &provider_id,
            &model,
        )?;
        return Ok(Value::String(named));
    }
    #[cfg(debug_assertions)]
    if command == "debug_semantic_index_v05_texts" {
        #[derive(serde::Deserialize)]
        struct Model {
            model: String,
        }
        let Model { model } = parse_payload::<Model>(payload)?;
        let texts = worker_bridge::debug_semantic_index_v05_texts_impl(&state.session, &model)?;
        return Ok(serde_json::json!(
            texts
                .into_iter()
                .map(|(key, text)| serde_json::json!({ "key": key, "text": text }))
                .collect::<Vec<_>>()
        ));
    }
    #[cfg(debug_assertions)]
    if command == "debug_semantic_index_plant_v05" {
        #[derive(serde::Deserialize)]
        struct Record {
            key: String,
            vector: Vec<f32>,
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Plant {
            provider_id: String,
            model: String,
            records: Vec<Record>,
        }
        let Plant { provider_id, model, records } = parse_payload::<Plant>(payload)?;
        let records = records
            .into_iter()
            .map(|record| {
                record.key.parse::<u64>().map(|key| (key, record.vector)).map_err(|error| {
                    CommandError::internal(format!("a content key is not a u64: {error}"))
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let folder = worker_bridge::debug_semantic_index_plant_v05_impl(
            &state.session,
            &provider_id,
            &model,
            &records,
        )?;
        return Ok(Value::String(folder.display().to_string()));
    }
    use vault_worker::data_kinds as kinds;
    let changed = |event: kinds::PolicyChange| {
        if let Ok(app) = require_app_handle(state) {
            let _ = tauri::Emitter::emit(&app, kinds::POLICY_EVENT, &event);
        } else {
            state.events.emit(kinds::POLICY_EVENT, &event)
        }
    };
    match command {
        "enable_agent_history" => worker_bridge::enable_agent_history_impl(
            &state.session,
            surface_request(payload)?,
            backup_events(state),
        ),
        "start_backup" => worker_bridge::start_backup_impl(
            &state.session,
            surface_request(payload)?,
            backup_events(state),
        ),
        "list_archive_runs" => {
            worker_bridge::list_archive_runs_impl(&state.session, surface_request(payload)?)
        }
        "get_archive_run" => {
            worker_bridge::get_archive_run_impl(&state.session, surface_request(payload)?)
        }
        "list_background_tasks" => {
            worker_bridge::list_background_tasks_impl(&state.session, surface_request(payload)?)
        }
        "get_task_summary" => {
            worker_bridge::get_task_summary_impl(&state.session, surface_request(payload)?)
        }
        "control_background_task" => worker_bridge::control_background_task_impl(
            &state.session,
            surface_request(payload)?,
            backup_events(state),
        ),
        "list_agent_sources" => {
            worker_bridge::list_agent_sources_impl(&state.session, surface_request(payload)?)
        }
        "cancel_agent_export" => worker_bridge::cancel_agent_export_impl(surface_request(payload)?),
        "save_onboarding_choices" => {
            json_value!(worker_bridge::save_onboarding_choices_impl(surface_request(payload)?)?)
        }
        "export_agent_conversation" => {
            let request = surface_request(payload)?;
            let app = require_app_handle(state).ok();
            let session = state.session.clone();
            let events = backup_events(state);
            tokio::task::spawn_blocking(move || {
                worker_bridge::export_agent_conversation_impl(
                    app.as_ref(),
                    &session,
                    request,
                    events,
                )
            })
            .await
            .unwrap_or_else(|e| join_failure("export_agent_conversation", e))
        }
        "get_agent_viewer_preferences" => {
            worker_bridge::get_agent_viewer_preferences_impl(surface_request(payload)?)
        }
        "set_agent_viewer_preferences" => worker_bridge::set_agent_viewer_preferences_impl(
            &state.session,
            surface_request(payload)?,
            backup_events(state),
        ),
        "get_agent_semantic_index" => {
            worker_bridge::get_agent_semantic_index_impl(&state.session, surface_request(payload)?)
        }
        "review_semantic_indexes" => {
            worker_bridge::review_semantic_indexes_impl(&state.session, surface_request(payload)?)
        }
        "delete_semantic_indexes" => {
            worker_bridge::delete_semantic_indexes_impl(&state.session, surface_request(payload)?)
        }
        "preview_free_semantic_index" => worker_bridge::preview_free_semantic_index_impl(
            &state.session,
            surface_request(payload)?,
        ),
        "free_semantic_index" => {
            worker_bridge::free_semantic_index_impl(&state.session, surface_request(payload)?)
        }
        "preview_free_agent_semantic_index" => {
            worker_bridge::preview_free_agent_semantic_index_impl(
                &state.session,
                surface_request(payload)?,
            )
        }
        "free_agent_semantic_index" => {
            worker_bridge::free_agent_semantic_index_impl(&state.session, surface_request(payload)?)
        }
        "control_agent_semantic_index" => worker_bridge::control_agent_semantic_index_impl(
            &state.session,
            surface_request(payload)?,
            backup_events(state),
        ),
        "query_agent_palette" => {
            worker_bridge::query_agent_palette_impl(&state.session, surface_request(payload)?)
        }
        "get_agent_insights" => {
            let frames =
                worker_bridge::get_agent_insights_impl(&state.session, surface_request(payload)?)?;
            json_value!(super::preview::register(state, frames))
        }
        "get_agent_insights_preferences" => worker_bridge::get_agent_insights_preferences_impl(
            &state.session,
            surface_request(payload)?,
        ),
        "set_agent_insights_preferences" => worker_bridge::set_agent_insights_preferences_impl(
            &state.session,
            surface_request(payload)?,
            backup_events(state),
        ),
        "list_agent_projects" => {
            worker_bridge::list_agent_projects_impl(&state.session, surface_request(payload)?)
        }
        "get_agent_project" => {
            worker_bridge::get_agent_project_impl(&state.session, surface_request(payload)?)
        }
        "list_agent_project_suggestions" => worker_bridge::list_agent_project_suggestions_impl(
            &state.session,
            surface_request(payload)?,
        ),
        "edit_agent_project" => worker_bridge::edit_agent_project_impl(
            &state.session,
            surface_request(payload)?,
            backup_events(state),
        ),
        "list_agent_conversations" => {
            worker_bridge::list_agent_conversations_impl(&state.session, surface_request(payload)?)
        }
        "get_agent_conversation_counts" => worker_bridge::get_agent_conversation_counts_impl(
            &state.session,
            surface_request(payload)?,
        ),
        "get_agent_conversation" => {
            worker_bridge::get_agent_conversation_impl(&state.session, surface_request(payload)?)
        }
        "get_agent_conversation_info" => worker_bridge::get_agent_conversation_info_impl(
            &state.session,
            surface_request(payload)?,
        ),
        "read_agent_conversation_window" => worker_bridge::read_agent_conversation_window_impl(
            &state.session,
            surface_request(payload)?,
        ),
        "list_agent_conversation_branches" => worker_bridge::list_agent_conversation_branches_impl(
            &state.session,
            surface_request(payload)?,
        ),
        "read_agent_attachment" => {
            worker_bridge::read_agent_attachment_impl(&state.session, surface_request(payload)?)
        }
        "read_agent_record" => {
            worker_bridge::read_agent_record_impl(&state.session, surface_request(payload)?)
        }
        "edit_agent_conversation" => worker_bridge::edit_agent_conversation_impl(
            &state.session,
            surface_request(payload)?,
            backup_events(state),
        ),
        "get_agent_overview" => {
            worker_bridge::get_agent_overview_impl(&state.session, surface_request(payload)?)
        }
        "preview_archive_safety_copy" => {
            json_value!(worker_bridge::preview_archive_safety_copy_impl(
                &state.session,
                surface_request(payload)?
            )?)
        }
        "create_archive_safety_copy" => {
            json_value!(worker_bridge::create_archive_safety_copy_impl(
                &state.session,
                surface_request(payload)?
            )?)
        }
        "preview_agent_history_repair" => {
            json_value!(worker_bridge::preview_agent_history_repair_impl(
                &state.session,
                surface_request(payload)?
            )?)
        }
        "repair_agent_history" => json_value!(worker_bridge::repair_agent_history_impl(
            &state.session,
            surface_request(payload)?,
            changed
        )?),
        "retry_agent_store" => json_value!(worker_bridge::retry_agent_store_impl(
            &state.session,
            surface_request(payload)?,
            changed
        )?),
        "dismiss_agent_hint" => json_value!(worker_bridge::dismiss_agent_hint_impl(
            surface_request(payload)?,
            backup_events(state)
        )?),
        "list_data_kinds" => {
            json_value!(worker_bridge::list_data_kinds_impl(
                &state.session,
                surface_request(payload)?
            )?)
        }
        "set_data_kind_state" => {
            json_value!(worker_bridge::set_data_kind_state_impl(
                &state.session,
                surface_request(payload)?,
                changed
            )?)
        }
        "get_agent_settings" => {
            json_value!(worker_bridge::get_agent_settings_impl(surface_request(payload)?)?)
        }
        "update_agent_sources" => {
            json_value!(worker_bridge::update_agent_sources_impl(
                &state.session,
                surface_request(payload)?,
                backup_events(state)
            )?)
        }
        "detect_data_sources" => {
            worker_bridge::detect_data_sources_impl(&state.session, surface_request(payload)?)
        }
        "search_agent_conversations" => {
            let frames = worker_bridge::search_agent_conversations_impl(
                &state.session,
                surface_request(payload)?,
            )?;
            json_value!(super::preview::register(state, frames))
        }
        "find_in_agent_conversation" => {
            let frames = worker_bridge::find_in_agent_conversation_impl(
                &state.session,
                surface_request(payload)?,
            )?;
            json_value!(super::preview::register(state, frames))
        }
        "preview_agent_sources" => {
            let frames = worker_bridge::preview_agent_sources_impl(
                &state.session,
                surface_request(payload)?,
            )?;
            json_value!(super::preview::register(state, frames))
        }
        "cancel_agent_read" => worker_bridge::cancel_agent_read_impl(surface_request(payload)?),
        "get_archive_access" => json_value!(crate::archive_access::access(&state.session)?),
        "get_storage_volume" => {
            #[derive(serde::Deserialize)]
            struct Folder {
                folder: Option<std::path::PathBuf>,
            }
            crate::archive_access::storage_volume(parse_payload::<Folder>(payload)?.folder)
        }
        "take_wipe_notice" => json_value!(crate::archive_access::notices()?),
        "confirm_interrupted_wipe" => {
            let request = parse_payload::<WipeConfirmationPayload>(payload)?;
            json_value!(
                vault_worker::confirm_interrupted_wipe(&request.confirmation)
                    .map_err(|e| CommandError::from_backend(&e))?
            )
        }
        "list_conversation_imports" => {
            json_value!(worker_bridge::conversation_imports_impl(&state.session)?)
        }
        "undo_conversation_import" => {
            #[derive(serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Undo {
                import_id: String,
            }
            worker_bridge::undo_conversation_import_impl(
                &state.session,
                parse_payload::<Undo>(payload)?.import_id,
            )
        }
        "repair_archive_control" => {
            #[derive(serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Recover {
                repair: crate::archive_access::Repair,
                current_password: Option<String>,
            }
            let r = parse_payload::<Recover>(payload)?;
            crate::archive_access::repair(&state.session, r.repair, r.current_password)?;
            Ok(Value::Null)
        }
        "restart_after_archive_recovery" => {
            require_app_handle(state)?.request_restart();
            Ok(Value::Null)
        }
        "preview_archive_rollback" => json_value!(worker_bridge::rollback_preview()?),
        "prepare_archive_rollback" => {
            #[derive(serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Prepare {
                current_password: Option<String>,
            }
            json_value!(worker_bridge::rollback_prepare(
                &state.session,
                parse_payload::<Prepare>(payload)?.current_password
            )?)
        }
        "resolve_archive_handoff" => {
            #[derive(serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Resolve {
                rejoin: bool,
                current_password: Option<String>,
                package_password: Option<String>,
            }
            let request = parse_payload::<Resolve>(payload)?;
            worker_bridge::rollback_resolve(
                &state.session,
                request.rejoin,
                request.current_password,
                request.package_password,
            )?;
            Ok(Value::Null)
        }
        "app_build_info" => json_value!(worker_bridge::app_build_info_impl()),
        "app_snapshot" => {
            json_value!(worker_bridge::app_snapshot_impl(&state.session)?)
        }
        "app_lock_status" => json_value!(worker_bridge::app_lock_status_impl()?),
        "save_config" => {
            let payload = parse_payload::<WrappedConfigPayload>(payload)?;
            let snapshot = worker_bridge::save_config_with_base_impl(
                payload.config,
                payload.base_config,
                &state.session,
            )?;
            // Same follow-up as the Tauri command: menu language and icon.
            if let Ok(app) = require_app_handle(state) {
                desktop_integration::config_saved(&app, &snapshot.config);
            }
            json_value!(snapshot)
        }
        "preview_wipe_all_data" => {
            json_value!(worker_bridge::preview_wipe_all_data_impl()?)
        }
        "wipe_all_data" => {
            let payload = parse_payload::<WipeConfirmationPayload>(payload)?;
            // Waits for background workers, so it must not hold an async worker thread.
            let session = state.session.clone();
            let report = tokio::task::spawn_blocking(move || {
                worker_bridge::wipe_all_data_impl(&payload.confirmation, &session)
            })
            .await
            .unwrap_or_else(|error| join_failure("wipe_all_data", error))?;
            if let Ok(app) = require_app_handle(state) {
                desktop_integration::archive_wiped(&app);
            }
            json_value!(report)
        }
        "initialize_archive" => {
            let payload = parse_payload::<InitializeArchivePayload>(payload)?;
            let events = state.events.clone();
            json_value!(worker_bridge::initialize_archive_with_progress_impl(
                payload.config,
                payload.database_key,
                &state.session,
                move |event| events.emit(vault_core::ARCHIVE_UPGRADE_EVENT, &event)
            )?)
        }
        "assess_archive_upgrade" => {
            json_value!(worker_bridge::assess_archive_upgrade_impl(
                &state.session,
                payload
                    .get("databaseKey")
                    .and_then(serde_json::Value::as_str)
                    .or(session_key(&state.session)?.as_deref())
            )?)
        }
        "preview_rekey_archive" => {
            let payload = parse_payload::<WrappedRequest<RekeyRequest>>(payload)?;
            json_value!(worker_bridge::preview_rekey_archive_impl(payload.request)?)
        }
        "rekey_archive" => {
            let payload = parse_payload::<WrappedRequest<RekeyRequest>>(payload)?;
            json_value!(worker_bridge::rekey_archive_impl(payload.request, &state.session)?)
        }
        "reconcile_archive_encryption" => {
            json_value!(worker_bridge::reconcile_archive_encryption_impl(&state.session)?)
        }
        "preview_snapshot_restore" => {
            let payload = parse_payload::<WrappedRequest<SnapshotRestoreRequest>>(payload)?;
            json_value!(worker_bridge::preview_snapshot_restore_impl(
                payload.request,
                &state.session
            )?)
        }
        "run_snapshot_restore" => {
            let payload = parse_payload::<WrappedRequest<SnapshotRestoreRequest>>(payload)?;
            json_value!(worker_bridge::run_snapshot_restore_impl(payload.request, &state.session)?)
        }
        "list_recovery_snapshots" => {
            json_value!(worker_bridge::list_recovery_snapshots_impl()?)
        }
        "run_full_archive_restore" => {
            let payload = parse_payload::<FullArchiveRestorePayload>(payload)?;
            json_value!(worker_bridge::run_full_archive_restore_impl(
                payload.request,
                payload.key,
                payload.current_password,
                payload.undo_conversations,
                payload.use_copy_encryption,
                &state.session
            )?)
        }
        "preview_retention_prune" => {
            json_value!(worker_bridge::preview_retention_prune_impl()?)
        }
        "run_retention_prune" => {
            let payload = parse_payload::<WrappedRequest<RetentionPruneRequest>>(payload)?;
            json_value!(worker_bridge::run_retention_prune_impl(payload.request, &state.session)?)
        }
        "set_session_database_key" => {
            let payload = parse_payload::<DatabaseKeyPayload>(payload)?;
            worker_bridge::set_session_database_key_impl(payload.database_key, &state.session)?;
            Ok(Value::Null)
        }
        "clear_session_database_key" => {
            worker_bridge::clear_session_database_key_impl(&state.session)?;
            Ok(Value::Null)
        }
        "set_app_lock_passcode" => {
            let payload = parse_payload::<WrappedRequest<SetAppLockPasscodeRequest>>(payload)?;
            json_value!(worker_bridge::set_app_lock_passcode_impl(payload.request)?)
        }
        "clear_app_lock_passcode" => json_value!(worker_bridge::clear_app_lock_passcode_impl()?),
        "lock_app_session" => {
            let payload = parse_payload::<LockReasonPayload>(payload)?;
            json_value!(worker_bridge::lock_app_session_impl(payload.reason)?)
        }
        "unlock_app_session" => {
            let payload = parse_payload::<WrappedRequest<UnlockAppSessionRequest>>(payload)?;
            json_value!(worker_bridge::unlock_app_session_impl(payload.request, &state.session)?)
        }
        "run_backup_now" => {
            let payload = parse_payload::<RunBackupPayload>(payload)?;
            let app = require_app_handle(state).ok();
            json_value!(
                backup_now_off_thread(
                    app,
                    payload.due_only,
                    payload.kind_specific,
                    state.session.clone(),
                    state.events.clone()
                )
                .await?
            )
        }
        "query_history" => {
            let payload = parse_payload::<QueryHistoryPayload>(payload)?;
            json_value!(worker_bridge::query_history_impl(payload.query, &state.session)?)
        }
        "load_history_favicons" => {
            let payload = parse_payload::<HistoryFaviconPayload>(payload)?;
            json_value!(worker_bridge::load_history_favicons_impl(payload.entries, &state.session)?)
        }
        "load_site_favicons" => {
            let payload = parse_payload::<SiteFaviconPayload>(payload)?;
            json_value!(worker_bridge::load_site_favicons_impl(payload.domains, &state.session)?)
        }
        "load_history_og_images" => {
            let payload = parse_payload::<HistoryOgImagePayload>(payload)?;
            json_value!(worker_bridge::load_history_og_images_impl(
                payload.entries,
                &state.session
            )?)
        }
        "mark_og_images_shown" => {
            let payload = parse_payload::<OgImageUrlsPayload>(payload)?;
            json_value!(worker_bridge::mark_og_images_shown_impl(payload.urls, &state.session)?)
        }
        "trigger_og_image_refetch" => {
            let payload = parse_payload::<OgImageUrlsPayload>(payload)?;
            let session = state.session.clone();
            // refetch builds a reqwest::blocking::Client whose internal tokio runtime
            // panics if dropped from inside another async runtime (Tauri commands wrap
            // in spawn_blocking via run_blocking_command; the dev bridge must mirror it).
            let result = tokio::task::spawn_blocking(move || {
                worker_bridge::refetch_og_images_impl(payload.urls, &session)
            })
            .await
            .map_err(|error| format!("trigger_og_image_refetch join failed: {error}"))??;
            json_value!(result)
        }
        "get_og_image_storage_stats" => {
            json_value!(worker_bridge::og_image_storage_stats_impl(&state.session)?)
        }
        "get_og_image_coverage_stats" => {
            json_value!(worker_bridge::og_image_coverage_stats_impl(&state.session)?)
        }
        "clear_og_image_cache" => {
            json_value!(worker_bridge::clear_og_image_cache_impl(&state.session)?)
        }
        "run_og_image_cleanup" => {
            json_value!(worker_bridge::run_og_image_cleanup_impl(&state.session)?)
        }
        "get_url_annotation" => {
            let payload = parse_payload::<UrlPayload>(payload)?;
            json_value!(worker_bridge::get_annotation_impl(&state.session, &payload.url,)?)
        }
        "set_url_notes" => {
            let payload = parse_payload::<SetNotesPayload>(payload)?;
            json_value!(worker_bridge::set_notes_impl(&state.session, payload.request,)?)
        }
        "replace_url_tags" => {
            let payload = parse_payload::<ReplaceTagsPayload>(payload)?;
            json_value!(worker_bridge::replace_tags_impl(&state.session, payload.request,)?)
        }
        "list_url_annotations" => {
            let payload = parse_payload::<AnnotationLimitPayload>(payload)?;
            json_value!(worker_bridge::list_annotations_impl(
                &state.session,
                payload.limit,
                payload.cursor
            )?)
        }
        "search_url_annotations" => {
            let payload = parse_payload::<AnnotationSearchPayload>(payload)?;
            json_value!(worker_bridge::search_annotations_impl(
                &state.session,
                &payload.query,
                payload.limit,
                payload.cursor,
            )?)
        }
        "set_star" => {
            let payload = parse_payload::<SetStarPayload>(payload)?;
            json_value!(worker_bridge::set_star_impl(&state.session, payload.request,)?)
        }
        "unset_star" => {
            let payload = parse_payload::<SetStarPayload>(payload)?;
            json_value!(worker_bridge::unset_star_impl(&state.session, payload.request,)?)
        }
        "get_star_status" => {
            let payload = parse_payload::<StarStatusPayload>(payload)?;
            json_value!(worker_bridge::is_starred_batch_impl(
                &state.session,
                payload.request.entity_kind,
                &payload.request.entity_keys,
            )?)
        }
        "list_stars" => {
            let payload = parse_payload::<ListStarsPayload>(payload)?;
            json_value!(worker_bridge::list_stars_impl(
                &state.session,
                payload.kind,
                payload.sort,
                payload.limit,
                payload.cursor,
            )?)
        }
        "get_star_counts" => {
            json_value!(worker_bridge::star_counts_impl(&state.session,)?)
        }
        "get_maintenance_progress" => json_value!(worker_bridge::maintenance_progress_impl()?),
        "cancel_maintenance" => {
            json_value!(worker_bridge::cancel_maintenance_impl(&state.session)?)
        }
        "export_app_data" => {
            let payload = parse_payload::<ExportAppDataPayload>(payload)?;
            json_value!(worker_bridge::export_app_data_impl(
                &state.session,
                std::path::PathBuf::from(payload.target_path),
                payload.export_password,
            )?)
        }
        "preview_app_data_import" => {
            let payload = parse_payload::<PreviewAppDataImportPayload>(payload)?;
            json_value!(worker_bridge::preview_app_data_import_impl(std::path::PathBuf::from(
                payload.bundle_path
            ),)?)
        }
        "apply_app_data_import" => {
            let payload = parse_payload::<ApplyAppDataImportPayload>(payload)?;
            json_value!(worker_bridge::apply_app_data_import_impl(
                &state.session,
                std::path::PathBuf::from(payload.bundle_path),
                payload.options,
                payload.current_password,
            )?)
        }
        "load_dashboard_snapshot" => {
            json_value!(worker_bridge::dashboard_snapshot_impl(&state.session)?)
        }
        "load_mcp_queries" => {
            let payload = parse_payload::<RunPagePayload>(payload)?;
            json_value!(worker_bridge::load_mcp_queries_impl(
                payload.cursor,
                payload.limit,
                &state.session
            )?)
        }
        "load_recent_runs" => {
            let payload = parse_payload::<RunPagePayload>(payload)?;
            json_value!(worker_bridge::load_recent_runs_impl(
                payload.cursor,
                payload.limit,
                &state.session
            )?)
        }
        "load_import_batches" => {
            let payload = parse_payload::<ImportBatchPagePayload>(payload)?;
            json_value!(worker_bridge::load_import_batches_impl(
                payload.cursor,
                payload.limit,
                &state.session
            )?)
        }
        "load_source_stats" => {
            json_value!(worker_bridge::source_stats_impl(&state.session)?)
        }
        "get_search_groups" => {
            let payload = parse_payload::<SearchGroupsPayload>(payload)?;
            json_value!(worker_bridge::search_groups_impl(&payload.request, &state.session)?)
        }
        "get_similar_searches" => {
            let payload = parse_payload::<SimilarSearchesPayload>(payload)?;
            json_value!(worker_bridge::similar_searches_impl(
                &payload.query,
                &payload.wordings,
                &state.session
            )?)
        }
        "get_related_pages" => {
            let payload = parse_payload::<RelatedPagesPayload>(payload)?;
            json_value!(worker_bridge::related_pages_impl(
                &payload.url,
                payload.visit_id,
                &state.session
            )?)
        }
        "get_url_detail" => {
            let payload = parse_payload::<UrlPayload>(payload)?;
            json_value!(worker_bridge::url_detail_impl(&payload.url, &state.session)?)
        }
        "load_audit_run_detail" => {
            let payload = parse_payload::<RunIdPayload>(payload)?;
            json_value!(worker_bridge::audit_run_detail_impl(payload.run_id, &state.session)?)
        }
        "export_history" => {
            let payload = parse_payload::<ExportPayload>(payload)?;
            // The save dialog and the export block; the runtime stays free to serve polling
            // and cancellation.
            let app = require_app_handle(state).ok();
            let session = state.session.clone();
            let result = tokio::task::spawn_blocking(move || {
                worker_bridge::export_history_impl(app.as_ref(), payload.request, &session)
            })
            .await
            .unwrap_or_else(|error| join_failure("export_history", error))?;
            json_value!(result)
        }
        "get_export_progress" => {
            let payload = parse_payload::<ExportIdPayload>(payload)?;
            json_value!(worker_bridge::get_export_progress_impl(&payload.export_id))
        }
        "cancel_export" => {
            let payload = parse_payload::<ExportIdPayload>(payload)?;
            json_value!(worker_bridge::cancel_export_impl(&payload.export_id))
        }
        "inspect_takeout" => {
            let payload = parse_payload::<TakeoutPayload>(payload)?;
            json_value!(worker_bridge::inspect_takeout_impl(payload.request)?)
        }
        "import_takeout" => {
            let payload = parse_payload::<TakeoutPayload>(payload)?;
            let events = state.events.clone();
            json_value!(worker_bridge::import_takeout_impl(
                payload.request,
                payload.import_id,
                &state.session,
                move |event| events.emit(vault_core::IMPORT_PROGRESS_EVENT, &event)
            )?)
        }
        "stop_import" => {
            let payload = parse_payload::<ImportIdPayload>(payload)?;
            json_value!(worker_bridge::stop_import_impl(&payload.import_id))
        }
        "inspect_browser_history" => {
            let payload = parse_payload::<BrowserHistoryPayload>(payload)?;
            json_value!(worker_bridge::inspect_browser_history_impl(
                payload.request,
                &state.session
            )?)
        }
        "import_browser_history" => {
            let payload = parse_payload::<BrowserHistoryPayload>(payload)?;
            let events = state.events.clone();
            json_value!(worker_bridge::import_browser_history_impl(
                payload.request,
                payload.import_id,
                &state.session,
                move |event| events.emit(vault_core::IMPORT_PROGRESS_EVENT, &event)
            )?)
        }
        "preview_import_batch" => {
            let payload = parse_payload::<BatchIdPayload>(payload)?;
            json_value!(worker_bridge::preview_import_batch_impl(
                payload.batch_id,
                payload.cursor,
                payload.limit,
                &state.session
            )?)
        }
        "revert_import_batch" => {
            let payload = parse_payload::<BatchIdPayload>(payload)?;
            json_value!(worker_bridge::revert_import_batch_impl(payload.batch_id, &state.session)?)
        }
        "restore_import_batch" => {
            let payload = parse_payload::<BatchIdPayload>(payload)?;
            json_value!(worker_bridge::restore_import_batch_impl(payload.batch_id, &state.session)?)
        }
        "preview_schedule" => {
            let payload = parse_payload::<SchedulePreviewPayload>(payload)?;
            json_value!(worker_bridge::preview_schedule_impl(
                payload.platform,
                payload.due_after_hours
            )?)
        }
        "schedule_status" => {
            let payload = parse_payload::<PlatformPayload>(payload)?;
            json_value!(worker_bridge::schedule_status_impl(payload.platform, &state.session)?)
        }
        "apply_schedule" => {
            let payload = parse_payload::<PlanPayload>(payload)?;
            json_value!(worker_bridge::apply_schedule_impl(payload.plan)?)
        }
        "remove_schedule" => {
            let payload = parse_payload::<PlanPayload>(payload)?;
            json_value!(worker_bridge::remove_schedule_impl(payload.plan)?)
        }
        "repair_schedule" => {
            let payload = parse_payload::<PlanPayload>(payload)?;
            json_value!(worker_bridge::repair_schedule_impl(payload.plan)?)
        }
        "doctor_report" => {
            json_value!(worker_bridge::doctor_report_impl(&state.session)?)
        }
        "repair_health" => {
            json_value!(worker_bridge::repair_health_impl(&state.session)?)
        }
        "preview_clear_derived_intelligence" => {
            json_value!(worker_bridge::preview_clear_derived_intelligence_impl(&state.session)?)
        }
        "clear_derived_intelligence" => {
            json_value!(worker_bridge::clear_derived_intelligence_impl(&state.session)?)
        }
        "keyring_status" => json_value!(worker_bridge::keyring_status_impl()),
        "unlock_archive_from_keychain" => {
            json_value!(worker_bridge::unlock_archive_from_keychain_impl(&state.session)?)
        }
        "keyring_get_database_key" => json_value!(worker_bridge::keyring_get_database_key_impl()?),
        "keyring_store_database_key" => {
            let payload = parse_payload::<ValuePayload>(payload)?;
            json_value!(worker_bridge::keyring_store_database_key_impl(payload.value)?)
        }
        "keyring_clear_database_key" => {
            json_value!(worker_bridge::keyring_clear_database_key_impl()?)
        }
        "store_ai_provider_api_key" => {
            let payload = parse_payload::<AiProviderSecretPayload>(payload)?;
            json_value!(worker_bridge::store_ai_provider_api_key_impl(
                payload.input,
                &state.session
            )?)
        }
        "clear_ai_provider_api_key" => {
            let payload = parse_payload::<ProviderIdPayload>(payload)?;
            json_value!(worker_bridge::clear_ai_provider_api_key_impl(
                payload.provider_id,
                &state.session
            )?)
        }
        "test_ai_provider_connection" => {
            // Same panic mechanism `run_backup_now` once had:
            // the worker builds a fresh `tokio::runtime::Runtime` via
            // `Runtime::new()` and calls `block_on(...)` on the provider
            // probe. Dropping that runtime inside the dev-IPC bridge's
            // async context panics with "Cannot drop a runtime in a
            // context where blocking is not allowed", crashes the bridge
            // thread, and clients see `socket hang up`. Production Tauri
            // commands sidestep this via `run_blocking_command`; the
            // dev bridge must mirror it. The four AI arms below all
            // share this root cause.
            let payload =
                parse_payload::<WrappedRequest<AiProviderConnectionTestRequest>>(payload)?;
            let key = session_key(&state.session)?;
            json_value!(test_ai_provider_connection_off_thread(payload.request, key).await?)
        }
        "list_ai_provider_models" => {
            // Blocks on the worker's own runtime, like the connection test above.
            let payload =
                parse_payload::<WrappedRequest<vault_core::AiProviderModelsRequest>>(payload)?;
            json_value!(
                tokio::task::spawn_blocking(move || {
                    worker_bridge::list_ai_provider_models_impl(payload.request)
                })
                .await
                .unwrap_or_else(|error| join_failure("list_ai_provider_models", error))?
            )
        }
        "list_ai_jobs" => {
            let payload = parse_payload::<WrappedRequest<vault_core::ListAiJobsRequest>>(payload)?;
            json_value!(worker_bridge::list_ai_jobs_impl(payload.request, &state.session)?)
        }
        "list_intelligence_jobs" => {
            let payload =
                parse_payload::<WrappedRequest<vault_core::ListIntelligenceJobsRequest>>(payload)?;
            json_value!(worker_bridge::list_intelligence_jobs_impl(
                payload.request,
                &state.session
            )?)
        }
        "load_ai_queue_status" => {
            json_value!(worker_bridge::load_ai_queue_status_impl(&state.session)?)
        }
        "run_ai_queue_jobs" => {
            // Drains queued AI jobs synchronously and calls block_on
            // inside each `complete_claimed_*_job`. Same panic mechanism
            // as the arms above; hop off the async thread.
            let payload = parse_payload::<MaxJobsPayload>(payload)?;
            json_value!(
                run_ai_queue_jobs_off_thread(payload.max_jobs, state.session.clone()).await?
            )
        }
        "replay_ai_job" => {
            let payload = parse_payload::<JobIdPayload>(payload)?;
            json_value!(worker_bridge::replay_ai_job_impl(payload.job_id, &state.session)?)
        }
        "pause_ai_job" => {
            let payload = parse_payload::<JobIdPayload>(payload)?;
            json_value!(worker_bridge::pause_ai_job_impl(payload.job_id, &state.session)?)
        }
        "cancel_ai_job" => {
            let payload = parse_payload::<JobIdPayload>(payload)?;
            json_value!(worker_bridge::cancel_ai_job_impl(payload.job_id, &state.session)?)
        }
        "build_ai_index" => {
            let payload =
                parse_payload::<WrappedRequest<vault_core::BuildAiIndexRequest>>(payload)?;
            json_value!(worker_bridge::build_ai_index_impl(payload.request, &state.session)?)
        }
        "estimate_reembed" => {
            let payload = parse_payload::<ReembedScopePayload>(payload)?;
            json_value!(worker_bridge::estimate_reembed_impl(payload.scope, &state.session)?)
        }
        "reset_ai_index_build" => {
            // Clears stuck index jobs then enqueues a clean build via `build_ai_index_now` (which only
            // SPAWNS the drain — no `block_on` on this thread — so it is safe inline like `build_ai_index`).
            let payload = parse_payload::<WrappedRequest<AiIndexRequest>>(payload)?;
            json_value!(worker_bridge::reset_ai_index_build_impl(payload.request, &state.session)?)
        }
        "search_ai_history" => {
            // `run_semantic_search` calls `block_on` against the embedding
            // provider; same panic mechanism as the AI arms above.
            let payload = parse_payload::<WrappedRequest<AiSearchRequest>>(payload)?;
            json_value!(search_ai_history_off_thread(payload.request, state.session.clone()).await?)
        }
        "end_ai_history_search" => {
            json_value!(worker_bridge::end_ai_history_search_impl(&state.session)?)
        }
        "ai_chat_send" => {
            // `ai_chat_send` resolves config + provider SYNCHRONOUSLY on the calling
            // thread (blocking keyring/file IO), then spawns a background thread that
            // creates its own scoped `Runtime::new()` and drives the stream there. That
            // blocking config IO is why this arm must hop off the bridge's async thread.
            // The chunks go to the browsers on `/events`.
            let payload = parse_payload::<WrappedRequest<AiChatSendRequest>>(payload)?;
            json_value!(
                ai_chat_send_off_thread(
                    payload.request,
                    state.session.clone(),
                    state.events.clone()
                )
                .await?
            )
        }
        "ai_chat_context" => {
            let payload =
                parse_payload::<WrappedRequest<vault_core::AiChatContextRequest>>(payload)?;
            let session = state.session.clone();
            json_value!(
                tokio::task::spawn_blocking(move || {
                    worker_bridge::ai_chat_context_impl(&session, payload.request)
                })
                .await
                .unwrap_or_else(|error| join_failure("ai_chat_context", error))?
            )
        }
        "ai_chat_cancel" => {
            let payload = parse_payload::<RunIdStringPayload>(payload)?;
            json_value!(worker_bridge::ai_chat_cancel_impl(
                payload.run_id,
                session_key(&state.session)?.as_deref()
            )?)
        }
        "get_model_download_state" => json_value!(worker_bridge::get_model_download_state_impl()?),
        "download_static_embedding_model" => {
            json_value!(download_static_embedding_model_off_thread(state).await?)
        }
        "cancel_ai_embedding_model_download" => {
            let transfer = parse_payload::<ModelTransferIdPayload>(payload)?;
            json_value!(worker_bridge::cancel_model_download_impl(&transfer.transfer_id))
        }
        "save_ai_conversation" => {
            let payload = parse_payload::<WrappedRequest<SaveAgentConversationRequest>>(payload)?;
            json_value!(worker_bridge::save_ai_conversation_impl(&state.session, payload.request)?)
        }
        "list_ai_conversations" => {
            let payload = parse_payload::<WrappedRequest<ListAgentConversationsRequest>>(payload)?;
            json_value!(worker_bridge::list_ai_conversations_impl(&state.session, payload.request)?)
        }
        "list_ai_messages" => {
            let payload =
                parse_payload::<WrappedRequest<vault_core::ListAgentMessagesRequest>>(payload)?;
            json_value!(worker_bridge::list_ai_messages_impl(&state.session, payload.request)?)
        }
        "load_ai_conversation" => {
            let payload = parse_payload::<ConversationIdPayload>(payload)?;
            json_value!(worker_bridge::load_ai_conversation_impl(
                &state.session,
                payload.conversation_id
            )?)
        }
        "delete_ai_conversation" => {
            let payload = parse_payload::<ConversationIdPayload>(payload)?;
            json_value!(worker_bridge::delete_ai_conversation_impl(
                &state.session,
                payload.conversation_id
            )?)
        }
        "rename_ai_conversation" => {
            let payload = parse_payload::<WrappedRequest<RenameAgentConversationRequest>>(payload)?;
            json_value!(worker_bridge::rename_ai_conversation_impl(
                &state.session,
                payload.request
            )?)
        }
        "export_ai_conversation" => {
            let payload = parse_payload::<
                WrappedRequest<vault_core::ExportAgentConversationRequest>,
            >(payload)?;
            // The save dialog blocks, so it waits off the bridge's async thread.
            let app = require_app_handle(state).ok();
            let session = state.session.clone();
            json_value!(
                tokio::task::spawn_blocking(move || {
                    worker_bridge::export_ai_conversation_impl(
                        app.as_ref(),
                        &session,
                        payload.request,
                    )
                })
                .await
                .unwrap_or_else(|error| join_failure("export_ai_conversation", error))?
            )
        }
        "cancel_page_summaries" => {
            worker_bridge::cancel_page_summaries_impl(&state.session)?;
            Ok(Value::Null)
        }
        "get_content_fetch_settings" => {
            json_value!(worker_bridge::content_fetch_settings_impl(&state.session)?)
        }
        "set_content_fetch_settings" => {
            let payload = parse_payload::<ContentFetchSettingsPayload>(payload)?;
            json_value!(worker_bridge::set_content_fetch_settings_impl(
                payload.settings,
                &state.session
            )?)
        }
        "list_visit_enrichment" => {
            let payload = parse_payload::<HistoryIdPayload>(payload)?;
            json_value!(worker_bridge::list_visit_enrichment_impl(
                payload.history_id,
                &state.session
            )?)
        }
        "content_fetch_now" => {
            let payload = parse_payload::<ContentFetchNowPayload>(payload)?;
            json_value!(worker_bridge::content_fetch_now_impl(payload.request, &state.session)?)
        }
        "enqueue_content_fetch_working_set" => {
            let payload = parse_payload::<ContentFetchWorkingSetPayload>(payload)?;
            json_value!(worker_bridge::enqueue_content_fetch_working_set_impl(
                payload.limit,
                &state.session
            )?)
        }
        "run_core_intelligence_now" => {
            let payload = parse_payload::<WrappedRequest<CoreIntelligenceRebuildRequest>>(payload)?;
            json_value!(worker_bridge::run_core_intelligence_now_impl(
                payload.request,
                &state.session
            )?)
        }
        "set_site_category" => {
            let payload = parse_payload::<SiteCategoryPayload>(payload)?;
            json_value!(worker_bridge::set_site_category_impl(
                &payload.site,
                payload.category.as_deref(),
                &state.session
            )?)
        }
        "queue_core_intelligence_rebuild" => {
            let payload = parse_payload::<WrappedRequest<CoreIntelligenceRebuildRequest>>(payload)?;
            json_value!(worker_bridge::queue_core_intelligence_rebuild_impl(
                payload.request,
                &state.session
            )?)
        }
        "get_insights_time_zone" => {
            json_value!(worker_bridge::get_insights_time_zone_impl(&state.session)?)
        }
        "get_sessions" => {
            let payload = parse_payload::<WrappedRequest<PagedDateRangeRequest>>(payload)?;
            json_value!(worker_bridge::get_sessions_impl(payload.request, &state.session)?)
        }
        "get_session_detail" => {
            let payload =
                parse_payload::<WrappedRequest<vault_core::SessionDetailRequest>>(payload)?;
            json_value!(worker_bridge::get_session_detail_impl(payload.request, &state.session)?)
        }
        "get_search_trails" => {
            let payload = parse_payload::<WrappedRequest<SearchTrailQueryRequest>>(payload)?;
            json_value!(worker_bridge::get_search_trails_impl(payload.request, &state.session)?)
        }
        "get_trail_detail" => {
            let payload = parse_payload::<WrappedRequest<vault_core::TrailDetailRequest>>(payload)?;
            json_value!(worker_bridge::get_trail_detail_impl(payload.request, &state.session)?)
        }
        "get_navigation_path" => {
            let payload = parse_payload::<VisitIdPayload>(payload)?;
            json_value!(worker_bridge::get_navigation_path_impl(payload.visit_id, &state.session)?)
        }
        "get_hub_pages" => {
            let payload = parse_payload::<WrappedRequest<TopSitesRequest>>(payload)?;
            json_value!(worker_bridge::get_hub_pages_impl(payload.request, &state.session)?)
        }
        "get_search_engine_ranking" => {
            let payload = parse_payload::<WrappedRequest<ScopedDateRangeRequest>>(payload)?;
            json_value!(worker_bridge::get_search_engine_ranking_impl(
                payload.request,
                &state.session
            )?)
        }
        "list_search_engine_rules" => {
            json_value!(worker_bridge::list_search_engine_rules_impl(&state.session)?)
        }
        "upsert_search_engine_rule" => {
            let payload = parse_payload::<InputPayload<SearchEngineRuleInput>>(payload)?;
            json_value!(worker_bridge::upsert_search_engine_rule_impl(
                payload.input,
                &state.session
            )?)
        }
        "delete_search_engine_rule" => {
            let payload = parse_payload::<RuleIdPayload>(payload)?;
            json_value!(worker_bridge::delete_search_engine_rule_impl(
                payload.rule_id,
                &state.session
            )?)
        }
        "get_top_search_concepts" => {
            let payload = parse_payload::<WrappedRequest<TopSearchConceptsRequest>>(payload)?;
            json_value!(worker_bridge::get_top_search_concepts_impl(
                payload.request,
                &state.session
            )?)
        }
        "get_frequent_searches" => {
            let payload = parse_payload::<WrappedRequest<FrequentSearchesRequest>>(payload)?;
            json_value!(worker_bridge::get_frequent_searches_impl(payload.request, &state.session)?)
        }
        "get_search_queries" => {
            let payload = parse_payload::<WrappedRequest<SearchQueryListRequest>>(payload)?;
            json_value!(worker_bridge::get_search_queries_impl(payload.request, &state.session)?)
        }
        "get_search_families" => {
            let payload =
                parse_payload::<WrappedRequest<vault_core::SearchFamiliesRequest>>(payload)?;
            json_value!(worker_bridge::get_search_families_impl(payload.request, &state.session)?)
        }
        "get_query_families" => {
            let payload = parse_payload::<WrappedRequest<PagedDateRangeRequest>>(payload)?;
            json_value!(worker_bridge::get_query_families_impl(payload.request, &state.session)?)
        }
        "get_query_family_detail" => {
            let payload = parse_payload::<WrappedRequest<QueryFamilyDetailRequest>>(payload)?;
            json_value!(worker_bridge::get_query_family_detail_impl(
                payload.request,
                &state.session
            )?)
        }
        "get_sites_in_category" => {
            let payload =
                parse_payload::<WrappedRequest<vault_core::SitesInCategoryRequest>>(payload)?;
            json_value!(worker_bridge::get_sites_in_category_impl(payload.request, &state.session)?)
        }
        "get_top_sites" => {
            let payload = parse_payload::<WrappedRequest<TopSitesRequest>>(payload)?;
            json_value!(worker_bridge::get_top_sites_impl(payload.request, &state.session)?)
        }
        "get_domain_trend" => {
            let payload = parse_payload::<WrappedRequest<DomainTrendRequest>>(payload)?;
            json_value!(worker_bridge::get_domain_trend_impl(payload.request, &state.session)?)
        }
        "get_refind_pages" => {
            let payload = parse_payload::<WrappedRequest<RefindPagesRequest>>(payload)?;
            json_value!(worker_bridge::get_refind_pages_impl(payload.request, &state.session)?)
        }
        "get_refind_page_detail" => {
            let payload = parse_payload::<WrappedRequest<RefindPageDetailRequest>>(payload)?;
            json_value!(worker_bridge::get_refind_page_detail_impl(
                payload.request,
                &state.session
            )?)
        }
        "explain_refind" => {
            let payload = parse_payload::<WrappedRequest<ExplainRefindRequest>>(payload)?;
            json_value!(worker_bridge::explain_refind_impl(payload.request, &state.session)?)
        }
        "explain_entity" => {
            let payload = parse_payload::<WrappedRequest<EntityExplanationRequest>>(payload)?;
            json_value!(worker_bridge::explain_entity_impl(payload.request, &state.session)?)
        }
        "get_activity_mix" => {
            let payload = parse_payload::<WrappedRequest<ScopedDateRangeRequest>>(payload)?;
            json_value!(worker_bridge::get_activity_mix_impl(payload.request, &state.session)?)
        }
        "get_activity_mix_trend" => {
            let payload = parse_payload::<WrappedRequest<GranularityDateRangeRequest>>(payload)?;
            json_value!(worker_bridge::get_activity_mix_trend_impl(
                payload.request,
                &state.session
            )?)
        }
        "get_digest_summary" => {
            let payload = parse_payload::<WrappedRequest<ScopedDateRangeRequest>>(payload)?;
            json_value!(worker_bridge::get_digest_summary_impl(payload.request, &state.session)?)
        }
        "get_intelligence_primary_overview" => {
            let payload = parse_payload::<WrappedRequest<ScopedDateRangeRequest>>(payload)?;
            json_value!(worker_bridge::get_intelligence_primary_overview_impl(
                payload.request,
                &state.session
            )?)
        }
        "get_intelligence_secondary_overview" => {
            let payload = parse_payload::<WrappedRequest<ScopedDateRangeRequest>>(payload)?;
            json_value!(worker_bridge::get_intelligence_secondary_overview_impl(
                payload.request,
                &state.session
            )?)
        }
        "get_stable_sources" => {
            let payload = parse_payload::<WrappedRequest<vault_core::ScopedPageRequest>>(payload)?;
            json_value!(worker_bridge::get_stable_sources_impl(payload.request, &state.session)?)
        }
        "get_search_effectiveness" => {
            let payload = parse_payload::<WrappedRequest<SearchEffectivenessRequest>>(payload)?;
            json_value!(worker_bridge::get_search_effectiveness_impl(
                payload.request,
                &state.session
            )?)
        }
        "get_friction_signals" => {
            let payload = parse_payload::<WrappedRequest<vault_core::ScopedPageRequest>>(payload)?;
            json_value!(worker_bridge::get_friction_signals_impl(payload.request, &state.session)?)
        }
        "get_reopened_investigations" => {
            let payload = parse_payload::<WrappedRequest<vault_core::ScopedPageRequest>>(payload)?;
            json_value!(worker_bridge::get_reopened_investigations_impl(
                payload.request,
                &state.session
            )?)
        }
        "get_domain_deep_dive" => {
            let payload = parse_payload::<WrappedRequest<DomainDeepDiveRequest>>(payload)?;
            json_value!(worker_bridge::get_domain_deep_dive_impl(payload.request, &state.session)?)
        }
        "get_day_insights" => {
            let payload = parse_payload::<WrappedRequest<DayInsightsRequest>>(payload)?;
            json_value!(worker_bridge::get_day_insights_impl(payload.request, &state.session)?)
        }
        "get_browsing_rhythm" => {
            let payload =
                parse_payload::<WrappedRequest<CategoryFilteredDateRangeRequest>>(payload)?;
            json_value!(worker_bridge::get_browsing_rhythm_impl(payload.request, &state.session)?)
        }
        "get_discovery_trend" => {
            let payload = parse_payload::<WrappedRequest<GranularityDateRangeRequest>>(payload)?;
            json_value!(worker_bridge::get_discovery_trend_impl(payload.request, &state.session)?)
        }
        "get_intelligence_embed_cards" => {
            let payload = parse_payload::<WrappedRequest<IntelligenceEmbedCardsRequest>>(payload)?;
            json_value!(worker_bridge::get_intelligence_embed_cards_impl(
                payload.request,
                &state.session
            )?)
        }
        "get_intelligence_widget_snapshot" => {
            let payload = parse_payload::<WrappedRequest<IntelligenceEmbedCardsRequest>>(payload)?;
            json_value!(worker_bridge::get_intelligence_widget_snapshot_impl(
                payload.request,
                &state.session
            )?)
        }
        "get_intelligence_public_snapshot" => {
            let payload = parse_payload::<WrappedRequest<ScopedDateRangeRequest>>(payload)?;
            json_value!(worker_bridge::get_intelligence_public_snapshot_impl(
                payload.request,
                &state.session
            )?)
        }
        "preview_intelligence_local_host" => {
            let payload = parse_payload::<WrappedRequest<IntelligenceLocalHostRequest>>(payload)?;
            json_value!(worker_bridge::preview_intelligence_local_host_impl(
                payload.request,
                &state.session
            )?)
        }
        "build_intelligence_local_host" => {
            let payload = parse_payload::<WrappedRequest<IntelligenceLocalHostRequest>>(payload)?;
            json_value!(worker_bridge::build_intelligence_local_host_impl(
                payload.request,
                &state.session
            )?)
        }
        "get_on_this_day" => {
            let payload = parse_payload::<ProfileIdPayload>(payload)?;
            json_value!(worker_bridge::get_on_this_day_impl(payload.profile_id, &state.session)?)
        }
        "get_breadth_index" => {
            let payload = parse_payload::<WrappedRequest<ScopedDateRangeRequest>>(payload)?;
            json_value!(worker_bridge::get_breadth_index_impl(payload.request, &state.session)?)
        }
        "get_habit_patterns" => {
            let payload = parse_payload::<WrappedRequest<ScopedDateRangeRequest>>(payload)?;
            json_value!(worker_bridge::get_habit_patterns_impl(payload.request, &state.session)?)
        }
        "get_interrupted_habits" => {
            let payload = parse_payload::<WrappedRequest<ProfileScopedRequest>>(payload)?;
            json_value!(worker_bridge::get_interrupted_habits_impl(
                payload.request,
                &state.session
            )?)
        }
        "get_path_flows" => {
            let payload = parse_payload::<WrappedRequest<PathFlowRequest>>(payload)?;
            json_value!(worker_bridge::get_path_flows_impl(payload.request, &state.session)?)
        }
        "get_observed_interactions" => {
            let payload = parse_payload::<WrappedRequest<vault_core::ScopedPageRequest>>(payload)?;
            json_value!(worker_bridge::get_observed_interactions_impl(
                payload.request,
                &state.session
            )?)
        }
        "get_compare_sets" => {
            let payload = parse_payload::<WrappedRequest<vault_core::ScopedPageRequest>>(payload)?;
            json_value!(worker_bridge::get_compare_sets_impl(payload.request, &state.session)?)
        }
        "get_compare_set_detail" => {
            let payload = parse_payload::<WrappedRequest<CompareSetDetailRequest>>(payload)?;
            json_value!(worker_bridge::get_compare_set_detail_impl(
                payload.request,
                &state.session
            )?)
        }
        "get_multi_browser_diff" => {
            let payload = parse_payload::<WrappedRequest<ScopedDateRangeRequest>>(payload)?;
            json_value!(worker_bridge::get_multi_browser_diff_impl(
                payload.request,
                &state.session
            )?)
        }
        "load_intelligence_runtime" => {
            json_value!(worker_bridge::load_intelligence_runtime_impl(&state.session)?)
        }
        "retry_intelligence_job" => {
            let payload = parse_payload::<JobIdPayload>(payload)?;
            json_value!(worker_bridge::retry_intelligence_job_impl(payload.job_id, &state.session)?)
        }
        "cancel_intelligence_job" => {
            let payload = parse_payload::<JobIdPayload>(payload)?;
            json_value!(worker_bridge::cancel_intelligence_job_impl(
                payload.job_id,
                &state.session
            )?)
        }
        "preview_ai_integrations" => json_value!(worker_bridge::preview_ai_integrations_impl()?),
        "record_frontend_error" => {
            let payload = parse_payload::<WrappedRequest<FrontendErrorReportRequest>>(payload)?;
            let paths = vault_core::project_paths().map_err(|error| error.to_string())?;
            json_value!(
                vault_core::record_frontend_error(&paths, &payload.request)
                    .map_err(|error| error.to_string())?
            )
        }
        "reveal_file" => {
            let payload = parse_payload::<PathPayload>(payload)?;
            json_value!(worker_bridge::reveal_file_impl(payload.path)?)
        }
        "open_path_in_file_manager" => {
            let payload = parse_payload::<PathPayload>(payload)?;
            json_value!(file_manager::open_path_in_file_manager_impl(payload.path)?)
        }
        "system_clock" => json_value!(vault_platform::system_hour_cycle()),
        "open_external_url" => {
            let payload = parse_payload::<UrlPayload>(payload)?;
            json_value!(file_manager::open_external_url_impl(payload.url)?)
        }
        "open_visited_page" => {
            let payload = parse_payload::<UrlPayload>(payload)?;
            json_value!(file_manager::open_visited_page_impl(payload.url, &state.session)?)
        }
        "reveal_logs" => {
            json_value!(file_manager::reveal_logs_impl()?)
        }
        "check_for_app_update" => {
            let app = require_app_handle(state)?;
            json_value!(updater::check_for_app_update(app).await)
        }
        "download_and_install_app_update" => {
            let app = require_app_handle(state)?;
            let payload = parse_payload::<AppUpdateInstallPayload>(payload)?;
            json_value!(updater::download_and_install_app_update(app, payload.request).await)
        }
        "relaunch_after_update" => {
            let app = require_app_handle(state)?;
            json_value!(updater::relaunch_after_update(app).await)
        }
        "get_desktop_integration" => {
            let app = require_app_handle(state)?;
            json_value!(
                desktop_integration_off_thread("get_desktop_integration", move || {
                    desktop_integration::desktop_integration(&app)
                })
                .await?
            )
        }
        "set_launch_at_login" => {
            let app = require_app_handle(state)?;
            let payload = parse_payload::<EnabledPayload>(payload)?;
            json_value!(
                desktop_integration_off_thread("set_launch_at_login", move || {
                    desktop_integration::set_launch_at_login(&app, payload.enabled)
                })
                .await?
            )
        }
        "get_quit_request" => {
            json_value!(desktop_integration::quit_request(&require_app_handle(state)?))
        }
        "answer_quit_request" => {
            let app = require_app_handle(state)?;
            let payload = parse_payload::<QuitAnswerPayload>(payload)?;
            json_value!(desktop_integration::answer_quit_request(&app, payload.id, payload.answer))
        }
        "set_menu_bar_icon" => {
            let app = require_app_handle(state)?;
            let payload = parse_payload::<EnabledPayload>(payload)?;
            json_value!(
                desktop_integration_off_thread("set_menu_bar_icon", move || {
                    desktop_integration::set_menu_bar_icon(&app, payload.enabled)
                })
                .await?
            )
        }
        other => Err(CommandError::internal(format!(
            "PathKeep dev IPC bridge does not recognize desktop command \"{other}\"."
        ))),
    }
}

fn require_app_handle(state: &DevIpcBridgeState) -> Result<DevIpcAppHandle, String> {
    let guard = state
        .app
        .read()
        .map_err(|_| "PathKeep dev IPC bridge AppHandle slot is poisoned.".to_string())?;
    guard.clone().ok_or_else(|| {
        "PathKeep dev IPC bridge needs a live AppHandle for updater commands.".to_string()
    })
}

fn surface_request<T: DeserializeOwned>(payload: Value) -> Result<T, CommandError> {
    serde_json::from_value::<WrappedRequest<T>>(payload)
        .map(|p| p.request)
        .map_err(CommandError::invalid_request)
}

fn parse_payload<T: DeserializeOwned>(payload: Value) -> Result<T, String> {
    serde_json::from_value(payload).map_err(|error| error.to_string())
}

fn to_json_value<T: Serialize>(value: T) -> Result<Value, CommandError> {
    serde_json::to_value(value).map_err(|error| CommandError::internal(error.to_string()))
}

/// Shapes a `spawn_blocking` join failure — the worker thread panicked or was
/// cancelled — into the command envelope.
///
/// A join failure is an infrastructure fault, not something the user can act
/// on, so it deliberately carries no `code` / hint: routing it into the unlock
/// or Full Disk Access remediation surfaces would be a lie.
fn join_failure<T>(command: &str, error: tokio::task::JoinError) -> Result<T, CommandError> {
    Err(CommandError::internal(format!("{command} join failed: {error}")))
}

/// Hops `run_backup_now_impl` onto the tokio blocking thread pool.
///
/// The post-backup tick inside `run_backup_now` fires the og:image refetch
/// and prefetch passes, which build a `reqwest::blocking::Client` whose
/// internal tokio runtime panics if dropped from inside another async
/// runtime. Production Tauri commands wrap synchronous worker calls in
/// `tauri::async_runtime::spawn_blocking` via `run_blocking_command`; the
/// dev IPC bridge must mirror it. Without this hop the dev-IPC HTTP
/// server thread crashes mid-response and the client sees a
/// `socket hang up` with no body.
///
/// With a live app it takes the same path as the Tauri command, so the menu
/// bar status follows bridge-started backups too, and its progress reaches the
/// browsers through the app's events; without one, progress goes to them directly.
async fn backup_now_off_thread(
    app: Option<DevIpcAppHandle>,
    due_only: bool,
    kind_specific: bool,
    session: crate::session::SessionState,
    events: super::events::Hub,
) -> Result<vault_core::BackupReport, CommandError> {
    tokio::task::spawn_blocking(move || match app {
        Some(app) => desktop_integration::run_backup(
            &app,
            desktop_integration::BackupSource::App,
            due_only,
            kind_specific,
        ),
        None => {
            worker_bridge::run_backup_now_impl(due_only, kind_specific, &session, move |event| {
                events.emit(desktop_integration::BACKUP_PROGRESS_EVENT, &event)
            })
        }
    })
    .await
    .unwrap_or_else(|error| join_failure("run_backup_now", error))
}

/// Hops a desktop-integration command onto the blocking pool: it touches
/// login items and config, and its tray calls wait for the main thread.
async fn desktop_integration_off_thread(
    command: &'static str,
    task: impl FnOnce() -> Result<desktop_integration::DesktopIntegration, CommandError>
    + Send
    + 'static,
) -> Result<desktop_integration::DesktopIntegration, CommandError> {
    tokio::task::spawn_blocking(task).await.unwrap_or_else(|error| join_failure(command, error))
}

/// Hops `test_ai_provider_connection_impl` onto the tokio blocking
/// thread pool. The worker builds a fresh `tokio::runtime::Runtime`
/// internally and calls `block_on` on the provider-connection probe;
/// dropping that runtime inside the dev-IPC bridge's async context
/// panics ("Cannot drop a runtime in a context where blocking is not
/// allowed"). Same shape as `backup_now_off_thread`.
async fn test_ai_provider_connection_off_thread(
    request: vault_core::AiProviderConnectionTestRequest,
    key: Option<String>,
) -> Result<vault_core::AiProviderConnectionTestReport, CommandError> {
    tokio::task::spawn_blocking(move || {
        worker_bridge::test_ai_provider_connection_impl(request, key.as_deref())
    })
    .await
    .unwrap_or_else(|error| join_failure("test_ai_provider_connection", error))
}

/// Hops `run_ai_queue_jobs_impl` onto the tokio blocking thread pool.
/// The synchronous drain loop calls `block_on` inside each
/// `complete_claimed_index_job` / `complete_claimed_assistant_job`,
/// so the bridge thread cannot host it directly.
async fn run_ai_queue_jobs_off_thread(
    max_jobs: Option<u32>,
    session: crate::session::SessionState,
) -> Result<vault_core::AiQueueStatus, CommandError> {
    tokio::task::spawn_blocking(move || worker_bridge::run_ai_queue_jobs_impl(max_jobs, &session))
        .await
        .unwrap_or_else(|error| join_failure("run_ai_queue_jobs", error))
}

/// Hops `search_ai_history_impl` onto the tokio blocking thread pool.
/// `run_semantic_search` calls `block_on` against the embedding
/// provider; same panic mechanism if dropped inside the bridge's
/// async context.
async fn search_ai_history_off_thread(
    request: vault_core::AiSearchRequest,
    session: crate::session::SessionState,
) -> Result<vault_core::AiSearchResponse, CommandError> {
    tokio::task::spawn_blocking(move || worker_bridge::search_ai_history_impl(request, &session))
        .await
        .unwrap_or_else(|error| join_failure("search_ai_history", error))
}

/// Hops `ai_chat_send_impl` onto the tokio blocking thread pool. The worker
/// resolves config + provider synchronously (blocking keyring/file IO) and then
/// spawns the streaming thread, which creates its own scoped runtime; that
/// blocking config IO is why this must not run on the bridge's async thread. The
/// chunks go to the browsers on `/events`, on the event the window gets them on.
async fn ai_chat_send_off_thread(
    request: vault_core::AiChatSendRequest,
    session: crate::session::SessionState,
    events: super::events::Hub,
) -> Result<vault_core::AiChatSendAck, CommandError> {
    tokio::task::spawn_blocking(move || {
        worker_bridge::ai_chat_send_impl(request, &session, move |event| {
            events.emit(vault_core::AI_CHAT_STREAM_EVENT, &event)
        })
    })
    .await
    .unwrap_or_else(|error| join_failure("ai_chat_send", error))
}

/// Start and attach share the typed broadcast with browsers on `/events`. Forwarding the
/// original payload keeps cancellation distinct from an installation error on both transports.
async fn download_static_embedding_model_off_thread(
    state: &DevIpcBridgeState,
) -> Result<vault_core::ModelDownloadTransfer, CommandError> {
    let app = state.app.clone();
    let events = state.events.clone();
    tokio::task::spawn_blocking(move || {
        worker_bridge::download_static_embedding_model_impl(move |event| {
            // A transfer can start during preflight and finish after the window attaches.
            // With a live app, its event is also forwarded to SSE by the bridge's listener.
            let handle = app.read().expect("bridge app handle").clone();
            if let Some(handle) = handle {
                let _ = tauri::Emitter::emit(
                    &handle,
                    vault_core::MODEL_DOWNLOAD_PROGRESS_EVENT,
                    &event,
                );
            } else {
                events.emit(vault_core::MODEL_DOWNLOAD_PROGRESS_EVENT, &event);
            }
        })
    })
    .await
    .unwrap_or_else(|error| join_failure("download_static_embedding_model", error))
}

#[cfg(test)]
mod tests;

fn backup_events(state: &DevIpcBridgeState) -> vault_worker::data_kinds::backups::Events {
    let state = state.clone();
    std::sync::Arc::new(move |name, event| {
        if let Ok(app) = require_app_handle(&state) {
            let _ = tauri::Emitter::emit(&app, name, &event);
        } else {
            state.events.emit(name, &event);
        }
    })
}
