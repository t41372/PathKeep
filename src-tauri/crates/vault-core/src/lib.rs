//! Responsibilities: expose archive rules, native maintenance, conversion projections and shared
//! models, semantic index selection and embedding service failures.
//! Not responsible for: OS keychains, Tauri transport or worker orchestration.
//! Failure modes: inconsistent entry-point contracts or bypassed verification/recovery.
//!
//! Canonical backend domain crate for PathKeep.
//!
//! `vault-core` owns the source-of-truth backend rules: archive schema and
//! recoverability, browser/profile read models, optional AI and Core
//! Intelligence, remote backup verification, and the shared serde models that
//! the desktop shell consumes.
//!
//! What this crate does not own:
//!
//! - native OS integrations such as keyrings or schedulers
//! - Tauri command naming and transport concerns
//! - worker orchestration glue that combines multiple subsystems for one UI
//!   action

pub mod admission;
pub mod agent_store;
pub mod ai;
pub mod ai_queue;
pub mod ai_sidecar;
pub mod annotations;
pub mod app_lock;
pub mod archive;
pub mod browser_access;
mod browser_retention;
pub mod chrome;
pub mod config;
mod content_identity;
pub mod conversion;
pub mod diagnostics;
pub mod durable_io;
mod enrichment;
pub mod fault_inject;
pub mod git_audit;
pub mod intelligence;
mod intelligence_blobs;
mod intelligence_catalog;
pub mod intelligence_runtime;
mod intelligence_sections;
pub mod maintenance;
pub mod migration;
pub mod models;
pub(crate) mod pages;
pub mod persisted_schema;
mod recorded_path;
pub mod schedule_attempts;
pub mod semantic_index;
mod snapshot_reads;
pub mod stars;
/// Release version embedded in move files and previous-version handoffs.
pub const APP_VERSION: &str = env!("PATHKEEP_APP_VERSION");

pub mod storage_volume;
pub mod store_schema;
pub mod takeout;
pub mod test_support;
pub mod utils;
mod vault;
pub mod visit_taxonomy;

pub use ai::{
    RelatedPage, RelatedPages, SearchGroup, SearchGroupWindow, SearchGroupsCard, SimilarSearch,
    SimilarSearches, related_pages, search_groups_card, similar_searches,
    warm_search_group_snapshots,
};
pub use vault::{
    ArchivePasswordWrong, BackupAlreadyRunning, ConversationPause, EnvelopeMissing, Vault,
};

