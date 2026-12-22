//! Worker bridge adapters for optional AI provider, queue, search, and assistant flows.
//!
//! ## Responsibilities
//!
//! - Keep desktop command handlers independent from `vault-worker` AI function names.
//! - Preserve the `Result<_, String>` desktop error envelope.
//! - Forward provider, index pause, queue and search payloads without reshaping them.
//!
//! ## Not responsible for
//!
//! - Running provider network calls directly in the desktop façade.
//! - Owning semantic index schema or queue lifecycle transitions.
//! - Blurring optional AI availability with deterministic Core Intelligence availability.
//!
//! ## Dependencies
//!
//! - `vault_worker` for provider, queue, index, search, and assistant orchestration.
//! - `worker_result` for error normalization.
//!
//! ## Performance notes
//!
//! This layer stays a thin adapter; expensive provider/index work must remain in
//! worker-owned jobs or bounded worker calls.

use crate::command_error::CommandError;
use vault_core::{
    AgentConversationDetail, AgentConversationListResponse, AgentConversationSummary,
    AiChatSendRequest, AiChatStreamEvent, AiIndexRequest, AiProviderConnectionTestRequest,
    AiProviderSecretInput, AiSearchRequest, ContentFetchNowRequest, ContentFetchNowResult,
    ContentFetchSettings, DeleteAgentConversationResult, ListAgentConversationsRequest,
    ModelDownloadProgressEvent, RenameAgentConversationRequest, SaveAgentConversationRequest,
    VisitEnrichmentRecord,
};

use super::super::{save_path, worker_result};

/// Keeps message pagination on the session's storage owner.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn list_ai_messages_impl(
    state: &crate::session::SessionState,
    request: vault_core::ListAgentMessagesRequest,
) -> Result<vault_core::AgentMessagePage, CommandError> {
    worker_result(vault_worker::list_ai_messages(&state.vault()?, &request))
}

/// Stores one AI provider API key and returns the refreshed app snapshot.
pub(crate) fn store_ai_provider_api_key_impl(
    input: AiProviderSecretInput,
    state: &crate::session::SessionState,
) -> Result<vault_core::AppSnapshot, CommandError> {
    worker_result(vault_worker::store_ai_provider_api_key(
        &input,
        state.current_vault().as_ref(),
        state.get_key()?.as_deref(),
    ))
}

/// Clears one AI provider API key and returns the refreshed app snapshot.
pub(crate) fn clear_ai_provider_api_key_impl(
    provider_id: String,
    state: &crate::session::SessionState,
) -> Result<vault_core::AppSnapshot, CommandError> {
    worker_result(vault_worker::clear_ai_provider_api_key(
        &provider_id,
        state.current_vault().as_ref(),
        state.get_key()?.as_deref(),
    ))
}

#[cfg_attr(test, allow(dead_code))]
/// Tests one AI provider connection using the worker's runtime resolution rules.
pub(crate) fn test_ai_provider_connection_impl(
    request: AiProviderConnectionTestRequest,
    session_database_key: Option<&str>,
) -> Result<vault_core::AiProviderConnectionTestReport, CommandError> {
    worker_result(vault_worker::test_ai_provider_connection_report(session_database_key, &request))
}

#[cfg_attr(test, allow(dead_code))]
/// Lists the models one AI service offers, for the model field in Settings.
pub(crate) fn list_ai_provider_models_impl(
    request: vault_core::AiProviderModelsRequest,
) -> Result<Vec<vault_core::AiProviderModel>, CommandError> {
    worker_result(vault_worker::list_ai_provider_models(&request))
}

#[cfg_attr(test, allow(dead_code))]
/// Loads the AI queue read model.
pub(crate) fn load_ai_queue_status_impl(
    state: &crate::session::SessionState,
) -> Result<vault_core::AiQueueStatus, CommandError> {
    let key = state.get_key()?;
    let session_database_key = key.as_deref();
    worker_result(vault_worker::load_ai_queue(&state.vault()?, session_database_key))
}

