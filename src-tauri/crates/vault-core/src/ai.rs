//! Responsibilities: optional AI, embedding service errors and semantic retrieval contracts.
//!
//! This module coordinates provider readiness, semantic indexing, semantic
//! search, assistant runs, and manual integration previews. It sits on top of
//! the canonical archive and must respect PathKeep's core AI boundaries:
//!
//! - AI is additive and optional; the archive remains usable without it
//! - vector/assistant state is rebuildable derived state, not canonical truth
//! - lexical fallback must stay explicit whenever semantic readiness is missing
//!
//! Not responsible for: provider wire encoding or a third-party agent runtime.
//! Why: callers share owned AI boundaries rather than rig types.

mod agent_harness;
mod agent_tools;
mod chat_stream;
mod code_mode;
mod control;
pub mod conversation_vectors;
pub mod conversations;
mod embedding_engine;
mod embedding_error;
mod embedding_external;
mod embedding_prompt;
mod embedding_static;
pub mod page_vectors;
pub use page_vectors::{KeptIndex, RemovalRefusal, free_browsing_index, kept_browsing_index};
#[cfg(test)]
mod index_update_bench;
mod indexing;
mod int8;
mod llm;
pub(crate) mod model_download;
pub use model_download::{
    cancel_archive_model_downloads, cancel_model_download, download_static_embedding_model,
    get_model_download_state,
};
mod model_files;
mod model_source;

#[cfg(debug_assertions)]
mod fixture_pins {
    use super::{DEFAULT_STATIC_MODEL_REPO, ModelFile};
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/builtin-model/manifest.rs"));
}

fn builtin_model_files() -> anyhow::Result<&'static [ModelFile]> {
    match model_source::ModelSource::configured().map_err(anyhow::Error::msg)? {
        model_source::ModelSource::Hub => Ok(DEFAULT_STATIC_MODEL_FILES),
        #[cfg(debug_assertions)]
        model_source::ModelSource::Fixture { version, .. } => Ok(match version {
            model_source::FixtureVersion::V1 => fixture_pins::V1,
            model_source::FixtureVersion::V2 => fixture_pins::V2,
        }),
    }
}

/// Fence model writers before a wipe moves or deletes the model directory.
pub(crate) fn revoke_model_downloads(models: &std::path::Path) -> anyhow::Result<()> {
    model_download::builds::forget_under(models);
    model_files::transfers::revoke_under(models)
}

pub(crate) mod model_generations;
#[cfg(not(test))]
pub(crate) use embedding_static::forget_archive as forget_model_cache;
pub use model_generations::{ModelDirectory, open_model_directory};
mod model_list;
mod native_ledger;
mod piece_files;
mod provider;
mod read_model;
mod related_pages;
#[cfg(test)]
mod related_pages_bench;
mod report_pages;
mod search;
#[cfg(test)]
mod search_group_fixture;
mod search_group_signatures;
mod search_group_snapshots;
#[cfg(test)]
mod search_group_snapshots_tests;
mod search_groups;
#[cfg(test)]
mod search_groups_bench;
mod search_groups_cluster;
mod search_pages;
mod search_ranking;
/// Lets other crates' fixtures build the browsing semantic index with no embedding service.
#[cfg(feature = "test-fixtures")]
pub use seeded_engine::build_seeded_blocking as build_seeded_index_for_fixture;
#[cfg(any(test, feature = "test-fixtures"))]
mod seeded_engine;
mod similar_searches;
mod tool_arguments;
mod topics;
mod traits;
mod work_gate;
#[cfg(test)]
mod work_gate_tests;
mod working_set;
pub use work_gate::SemanticWorkGate;
pub(crate) use working_set::changed_candidate;

use crate::{
    ai_queue::{self},
    ai_sidecar::{self},
    config::ProjectPaths,
    models::{
        AiIndexRequest, AiIndexStatus, AiIndexWarning, AiProviderCapabilityReport,
        AiProviderConfig, AiProviderConnectionTestReport, AiProviderPurpose, AiQueueJobType,
        AiQueueStatus, AiRequestFormat, AiSearchEntry, AiSearchNote, AiSearchRequest,
        AiSearchResponse, AiSemanticStaleness, AppConfig, HistoryEntry,
    },
    utils::now_rfc3339,
};
use anyhow::{Context, Result};
use iana_time_zone::get_timezone;
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    future::Future,
    sync::Arc,
    time::{Duration, Instant},
};
use thiserror::Error;

