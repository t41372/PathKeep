//! Responsibilities: unlocked configuration, provider secrets and serving-runtime resolution.
//! Not responsible for: index mutation, model requests or queue persistence.
//! Shared worker context helpers.
//!
//! This module keeps the repetitive desktop-worker setup in one place:
//! project-path resolution, config hydration, App Lock enforcement, provider
//! lookup, and AI queue/runtime helpers.
//!
//! The worker crate sits between the desktop/Tauri facade and `vault-core`.
//! It is allowed to compose platform adapters and canonical domain functions,
//! but it should not quietly redefine the product contract. The helpers here
//! therefore preserve a few important invariants from the accepted docs:
//!
//! - App Lock is a session boundary, not archive encryption.
//! - Provider/keyring truth comes from Settings + native stores, not ad-hoc
//!   environment state.
//! - AI/semantic side effects still run against the canonical archive ledger,
//!   so schema guards must be in place before queue work starts.
//! - Worker commands should fail with actionable messages instead of raw
//!   transport or provider errors whenever we can shape them honestly.

use anyhow::{Context, Result};
use tokio::runtime::Runtime;
use vault_core::{
    AiIndexStatus, AiProviderConfig, AiProviderPurpose, AiProviderRuntime, AiSearchNote,
    AiSearchResponse, AppConfig, AppLockStatus, IntelligenceStatus, SecretString, ai_index_status,
    ai_queue, app_lock_status_with_biometric, ensure_app_lock_unlocked, hydrate_app_lock_config,
    load_config,
};
use vault_platform::{
    app_lock_biometric_state, keyring_get_provider_api_key, provider_api_key_saved,
};

/// Builds the short-lived Tokio runtime used by blocking worker entrypoints.
///
/// The worker intentionally stays synchronous at its public boundary so the
/// desktop process can call it from CLI/Tauri code without adopting a global
/// async runtime. Each long-running AI operation creates a scoped runtime only
/// for the duration of that task.
pub(crate) fn tokio_runtime() -> Result<Runtime> {
    Runtime::new().context("creating tokio runtime for PathKeep worker")
}

/// Marks providers with whether their secrets currently exist in native storage.
///
/// This derived flag is part of the Settings/read-model honesty layer. The
/// secret itself stays in the system keyring; config only records whether the
/// user can expect that key to be available.
pub(crate) fn hydrate_provider_collection(providers: &mut [AiProviderConfig]) {
    for provider in providers {
        provider.api_key_saved = provider_api_key_saved(&provider.id);
    }
}

/// Fills the config fields that are derived from native stores instead of JSON.
pub(crate) fn hydrate_derived_config_state(config: &mut AppConfig) {
    hydrate_provider_collection(&mut config.ai.llm_providers);
    hydrate_provider_collection(&mut config.ai.embedding_providers);
}

/// The data root, for work that reaches the keychain or the OS scheduler on its behalf without
/// reading the config first. A root whose control this build may not use is refused before
/// anything on the machine is read or changed for it.
pub(crate) fn usable_root() -> Result<vault_core::ProjectPaths> {
    let paths = vault_core::project_paths()?;
    vault_core::admission::guard(&paths.app_root)?;
    Ok(paths)
}

/// Loads config and enriches it with native/keyring-backed state.
pub(crate) fn load_hydrated_config(paths: &vault_core::ProjectPaths) -> Result<AppConfig> {
    let mut config = load_config(paths)?;
    hydrate_derived_config_state(&mut config);
    hydrate_app_lock_config(paths, &mut config)?;
    Ok(config)
}

/// Loads config and enforces the current App Lock session boundary.
pub(crate) fn load_unlocked_config(paths: &vault_core::ProjectPaths) -> Result<AppConfig> {
    let config = load_hydrated_config(paths)?;
    ensure_app_lock_unlocked(paths, &config)?;
    Ok(config)
}

/// Loads only the state required by the native scheduled-backup executor.
///
/// App Lock is a desktop UI session boundary, so an OS-scheduled backup must
/// not depend on a GUI session having been unlocked. This deliberately does
/// not read or enforce App Lock session/passcode files. Read/query/MCP paths
/// continue to use [`load_unlocked_config`].
pub(crate) fn load_background_backup_config(paths: &vault_core::ProjectPaths) -> Result<AppConfig> {
    let mut config = load_config(paths)?;
    hydrate_provider_collection(&mut config.ai.llm_providers);
    hydrate_provider_collection(&mut config.ai.embedding_providers);
    Ok(config)
}

/// Reads the current host biometric capability snapshot.
pub(crate) fn current_app_lock_biometric_state() -> vault_core::AppLockBiometricState {
    app_lock_biometric_state()
}