#[cfg_attr(test, allow(dead_code))]
/// Drains AI queue jobs immediately.
pub(crate) fn run_ai_queue_jobs_impl(
    max_jobs: Option<u32>,
    state: &crate::session::SessionState,
) -> Result<vault_core::AiQueueStatus, CommandError> {
    let key = state.get_key()?;
    let session_database_key = key.as_deref();
    worker_result(vault_worker::run_ai_queue_jobs(&state.vault()?, session_database_key, max_jobs))
}

#[cfg_attr(test, allow(dead_code))]
/// Requeues a single AI job.
pub(crate) fn replay_ai_job_impl(
    job_id: i64,
    state: &crate::session::SessionState,
) -> Result<vault_core::AiQueueJob, CommandError> {
    let key = state.get_key()?;
    let session_database_key = key.as_deref();
    worker_result(vault_worker::replay_ai_job(&state.vault()?, session_database_key, job_id))
}

#[cfg_attr(test, allow(dead_code))]
/// Preserves the typed pause response at the desktop boundary.
pub(crate) fn pause_ai_job_impl(
    job_id: i64,
    state: &crate::session::SessionState,
) -> Result<vault_core::AiQueueJob, CommandError> {
    worker_result(vault_worker::pause_ai_job(&state.vault()?, job_id))
}

#[cfg_attr(test, allow(dead_code))]
/// Cancels a single AI job.
pub(crate) fn cancel_ai_job_impl(
    job_id: i64,
    state: &crate::session::SessionState,
) -> Result<vault_core::AiQueueJob, CommandError> {
    worker_result(vault_worker::cancel_ai_job(&state.vault()?, job_id))
}

/// Builds or refreshes the semantic index right away.
pub(crate) fn build_ai_index_impl(
    request: vault_core::BuildAiIndexRequest,
    state: &crate::session::SessionState,
) -> Result<vault_core::AiIndexReport, CommandError> {
    let key = state.get_key()?;
    let session_database_key = key.as_deref();
    worker_result(vault_worker::submit_index_build(&state.vault()?, session_database_key, &request))
}

/// Recovers a wedged semantic-index build: clears the stuck job(s) and re-enqueues a clean one (F2).
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn reset_ai_index_build_impl(
    request: AiIndexRequest,
    state: &crate::session::SessionState,
) -> Result<vault_core::AiIndexReport, CommandError> {
    let key = state.get_key()?;
    let session_database_key = key.as_deref();
    worker_result(vault_worker::reset_ai_index_build(
        &state.vault()?,
        session_database_key,
        &request,
    ))
}

#[cfg_attr(test, allow(dead_code))]
/// Estimates the cost/time of a re-embed run for one scope (W-AI-9 Sub-block D) — read-only.
pub(crate) fn estimate_reembed_impl(
    scope: vault_core::ReembedScope,
    state: &crate::session::SessionState,
) -> Result<vault_core::ReembedEstimate, CommandError> {
    worker_result(vault_worker::estimate_reembed_now(&state.vault()?, scope))
}

/// Runs the History screen's semantic-plus-lexical search through the worker layer.
pub(crate) fn search_ai_history_impl(
    request: AiSearchRequest,
    state: &crate::session::SessionState,
) -> Result<vault_core::AiSearchResponse, CommandError> {
    let key = state.get_key()?;
    let session_database_key = key.as_deref();
    worker_result(vault_worker::search_history_on_screen(
        &state.vault()?,
        session_database_key,
        request,
    ))
}
/// Ends the History screen's paged search; see `vault_worker::end_history_screen_search`.
/// It reads nothing, so it runs while App Lock is on: locking takes the screen away, and the
/// screen ends its search as it goes.
pub(crate) fn end_ai_history_search_impl(
    state: &crate::session::SessionState,
) -> Result<(), CommandError> {
    if let Some(vault) = state.current_vault() {
        vault_worker::end_history_screen_search(&vault);
    }
    Ok(())
}