/// The enrichment summary a page's indexed text includes.
pub use self::indexing::{
    build_ai_index, build_ai_index_with_control, forget_unconfigured_indexes, index_success_summary,
};
pub use self::model_list::{chat_context_length, list_provider_models, model_list_origin};
pub use self::provider::test_provider_connection;
pub use self::read_model::{
    ai_index_status, ai_queue_status, preview_ai_integrations, provider_capabilities,
    provider_connection_failure_report, reconcile_ai_queue_controls, recoverable_ai_jobs,
};
pub use self::related_pages::{RelatedPage, RelatedPages, related_pages};
pub use self::search::semantic_search_history;

pub use self::agent_harness::{
    AgentJournal, AgentRunOutcome, AgentRunSink, AgentSystemContext, DEFAULT_MAX_ITERATIONS,
    DEFAULT_TOKEN_BUDGET, build_agent_system_context, drive_agent_run, estimate_request_tokens,
    estimate_tokens, resolve_agent_system_context,
};
pub use self::agent_tools::{
    AgentTool, AgentToolContext, HistorySearchTool, ToolOutcome, ToolRegistry,
};
pub use self::chat_stream::{
    deregister_run as deregister_ai_chat_run, drive_chat_stream as drive_ai_chat_stream,
    register_run as register_ai_chat_run, request_cancel as request_ai_chat_cancel,
    request_cancel_all as request_cancel_all_ai_chat_runs,
};
pub use self::code_mode::{
    CodeOutcome, HostCallRecord, LimitsHit, MAX_FETCH_IDS, MAX_GUEST_MEMORY_BYTES, MAX_HOST_CALLS,
    MAX_OUTPUT_BYTES, MAX_ROWS_PER_CALL, WALL_TIME_BUDGET, run_code_in_sandbox,
};
pub use self::embedding_engine::{AnyEmbeddingProvider, select_embedding_provider};
pub use self::embedding_error::EmbeddingServiceError;
pub use self::embedding_external::ExternalEmbeddingProvider;
pub use self::embedding_static::{
    DEFAULT_STATIC_MODEL_FILES, DEFAULT_STATIC_MODEL_REPO, STATIC_EMBEDDING_DIM,
    STATIC_INAPP_BASE_URL, STATIC_MAX_INPUT_TOKENS, StaticEmbeddingMatrix, StaticEmbeddingProvider,
    StaticTokenizer, parse_static_config, runtime_uses_static, static_embed_ids,
    static_l2_normalize, static_repo_for_runtime,
};
pub use self::int8::{Int8Vector, quantize_int8};
pub use self::llm::{RigLlmProvider, probe_tool_capability};
pub use self::model_files::{
    ModelDownloadProgress, ModelFile, NoopDownloadProgress, ensure_model_downloaded,
    model_dir_for_repo, model_files_present, model_files_verified, model_is_present_and_verified,
};
pub use self::traits::{
    EmbeddingDescriptor, EmbeddingDtype, EmbeddingPooling, EmbeddingProvider, EmbeddingRole,
    LlmCapabilities, LlmChatRequest, LlmChatResponse, LlmChunkStream, LlmFinishReason, LlmMessage,
    LlmProvider, LlmReasoning, LlmResponseFormat, LlmRole, LlmStreamChunk, LlmStreamError,
    LlmToolCall, LlmToolDef, LlmUsage,
};
pub use self::working_set::{
    CandidateSignals, WorkingSetCandidate, WorkingSetConfig, WorkingSetPage, estimate_reembed,
    score_candidate, select_working_set,
};

use self::control::await_with_ai_cancellation;
use self::native_ledger::AiIndexLedgerRow;
use self::provider::{
    classify_provider_error, embed_query, embedding_provider_readiness, validate_provider,
};