/// Resolves the App Lock status with the current biometric capability folded in.
pub(crate) fn resolved_app_lock_status(
    paths: &vault_core::ProjectPaths,
    config: &AppConfig,
) -> Result<AppLockStatus> {
    app_lock_status_with_biometric(paths, config, current_app_lock_biometric_state())
}

/// Loads the semantic-index read model, degrading to an honest warning on error.
pub(crate) fn derive_ai_status(
    vault: Option<&vault_core::Vault>,
    config: &AppConfig,
) -> AiIndexStatus {
    match vault {
        Some(vault) => {
            degrade_ai_status(config, ai_index_status(&vault.with_config(config.clone())))
        }
        None => AiIndexStatus::default(),
    }
}

/// Turns a failed semantic-index read into a status that carries the reason as a warning.
pub(crate) fn degrade_ai_status(
    config: &AppConfig,
    status: Result<AiIndexStatus>,
) -> AiIndexStatus {
    match status {
        Ok(status) => status,
        Err(error) => AiIndexStatus {
            enabled: config.ai.enabled,
            assistant_enabled: config.ai.assistant_enabled,
            mcp_enabled: config.ai.mcp_enabled,
            skill_enabled: config.ai.skill_enabled,
            llm_provider_id: config.ai.llm_provider_id.clone(),
            embedding_provider_id: config.ai.embedding_provider_id.clone(),
            warning: Some(error.to_string()),
            ..AiIndexStatus::default()
        },
    }
}

/// Turns a failed derived-intelligence read into a status that carries the reason as a warning.
pub(crate) fn degrade_intelligence_status(
    status: Result<IntelligenceStatus>,
) -> IntelligenceStatus {
    match status {
        Ok(status) => status,
        Err(error) => {
            IntelligenceStatus { warning: Some(error.to_string()), ..IntelligenceStatus::default() }
        }
    }
}

/// Resolves a provider config plus its OPTIONAL native secret into a runtime payload.
///
/// This keeps the worker honest about capability mismatches: if a provider is disabled or assigned
/// to the wrong purpose, the worker refuses before any network call starts. It deliberately does
/// NOT refuse on a missing API key. A key is a per-provider OPTION, not a precondition — a
/// local/LAN self-hosted server (LM Studio, Ollama, …) needs none — so we never pre-empt a provider
/// call on our own assumption that a key is required. A `None` key flows through to the transport,
/// which omits the `Authorization` header; only an error the PROVIDER itself returns (a real
/// 401/403, …) then surfaces as a failure.
pub(crate) fn resolve_provider_runtime(
    providers: &[AiProviderConfig],
    provider_id: &str,
    expected_purpose: AiProviderPurpose,
) -> Result<AiProviderRuntime> {
    let config = providers
        .iter()
        .find(|provider| provider.id == provider_id)
        .cloned()
        .with_context(|| format!("provider {provider_id} was not found in Settings"))?;
    // Honor the per-provider on/off: a provider the user disabled in Settings must never be
    // selected for a run, even when it is still the configured default and holds a stored key.
    // The "enable provider" wording is load-bearing — `queue_failure_from_error` maps it to the
    // `provider-disabled` queue code so a disabled provider surfaces as manual-review, not a retry.
    if !config.enabled {
        anyhow::bail!(
            "Provider {} is turned off in Settings — enable provider {} before using it.",
            config.name,
            config.name
        );
    }
    if config.purpose != expected_purpose {
        anyhow::bail!(
            "Provider {} is configured for {:?}, not {:?}.",
            config.name,
            config.purpose,
            expected_purpose
        );
    }
    // OPTIONAL key: a stored secret becomes the bearer token; its ABSENCE is not an error. We pass
    // the `Option` straight through so the transport can send NO `Authorization` header for a
    // keyless local endpoint, and a key-enforcing cloud server can answer with its own 401.
    let api_key = keyring_get_provider_api_key(provider_id)?.map(SecretString::from);
    Ok(AiProviderRuntime { config, api_key })
}

/// Resolves the embedding provider selected for a build/search request.
pub(crate) fn selected_embedding_provider_runtime(
    config: &AppConfig,
    preferred_id: Option<&str>,
) -> Result<AiProviderRuntime> {
    let provider_id = preferred_id
        .or(config.ai.embedding_provider_id.as_deref())
        .context("select an embedding provider in Settings before building the semantic index")?;
    resolve_provider_runtime(
        &config.ai.embedding_providers,
        provider_id,
        AiProviderPurpose::Embedding,
    )
}

/// Resolves the LLM provider selected for an assistant request.
pub(crate) fn selected_llm_provider_runtime(
    config: &AppConfig,
    preferred_id: Option<&str>,
) -> Result<AiProviderRuntime> {
    let provider_id = preferred_id
        .or(config.ai.llm_provider_id.as_deref())
        .context("select an LLM provider in Settings before using the assistant")?;
    resolve_provider_runtime(&config.ai.llm_providers, provider_id, AiProviderPurpose::Llm)
}

