//! Responsibilities: owner-side worker orchestration and the index pause command surface.
//! Not responsible for: database implementation or desktop lifecycle.
//! Failure modes: client entrypoints execute work locally. Tests: owner_client
//! and owner_requests; the CLI/MCP adapters only forward requests.
//!
//! `vault-worker` is the glue layer between the desktop facade and the core
//! domain crates. It owns orchestration concerns such as:
//!
//! - hydrating config with native/keyring-backed state
//! - enforcing the App Lock session boundary before archive reads
//! - composing `vault-core` archive/intelligence flows with `vault-platform`
//!   adapters
//! - exposing a small CLI/MCP surface for desktop automation
//!
//! It does **not** define canonical schema rules, parser behavior, or Tauri
//! command naming. Those contracts still belong to the accepted architecture
//! docs and the lower-level crates.

mod annotations;
mod app;
mod archive_flows;
mod cli;
mod context;
mod current_password;
pub mod data_kinds;
mod data_wipe;
mod foreground_work;
mod intelligence;
mod job_runtime;
mod maintenance_jobs;
mod mcp;
mod migration;
pub use foreground_work::{
    ForegroundWork, Running as ForegroundRun, begin as begin_foreground_work, foreground_work,
};
pub use maintenance_jobs::{cancel_maintenance, maintenance_progress};
pub mod owner_requests;
mod schedule;
mod security;
mod session;
pub use session::{KeychainAfterInstall, VaultSession};

/// Whether a queue worker (Insights, enrichment, page fetching, AI) or a link-preview pass is
/// running; a background launch stays until they finish.
pub fn background_work_running() -> bool {
    background_workers() > 0
}

/// How many queue workers and link-preview passes are running: what idle exit waits for, and
/// what Delete All Data stops and waits for before it deletes.
pub(crate) fn background_workers() -> usize {
    intelligence::running_background_workers() + archive_flows::previews::active()
}
mod stars;

#[cfg(test)]
pub(crate) use self::mcp::{
    McpSearchRequest, mcp_archive_status_result, mcp_search_result, mcp_usage_guide_result,
};
pub use self::migration::{DeviceImportPreview, apply_import, export_app_data, preview_import};
pub use self::{
    annotations::{get_annotation, list_annotations, replace_tags, search_annotations, set_notes},
    app::{
        RekeyRequest, app_snapshot, app_snapshot_with_vault, assess_archive_upgrade,
        convert_archive_with_progress, initialize_archive_database,
        initialize_archive_database_with_progress, parse_archive_recovery_required,
        reconcile_archive_encryption, rekey_archive_database, save_user_config,
        save_user_config_with_base, save_user_config_with_vault,
    },
    archive_flows::{
        audit_run_detail, clear_derived_intelligence, clear_og_image_cache, dashboard_snapshot,
        doctor_report, effective_og_image_fetch_mode, export_query, import_browser_history_source,
        import_browser_history_source_with_progress, import_takeout_source,
        import_takeout_source_with_progress, inspect_browser_history_source,
        inspect_takeout_source, is_visited_url, list_recovery_snapshots, load_history_favicons,
        load_history_og_images, load_site_favicons, mark_og_images_shown, og_image_coverage_stats,
        og_image_storage_stats, preview_clear_derived_intelligence, preview_import_batch_detail,
        preview_retention_plan, preview_snapshot_restore_plan, query_history, refetch_og_images,
        repair_health, restore_import_batch_detail, restore_with_current_password,
        revert_import_batch_detail, run_backup_now, run_backup_now_with_progress,
        run_browsing_backup, run_full_archive_restore, run_og_image_cleanup, run_retention_plan,
        run_snapshot_restore_plan, source_stats, url_detail,
    },
    cli::run_worker_cli,
    current_password::{REKEY_CURRENT_PASSWORD_REQUIRED, REKEY_CURRENT_PASSWORD_WRONG},
    data_wipe::{
        WIPE_CONFIRMATION_WORD, confirm_interrupted_wipe, finish_interrupted_data_wipe,
        legacy_wipe_needs_confirmation, preview_data_wipe, wipe_all_data,
    },
    intelligence::{
        ai_chat_cancel, ai_chat_context, ai_chat_send, ai_conversation_markdown,
        build_ai_index_now, build_intelligence_local_host, cancel_ai_job,
        cancel_intelligence_job_now, cancel_model_download, cancel_page_summaries,
        content_fetch_now, content_fetch_settings, delete_ai_conversation,
        delete_search_engine_rule, download_static_embedding_model, end_history_screen_search,
        enqueue_content_fetch_working_set, estimate_reembed_now, explain_entity, explain_refind,
        get_activity_mix, get_activity_mix_trend, get_breadth_index, get_browsing_rhythm,
        get_compare_set_detail, get_compare_sets, get_day_insights, get_digest_summary,
        get_discovery_trend, get_domain_deep_dive, get_domain_trend, get_frequent_searches,
        get_friction_signals, get_habit_patterns, get_hub_pages, get_insights_time_zone,
        get_intelligence_embed_cards, get_intelligence_primary_overview,
        get_intelligence_public_snapshot, get_intelligence_secondary_overview,
        get_intelligence_widget_snapshot, get_interrupted_habits, get_model_download_state,
        get_multi_browser_diff, get_navigation_path, get_observed_interactions, get_on_this_day,
        get_path_flows, get_query_families, get_query_family_detail, get_refind_page_detail,
        get_refind_pages, get_reopened_investigations, get_search_effectiveness,
        get_search_engine_ranking, get_search_families, get_search_queries, get_search_trails,
        get_session_detail, get_sessions, get_sites_in_category, get_stable_sources,
        get_top_search_concepts, get_top_sites, get_trail_detail, list_ai_conversations,
        list_ai_jobs, list_ai_messages, list_ai_provider_models, list_intelligence_jobs,
        list_search_engine_rules, list_visit_enrichment, load_ai_conversation, load_ai_queue,
        load_intelligence_runtime_snapshot, pause_ai_job, preview_ai_integration_files,
        preview_intelligence_local_host, queue_core_intelligence_rebuild,
        register_ai_index_job_ended_listener, rename_ai_conversation, replay_ai_job,
        reset_ai_index_build, retry_intelligence_job_now, run_ai_queue_jobs,
        run_core_intelligence_now, save_ai_conversation, search_ai_history,
        search_history_on_screen, set_content_fetch_settings, set_site_category,
        submit_index_build, test_ai_provider_connection_report, upsert_search_engine_rule,
    },
    schedule::{
        apply_schedule_plan, preview_schedule_plan, remove_schedule_plan, repair_schedule_plan,
        schedule_status,
    },
    security::{
        clear_ai_provider_api_key, clear_database_key_from_keyring, configure_app_lock_passcode,
        keyring_report, load_app_lock_status, lock_app_ui_session, preview_rekey_archive,
        read_database_key_from_keyring, remove_app_lock_passcode, store_ai_provider_api_key,
        store_data_key_in_keyring, unlock_app_ui_session, write_database_key_to_keyring,
    },
    stars::{is_starred_batch, list_stars, set_star, star_counts, unset_star},
};

#[cfg(test)]
mod control_gate_tests;
#[cfg(test)]
pub(crate) mod tests;

mod search;
pub use search::{cancel_search, next_search_page, search_indexer_state, start_search};

mod semantic_reads;
pub use semantic_reads::{related_pages, search_groups_card, similar_searches};