/// Resolved provider configuration plus the OPTIONAL secret for one AI operation.
///
/// `api_key` is `Option<SecretString>` because a key is a per-provider OPTION, not a
/// precondition: a local/LAN self-hosted server (LM Studio, Ollama, llama-server, …) needs no
/// key, so PathKeep must never block a provider call on a missing key of its own accord. `None`
/// means "the user stored no key" — the transport then sends NO `Authorization` header rather
/// than a hollow `Bearer ` a key-enforcing cloud server would (rightly) reject. When present, the
/// [`SecretString`] is zeroized on drop, redacted in `Debug`/logs, and never serialized into a
/// trace or sidecar; the plaintext is only exposed at the transport `Authorization`/rig
/// `.api_key(...)` boundary via [`ExposeSecret`]. Only an error the PROVIDER itself returns (a real
/// 401/403, …) may surface as a failure — we never assume "can't be done" before trying.
#[derive(Debug, Clone)]
pub struct AiProviderRuntime {
    pub config: AiProviderConfig,
    pub api_key: Option<SecretString>,
}

impl AiProviderRuntime {
    /// Borrows the plaintext key for the transport boundary, treating a blank key as absent.
    ///
    /// Returns `Some(key)` only for a NON-EMPTY stored secret; `None` (no key OR a whitespace-only
    /// key) tells the transport to omit the `Authorization` header entirely. Centralizing the
    /// "blank == absent" rule here means every transport site agrees, and a user who clears a key
    /// down to whitespace is treated exactly like one who never set it.
    pub fn api_key_for_transport(&self) -> Option<&str> {
        use secrecy::ExposeSecret;
        self.api_key
            .as_ref()
            .map(|secret| secret.expose_secret())
            .filter(|key| !key.trim().is_empty())
    }
}

/// Cooperative cancellation/progress hook for long-running AI work.
pub trait AiRunControl: Send + Sync {
    /// A turn may now contain private tool evidence. Revalidate its grant immediately before egress.
    fn before_model_turn(&self) -> Result<()> {
        Ok(())
    }

    /// Checks whether the current run should stop at this safe boundary.
    fn checkpoint(&self, detail: &str) -> Result<()>;

    /// Returns whether the current run has already been asked to stop.
    fn cancelled(&self) -> bool {
        false
    }
}

/// Where the job running an index build keeps how far the build is.
///
/// The worker implements it by writing into the job's payload; vault-core only tells it at each
/// step. A `None` ledger (the foreground `build_ai_index` path) keeps nothing.
pub trait IndexBuildLedger: Send + Sync {
    /// Keeps `progress`. `saved` says the index files hold what the build read so far. An error
    /// stops the build: the job is no longer this worker's.
    fn record(&self, progress: crate::IndexBuildProgress, saved: bool) -> Result<()>;

    /// The job whose success the build's last write records, together with the index's.
    fn job_id(&self) -> Option<i64> {
        None
    }
}

/// Error raised when a cooperative AI run stop request is observed.
#[derive(Debug, Error)]
#[error("{reason}")]
pub struct AiRunCancelled {
    reason: String,
}

/// Builds a cooperative-cancellation error with a user-facing reason.
impl AiRunCancelled {
    pub fn new(reason: impl Into<String>) -> Self {
        Self { reason: reason.into() }
    }
}

/// Preview artifact describing how PathKeep can be connected to external AI tooling.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiIntegrationPreview {
    pub mcp_command: String,
    pub consent_summary: String,
    pub manual_steps: Vec<String>,
    pub capability_notes: Vec<String>,
    pub scope_boundary: Vec<String>,
    pub audit_trace: Vec<String>,
    pub generated_files: Vec<crate::models::GeneratedFile>,
    pub warnings: Vec<String>,
}

const AI_QUEUE_RECENT_LIMIT: usize = 8;
/// The ledger's `index_version` for an index of pages. A row with another version describes an
/// index this release does not read, so it is never complete and never serves.
pub(crate) const AI_INDEX_LEDGER_VERSION: &str = "semantic-pages-v1";
/// The version v0.5 and earlier wrote for their index of visits. A model whose row says it was
/// ready under it has vectors the first build of its index of pages moves over.
pub(crate) const PER_VISIT_LEDGER_VERSION: &str = "semantic-sidecar-v1";
/// Ids per `IN (...)` list, under the engine's bound-parameter limit.
const SQLITE_BATCH_SIZE: usize = 400;

#[cfg(test)]
mod test_archive;
#[cfg(test)]
mod tests;

pub use self::search_group_snapshots::{
    SearchGroup, SearchGroupWindow, SearchGroupsCard, search_groups_card,
    warm_search_group_snapshots,
};
pub use self::similar_searches::{SimilarSearch, SimilarSearches, similar_searches};