/// Resolves the embedding service the serving index was made with, for every read that may
/// use it (History and Ask searches, related pages, similar searches, search groups). `None`
/// while AI or semantic search is off: no service is looked up, no key is read and nothing is
/// sent, whatever asked (the UI hides semantic search then, but the commands are callable).
pub(crate) fn selected_optional_embedding_runtime(
    vault: &vault_core::Vault,
    config: &AppConfig,
) -> Result<Option<AiProviderRuntime>> {
    if vault_core::ensure_ai_capability_enabled(config, vault_core::AiCapability::SemanticIndex)
        .is_err()
    {
        return Ok(None);
    }
    let state = vault_core::semantic_index::load_state(&vault.with_config(config.clone()))?;
    let Some(pair) = state.serving else {
        return Ok(None);
    };
    let mut runtime = resolve_provider_runtime(
        &config.ai.embedding_providers,
        &pair.provider_id,
        AiProviderPurpose::Embedding,
    )?;
    runtime.config.default_model = pair.model;
    Ok(Some(runtime))
}

/// Adds an explicit lexical-fallback note when semantic provider resolution fails.
///
/// Emit a stable [`AiSearchNote::ProviderResolutionFailed`] CODE (carrying the opaque
/// transport error STRUCTURALLY) so the front end localizes it, and derive the legacy English
/// `notes` string from that SAME code via [`AiSearchNote::model_facing_text`] (model-facing /
/// persisted-trace only) — never push raw English prose onto the user-facing wire.
pub(crate) fn search_response_with_resolution_note(
    mut response: AiSearchResponse,
    resolution_error: Option<anyhow::Error>,
) -> AiSearchResponse {
    if let Some(error) = resolution_error {
        let note = AiSearchNote::ProviderResolutionFailed { reason: error.to_string() };
        response.notes.push(note.model_facing_text());
        response.note_codes.push(note);
    }
    response
}

/// Looks up the provider config referenced by a request before resolving secrets.
pub(crate) fn provider_config_for_request(
    config: &AppConfig,
    provider_id: Option<&str>,
    purpose: AiProviderPurpose,
) -> Result<AiProviderConfig> {
    let (provider_id, providers, empty_message) = match purpose {
        AiProviderPurpose::Embedding => (
            provider_id.or(config.ai.embedding_provider_id.as_deref()),
            &config.ai.embedding_providers,
            "select an embedding provider in Settings before building the semantic index",
        ),
        AiProviderPurpose::Llm => (
            provider_id.or(config.ai.llm_provider_id.as_deref()),
            &config.ai.llm_providers,
            "select an LLM provider in Settings before using the assistant",
        ),
    };
    let provider_id = provider_id.context(empty_message)?;
    providers
        .iter()
        .find(|provider| provider.id == provider_id)
        .cloned()
        .with_context(|| format!("provider {provider_id} was not found in Settings"))
}

/// Normalizes raw AI/provider failures into queue retry semantics.
///
/// Queue controls are part of the product contract: transient network or quota
/// failures can requeue with backoff, while configuration/purpose mismatches
/// must stop and surface as manual-review work.
pub(crate) fn queue_failure_from_error(error: &anyhow::Error) -> ai_queue::AiJobFailure {
    let message = format!("{error:#}");
    if let Some(service) = error.downcast_ref::<vault_core::EmbeddingServiceError>() {
        // Waiting can help a model load, but cannot change its kind or restore a missing ID.
        let retryable = service.model_error.is_none();
        return ai_queue::AiJobFailure {
            error_code: Some("service-unavailable".into()),
            error_message: service.message.clone().unwrap_or(message),
            model_error: service.model_error.clone(),
            retryable,
            retry_after_seconds: if retryable { 30 } else { 0 },
            summary: None,
        };
    }
    let lower = message.to_lowercase();
    let error_code = if lower.contains("api key") || lower.contains("store an api key") {
        Some("secret-missing".to_string())
    } else if lower.contains("model") && lower.contains("not found") {
        Some("bad-model".to_string())
    } else if lower.contains("enable provider") {
        Some("provider-disabled".to_string())
    } else if lower.contains("not configured for") || lower.contains("does not support") {
        Some("unsupported-capability".to_string())
    } else {
        Some("provider-error".to_string())
    };
    ai_queue::AiJobFailure {
        error_code,
        error_message: message,
        model_error: None,
        retryable: false,
        retry_after_seconds: 0,
        summary: Some("This AI job needs manual review before it can be replayed.".to_string()),
    }
}