/// Previews the generated MCP and skill integration artifacts.
pub(crate) fn preview_ai_integrations_impl()
-> Result<vault_core::AiIntegrationPreview, CommandError> {
    worker_result(vault_worker::preview_ai_integration_files())
}

#[cfg_attr(test, allow(dead_code))]
/// Starts a streaming chat run; chunks reach the UI through the `emit` sink.
///
/// `emit` wraps `AppHandle::emit("pathkeep://ai-stream", ...)`; it must be `Send + Sync +
/// 'static` so the worker's background streaming thread can own it.
pub(crate) fn ai_chat_send_impl<E>(
    request: AiChatSendRequest,
    state: &crate::session::SessionState,
    emit: E,
) -> Result<vault_core::AiChatSendAck, CommandError>
where
    E: Fn(AiChatStreamEvent) + Send + Sync + 'static,
{
    let key = state.get_key()?;
    let session_database_key = key.as_deref();
    worker_result(vault_worker::ai_chat_send(&state.vault()?, session_database_key, &request, emit))
}

/// How full a conversation can get on the model Ask would answer with next.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn ai_chat_context_impl(
    state: &crate::session::SessionState,
    request: vault_core::AiChatContextRequest,
) -> Result<vault_core::AiChatContext, CommandError> {
    worker_result(vault_worker::ai_chat_context(&state.vault()?, &request))
}

#[cfg_attr(test, allow(dead_code))]
/// Requests cooperative cancellation of one live streaming chat run.
pub(crate) fn ai_chat_cancel_impl(
    run_id: String,
    session_database_key: Option<&str>,
) -> Result<vault_core::AiChatCancelResult, CommandError> {
    worker_result(vault_worker::ai_chat_cancel(session_database_key, &run_id))
}

#[cfg_attr(test, allow(dead_code))]
/// Returns the identity shared by callers waiting for this local model.
pub(crate) fn download_static_embedding_model_impl<E>(
    emit: E,
) -> Result<vault_core::ModelDownloadTransfer, CommandError>
where
    E: Fn(ModelDownloadProgressEvent) + Send + 'static,
{
    worker_result(vault_worker::download_static_embedding_model(emit))
}

#[cfg_attr(test, allow(dead_code))]
/// Both transports read the same transfer registry without opening a vault.
pub(crate) fn get_model_download_state_impl()
-> Result<Option<vault_core::ModelDownloadState>, CommandError> {
    worker_result(vault_worker::get_model_download_state())
}

#[cfg_attr(test, allow(dead_code))]
/// Returns whether the named transfer accepted its first cancellation request.
pub(crate) fn cancel_model_download_impl(transfer_id: &str) -> bool {
    vault_worker::cancel_model_download(transfer_id)
}

/// Persists (upsert) one assistant conversation and replaces its message transcript.
///
/// The session Vault supplies the Agent database and its encryption state.
///
/// `cfg_attr(test, allow(dead_code))`: the only callers are the `#[cfg(not(test))]` Tauri command
/// and the dev-IPC dispatch, so this is genuinely unused in the lib's test build (same pattern as
/// the chat-stream impls above).
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn save_ai_conversation_impl(
    state: &crate::session::SessionState,
    request: SaveAgentConversationRequest,
) -> Result<AgentConversationSummary, CommandError> {
    worker_result(vault_worker::save_ai_conversation(&state.vault()?, &request))
}

/// Lists persisted conversations newest-first (bounded list of summaries).
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn list_ai_conversations_impl(
    state: &crate::session::SessionState,
    request: ListAgentConversationsRequest,
) -> Result<AgentConversationListResponse, CommandError> {
    worker_result(vault_worker::list_ai_conversations(&state.vault()?, &request))
}

/// Loads one persisted conversation plus its full message transcript.
///
/// Returns `Ok(None)` for an unknown id so the front end can show a clear "not found" instead of
/// surfacing an error envelope for an ordinary deleted-elsewhere race.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn load_ai_conversation_impl(
    state: &crate::session::SessionState,
    conversation_id: String,
) -> Result<Option<AgentConversationDetail>, CommandError> {
    worker_result(vault_worker::load_ai_conversation(&state.vault()?, &conversation_id))
}