pub use agent_store::{
    AgentCitationRecord, AgentRunStatus, AgentRunTrace, AgentStepRecord, AppendAgentStep,
    BeginAgentRun, append_agent_step, begin_agent_run, conversation_markdown, delete_conversation,
    finalize_agent_run, list_conversation_messages, list_conversations, load_agent_run,
    load_conversation, record_agent_citations, rename_conversation, save_conversation,
};
pub use ai::{
    AgentJournal, AgentRunOutcome, AgentSystemContext, AgentToolContext, AiIntegrationPreview,
    AiProviderRuntime, AiRunCancelled, AiRunControl, AnyEmbeddingProvider, BinaryPlane,
    CandidateSignals, CodeOutcome, DEFAULT_MAX_ITERATIONS, DEFAULT_STATIC_MODEL_FILES,
    DEFAULT_STATIC_MODEL_REPO, DEFAULT_TOKEN_BUDGET, EMBEDDING_FINGERPRINT_VERSION,
    EmbeddingDescriptor, EmbeddingDtype, EmbeddingFingerprint, EmbeddingPooling, EmbeddingProvider,
    EmbeddingRole, EmbeddingServiceError, ExternalEmbeddingProvider, FlatVectorIndex,
    HostCallRecord, IndexBackfillLedger, IndexBackfillProgress, Int8Plane, Int8Vector, LimitsHit,
    LlmCapabilities, LlmChatRequest, LlmChatResponse, LlmChunkStream, LlmMessage, LlmProvider,
    LlmResponseFormat, LlmRole, LlmStreamChunk, LlmToolCall, LlmToolDef, LlmUsage, MAX_FETCH_IDS,
    MAX_GUEST_MEMORY_BYTES, MAX_HOST_CALLS, MAX_OUTPUT_BYTES, MAX_ROWS_PER_CALL,
    ModelDownloadProgress, ModelFile, NoopDownloadProgress, PlaneBuildReport, PlaneHeader,
    ReverseMapHeader, ReverseVisitMap, RigLlmProvider, STATIC_INAPP_BASE_URL,
    STATIC_MAX_INPUT_TOKENS, StaticEmbeddingMatrix, StaticEmbeddingProvider, ToolRegistry,
    VectorIndex, VectorStore, VectorStoreHeader, VisitContentMap, WALL_TIME_BUDGET,
    WorkingSetCandidate, WorkingSetConfig, WorkingSetPage, ai_index_status, ai_queue_status,
    binarize, binary_bytes_for_dim, build_agent_system_context, build_ai_index,
    build_ai_index_with_control, build_dedup_content_hash, build_planes_from_store,
    chat_context_length, collect_index_generations, collect_index_generations_in_background,
    content_key_from_hash, dequantize_int8, deregister_ai_chat_run, dot_product, drive_agent_run,
    drive_ai_chat_stream, ensure_model_downloaded, estimate_reembed, estimate_request_tokens,
    estimate_tokens, forget_unconfigured_indexes, hamming_distance, list_provider_models,
    model_dir_for_repo, model_files_present, model_is_present_and_verified, model_list_origin,
    parse_static_config, planes_are_stale, preview_ai_integrations, probe_tool_capability,
    provider_capabilities, provider_connection_failure_report, quantize_int8,
    reconcile_ai_queue_controls, recoverable_ai_jobs, register_ai_chat_run, request_ai_chat_cancel,
    request_cancel_all_ai_chat_runs, resolve_agent_system_context, run_code_in_sandbox,
    runtime_uses_static, score_candidate, select_embedding_provider, select_working_set,
    semantic_search_history, static_embed_ids, static_l2_normalize, static_repo_for_runtime,
    test_provider_connection,
};
pub use annotations::{
    AnnotationPage, get_annotation, list_annotations, replace_tags, search_annotations, set_notes,
};
pub use app_lock::{
    app_lock_status, app_lock_status_with_biometric, clear_app_lock_passcode,
    ensure_app_lock_unlocked, hydrate_app_lock_config, initialize_app_lock_session,
    lock_app_session, set_app_lock_passcode, unlock_app_session, unlock_app_session_with_biometric,
    validate_app_lock_change, validate_app_lock_config_with_biometric,
};
#[cfg(test)]
pub use archive::run_backup;
pub use archive::{
    ARCHIVE_RECOVERY_REQUIRED_PREFIX, ArchiveRecoveryKind, ArchiveRecoveryReport,
    DiskEncryptionMode, ExportCancelled, LaunchRecovery, McpQueryPage, McpQueryRecord,
    ReconcileReport, RunPage, SettledWipe, WipeOutsideState, append_run_warnings,
    archive_availability, archive_status, backup_due_anchor, cancel_export, data_wipe_interrupted,
    derived_health, detect_disk_encryption_mode, doctor, export_history,
    finish_interrupted_data_wipe, get_export_progress, get_url_detail, is_visited_url,
    last_finished_backup, list_history, load_audit_run_detail, load_dashboard_snapshot,
    load_history_favicons, load_mcp_queries, load_recent_runs, load_site_favicons,
    load_source_stats, next_scheduled_backup_at, og_images, og_images_fetch, preview_data_wipe,
    preview_snapshot_restore, record_export_failure, recover_archive_on_launch,
    repair_health_issues, request_running_jobs_stop, run_backup_with_progress,
    run_snapshot_restore, search_history, suggested_export_name, wipe_all_data,
};
pub use browser_access::{
    DISCOVERY_ISSUE_DISCOVERY_ERROR, DISCOVERY_ISSUE_FULL_DISK_ACCESS,
    HISTORY_ISSUE_FILE_NOT_READABLE, classify_history_access_core, full_disk_access_applies,
    is_permission_denied,
};
pub use chrome::discover_profiles;
pub use config::{
    ControlGate, ProjectPaths, load_config, project_paths, project_paths_with_root, save_config,
};
pub use diagnostics::{load_runtime_diagnostics, record_frontend_error, record_rust_panic};
pub use enrichment::content_fetch_api::{
    content_fetch_schedule_eta_secs, content_fetch_settings, drain_one_content_fetch_job,
    enqueue_content_fetch_now, enqueue_content_fetch_working_set, list_visit_enrichment,
    reoffer_archived_candidates,
};
pub use enrichment::execute_enrichment_job_by_id;
pub use intelligence::{
    build_intelligence_local_host, clear_derived_intelligence_state,
    delete_search_engine_rule_for_settings, explain_entity, get_activity_mix,
    get_activity_mix_trend, get_breadth_index, get_browsing_rhythm, get_compare_set_detail,
    get_compare_sets, get_day_insights, get_digest_summary, get_discovery_trend,
    get_domain_deep_dive, get_domain_trend, get_frequent_searches, get_friction_signals,
    get_habit_patterns, get_hub_pages, get_intelligence_embed_cards,
    get_intelligence_public_snapshot, get_intelligence_widget_snapshot, get_interrupted_habits,
    get_multi_browser_diff, get_navigation_path, get_observed_interactions, get_on_this_day,
    get_path_flows, get_query_families, get_query_family_detail, get_refind_page_detail,
    get_refind_pages, get_reopened_investigations, get_search_effectiveness,
    get_search_engine_ranking, get_search_families, get_search_queries, get_search_trails,
    get_session_detail, get_sessions, get_sites_in_category, get_stable_sources,
    get_top_search_concepts, get_top_sites, get_trail_detail, insights_time_zone, insights_today,
    intelligence_status, is_insights_time_zone, list_search_engine_rules_for_settings,
    preview_derived_intelligence_clear, preview_intelligence_local_host, run_core_intelligence,
    run_core_intelligence_with_progress, set_site_category, upsert_search_engine_rule_for_settings,
};
pub use intelligence_runtime::{
    cancel_intelligence_job, intelligence_job_stop_requested, list_intelligence_jobs,
    load_intelligence_runtime, retry_intelligence_job, update_intelligence_job_artifact,
};
pub use intelligence_sections::build_core_intelligence_section_meta;
pub use migration::{
    ApplyImportOptions, ExportManifest, ExportManifestFile, ExportedBundle, ImportExclusionNote,
    ImportPreview, ImportResult,
};
pub use models::*;
pub use schedule_attempts::{
    ScheduleAttemptLedgerSnapshot, ScheduleAttemptRecorder, load_schedule_attempt_ledger,
    overdue_issue,
};
/// Re-export of the two `secrecy` symbols callers need to construct/expose
/// [`AiProviderRuntime`] secrets without taking their own direct dependency on the crate.
pub use secrecy::{ExposeSecret, SecretString};
pub use snapshot_reads::{SnapshotReads, load_snapshot_reads};
pub use stars::{
    StarredMatcher, is_starred_batch, list_stars, load_starred_matcher, set_star, star_counts,
    starred_history_ids, unset_star,
};
pub use takeout::{
    ImportBatchPage, ImportJob, import_browser_history, import_browser_history_with_progress,
    import_takeout, import_takeout_with_progress, inspect_browser_history, inspect_takeout,
    load_import_batches, preview_import_batch, preview_import_batch_page, restore_import_batch,
    restore_import_batch_with_control, revert_import_batch, revert_import_batch_with_control,
    stop_import,
};
/// Pure SHA-256 helpers (hex digest of bytes / of a file's contents). Re-exported so the worker's
/// model-download tests and the static model e2e can pin digests against the same impl the
/// manifest uses.
pub use utils::{file_sha256_hex, sha256_hex};

pub mod search;

pub use vault::upgrade::{
    register_archive_upgrade_listener, schema_update_running, with_archive_upgrade_progress,
};