/// Deletes one persisted conversation (cascading its messages).
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn delete_ai_conversation_impl(
    state: &crate::session::SessionState,
    conversation_id: String,
) -> Result<DeleteAgentConversationResult, CommandError> {
    worker_result(vault_worker::delete_ai_conversation(&state.vault()?, &conversation_id))
}

/// Renames one persisted conversation; returns `Ok(None)` when the id is unknown.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn rename_ai_conversation_impl(
    state: &crate::session::SessionState,
    request: RenameAgentConversationRequest,
) -> Result<Option<AgentConversationSummary>, CommandError> {
    worker_result(vault_worker::rename_ai_conversation(&state.vault()?, &request))
}

/// Saves one conversation as Markdown where the person chooses in the system's save dialog.
/// The interface sends only which conversation and the words for its parts, never a path or
/// the file's contents. Blocks on the dialog: call it off the main thread.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn export_ai_conversation_impl<R: tauri::Runtime>(
    app: Option<&tauri::AppHandle<R>>,
    state: &crate::session::SessionState,
    request: vault_core::ExportAgentConversationRequest,
) -> Result<vault_core::ConversationExportOutcome, CommandError> {
    use vault_core::ConversationExportOutcome as Outcome;
    let Some(file) =
        worker_result(vault_worker::ai_conversation_markdown(&state.vault()?, &request))?
    else {
        return Ok(Outcome::Gone);
    };
    let Some(path) = save_path(app, &file.file_name, ("Markdown", &["md"]))? else {
        return Ok(Outcome::Cancelled);
    };
    worker_result(vault_core::durable_io::atomic_durable_write(&path, file.markdown.as_bytes()))?;
    Ok(Outcome::Saved { path: path.display().to_string(), bytes: file.markdown.len() as u64 })
}

// ── W-ENRICH-1 site content-fetch (06 §6) ────────────────────────────────────────────────────────

/// The batch has no individual job ID.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn cancel_page_summaries_impl(
    state: &crate::session::SessionState,
) -> Result<(), CommandError> {
    worker_result(vault_worker::cancel_page_summaries(&state.vault()?))
}

/// Reads the content-fetch consent + status surface for Settings.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn content_fetch_settings_impl(
    state: &crate::session::SessionState,
) -> Result<ContentFetchSettings, CommandError> {
    worker_result(vault_worker::content_fetch_settings(&state.vault()?))
}

/// Persists the content-fetch consent settings (master switch + per-extractor + per-domain).
///
/// Turning the master switch ON here is the consent gate that lets the content-fetch plane fetch; it
/// also primes the prioritized working-set enqueue + starts the drain.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn set_content_fetch_settings_impl(
    settings: ContentFetchSettings,
    state: &crate::session::SessionState,
) -> Result<vault_core::AppSnapshot, CommandError> {
    worker_result(vault_worker::set_content_fetch_settings(&state.vault()?, &settings))
}

/// Lists the stored content enrichment for one visit (the detail panel; never blocks on network).
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn list_visit_enrichment_impl(
    history_id: i64,
    state: &crate::session::SessionState,
) -> Result<Vec<VisitEnrichmentRecord>, CommandError> {
    worker_result(vault_worker::list_visit_enrichment(&state.vault()?, history_id))
}

/// Triggers the manual "fetch now" PME for one URL.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn content_fetch_now_impl(
    request: ContentFetchNowRequest,
    state: &crate::session::SessionState,
) -> Result<ContentFetchNowResult, CommandError> {
    worker_result(vault_worker::content_fetch_now(&state.vault()?, &request))
}

/// Enqueues the prioritized working set for content fetch (the 06 §5 bulk hook).
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn enqueue_content_fetch_working_set_impl(
    limit: Option<u32>,
    state: &crate::session::SessionState,
) -> Result<usize, CommandError> {
    let limit = limit.map(|value| value as usize).unwrap_or(2_000);
    worker_result(vault_worker::enqueue_content_fetch_working_set(&state.vault()?, limit))
}

pub(crate) fn review_semantic_indexes_impl(
    session: &crate::session::SessionState,
    request: vault_worker::data_kinds::Empty,
) -> Result<serde_json::Value, CommandError> {
    super::super::data_kinds::surface_result(vault_worker::data_kinds::browsing_semantic::review(
        session, request,
    ))
}

pub(crate) fn delete_semantic_indexes_impl(
    session: &crate::session::SessionState,
    request: vault_worker::data_kinds::browsing_semantic::DeleteIndexes,
) -> Result<serde_json::Value, CommandError> {
    super::super::data_kinds::surface_result(vault_worker::data_kinds::browsing_semantic::delete(
        session, request,
    ))
}

pub(crate) fn preview_free_semantic_index_impl(
    session: &crate::session::SessionState,
    request: vault_worker::data_kinds::Empty,
) -> Result<serde_json::Value, CommandError> {
    super::super::data_kinds::surface_result(vault_worker::data_kinds::browsing_semantic::preview(
        session, request,
    ))
}

pub(crate) fn free_semantic_index_impl(
    session: &crate::session::SessionState,
    request: vault_worker::data_kinds::ConfirmFreeIndex,
) -> Result<serde_json::Value, CommandError> {
    super::super::data_kinds::surface_result(vault_worker::data_kinds::browsing_semantic::free(
        session, request,
    ))
}

/// Debug builds of the dev bridge only: E2E reads a semantic index's manifest (`current` or
/// `building`) through the app, since an encrypted archive seals it on disk.
#[cfg(all(debug_assertions, feature = "devtools-bridge"))]
pub(crate) fn debug_semantic_index_manifest_impl(
    state: &crate::session::SessionState,
    provider: &str,
    model: &str,
    name: &str,
) -> Result<Option<serde_json::Value>, CommandError> {
    let vault = state.vault()?;
    super::super::worker_result(vault_core::ai::page_vectors::manifest_json_for_tests(
        &vault, provider, model, name,
    ))
}

/// Debug builds of the dev bridge only: E2E makes a semantic index look like one made from the
/// older page text. Returns the text format it named.
#[cfg(all(debug_assertions, feature = "devtools-bridge"))]
pub(crate) fn debug_semantic_index_mark_older_text_impl(
    state: &crate::session::SessionState,
    provider: &str,
    model: &str,
) -> Result<String, CommandError> {
    let vault = state.vault()?;
    super::super::worker_result(vault_core::ai::page_vectors::mark_older_text_for_tests(
        &vault, provider, model,
    ))
}

/// Debug builds of the dev bridge only: E2E reads the texts an index v0.5 kept was made from,
/// each with the key v0.5 gave its content.
#[cfg(all(debug_assertions, feature = "devtools-bridge"))]
pub(crate) fn debug_semantic_index_v05_texts_impl(
    state: &crate::session::SessionState,
    model: &str,
) -> Result<Vec<(String, String)>, CommandError> {
    let vault = state.vault()?;
    super::super::worker_result(vault_core::ai::page_vectors::v05_texts_for_tests(&vault, model))
}

/// Debug builds of the dev bridge only: E2E plants the index of visits v0.5 would have kept, as
/// the first open after the upgrade finds it. Returns v0.5's folder of that index.
#[cfg(all(debug_assertions, feature = "devtools-bridge"))]
pub(crate) fn debug_semantic_index_plant_v05_impl(
    state: &crate::session::SessionState,
    provider: &str,
    model: &str,
    records: &[(u64, Vec<f32>)],
) -> Result<std::path::PathBuf, CommandError> {
    let vault = state.vault()?;
    super::super::worker_result(vault_core::ai::page_vectors::plant_v05_for_tests(
        &vault, provider, model, records,
    ))
}
