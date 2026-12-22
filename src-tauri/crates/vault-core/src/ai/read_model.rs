//! Responsibilities: expose AI readiness, serving state, counters and queue controls.
//! Not responsible for: provider execution, indexing loops or database ownership.
//! Failure modes: status opens another archive, counts mix models, recent-job pages hide work,
//! a read mutates recovery state, or an index read from another archive reads as ready.
//!
//! Operations receive Vault and use its Intelligence read pool.

use super::native_ledger::load_index_ledger;
use super::page_vectors::{self, Freshness, Generation};
use super::provider::ProviderReadiness;
use super::*;
use crate::models::{AiServingIndex, BUILT_IN_STATIC_EMBEDDING_PROVIDER_ID, StaticEmbeddingStatus};
use vault_store::{Db, Session};

/// Reports semantic-index readiness, queue state, and storage/readiness notes.
pub fn ai_index_status(vault: &crate::Vault) -> Result<AiIndexStatus> {
    let paths = vault.paths();
    let config = vault.config();
    let vectors = semantic_vector_state(vault)?;
    let static_embedding = static_embedding_status(paths, config);
    let config = config.clone();
    vault.read(Db::Intelligence, move |s| {
        let mut status = ai_index_status_from(&config, s, vectors, static_embedding)?;
        if !config.initialized && config.ai.enabled {
            status.state = "blocked".into();
            status.ready = false;
            status.warning = Some(ai_index_warning_text(&AiIndexWarning::ArchiveNotInitialized));
            status.warning_code = Some(AiIndexWarning::ArchiveNotInitialized);
        }
        Ok(status)
    })
}

/// File reads stay outside database closures so index I/O never holds a read session.
struct SemanticVectorState {
    index: crate::SemanticIndexState,
    /// The chosen model's published index and where it stands.
    chosen: Option<(Generation, Freshness)>,
    /// The serving model's.
    serving: Option<(Generation, Freshness)>,
    bytes: u64,
}

fn semantic_vector_state(vault: &crate::Vault) -> Result<SemanticVectorState> {
    let index = crate::semantic_index::load_state(vault)?;
    let read = |pair: &Option<crate::EmbeddingIndexRef>| -> Result<_> {
        Ok(match pair {
            Some(pair) => page_vectors::published(vault, &pair.provider_id, &pair.model)?,
            None => None,
        })
    };
    let chosen = read(&index.chosen)?;
    let serving =
        if index.serving == index.chosen { chosen.clone() } else { read(&index.serving)? };
    Ok(SemanticVectorState {
        index,
        chosen,
        serving,
        bytes: ai_sidecar::sidecar_storage_bytes(vault.paths()),
    })
}

/// When an index was last published, for an index whose ledger row has no time. A first build
/// publishes its manifest before it read a page: until a page is in it, nothing was indexed.
fn published_at(generation: &Generation) -> Option<String> {
    if !generation.complete && generation.pages == 0 && generation.vectors == 0 {
        return None;
    }
    chrono::DateTime::from_timestamp_millis(generation.built_at).map(|at| at.to_rfc3339())
}

/// Combines database counters with the index and model file state read before this session.
fn ai_index_status_from(
    config: &AppConfig,
    connection: &Session<'_>,
    vectors: SemanticVectorState,
    static_embedding: Option<StaticEmbeddingStatus>,
) -> Result<AiIndexStatus> {
    let mut queue_status = ai_queue::store::load_ai_queue_status(
        connection,
        config.ai.job_queue_paused,
        config.ai.job_queue_concurrency,
        AI_QUEUE_RECENT_LIMIT,
    )?;
    queue_status.semantic_index = vectors.index;
    let index_queue_counts = ai_queue::store::load_queue_job_counts(
        connection,
        &[AiQueueJobType::IndexBuild, AiQueueJobType::IndexClear],
    )?;

    let provider_readiness = embedding_provider_readiness(config);
    let ledger = match &queue_status.semantic_index.chosen {
        Some(pair) => load_index_ledger(connection, &pair.provider_id, &pair.model)?,
        None => AiIndexLedgerRow::default(),
    };
    let chosen = vectors.chosen.as_ref().map(|(generation, _)| generation);
    let indexed_items = chosen.map_or(0, |g| g.pages);
    let semantic_vector_count = chosen.map_or(0, |g| g.vectors);
    // A complete index of pages whose texts the service made no vectors for; an unusable
    // service is reported as degraded on its own.
    let vectors_missing = provider_readiness.available
        && chosen.is_some_and(|g| g.complete && g.pages > 0 && g.vectors == 0);
    let staleness_reason =
        vectors.chosen.as_ref().and_then(|(g, freshness)| page_vectors::staleness(g, *freshness));
    let last_indexed_at = ledger.last_indexed_at.clone().or_else(|| chosen.and_then(published_at));
    // Search reads the serving index: while a newly chosen model's index is built, the previous
    // complete one still answers, through the service it was made with, so semantic search stays
    // available while that service can be used (History reads `ready`).
    let chosen_serves = queue_status.semantic_index.serving.is_some()
        && queue_status.semantic_index.serving == queue_status.semantic_index.chosen;
    let serving = match &queue_status.semantic_index.serving {
        Some(pair) => {
            let at = if chosen_serves {
                last_indexed_at.clone()
            } else {
                load_index_ledger(connection, &pair.provider_id, &pair.model)?
                    .last_indexed_at
                    .or_else(|| vectors.serving.as_ref().and_then(|(g, _)| published_at(g)))
            };
            Some(AiServingIndex {
                provider_id: pair.provider_id.clone(),
                model: pair.model.clone(),
                indexed_items: vectors.serving.as_ref().map_or(0, |(g, _)| g.pages) as usize,
                last_indexed_at: at,
                chosen: chosen_serves,
            })
        }
        None => None,
    };
    let serving_usable = if chosen_serves {
        provider_readiness.available
    } else {
        queue_status.semantic_index.serving.as_ref().is_some_and(|pair| {
            config.ai.embedding_providers.iter().any(|p| p.id == pair.provider_id && p.enabled)
        })
    };
    // An index read from another archive serves nothing until every page is checked again.
    let ready = vectors
        .serving
        .as_ref()
        .is_some_and(|(g, freshness)| g.vectors > 0 && *freshness != Freshness::OtherArchive)
        && serving_usable;
    let (state, warning, warning_code) = ai_index_state_and_warning(
        config,
        &provider_readiness,
        &queue_status,
        &index_queue_counts,
        staleness_reason,
        ready,
        vectors_missing,
    );
    Ok(AiIndexStatus {
        enabled: config.ai.enabled,
        assistant_enabled: config.ai.assistant_enabled,
        mcp_enabled: config.ai.mcp_enabled,
        skill_enabled: config.ai.skill_enabled,
        state,
        ready,
        indexed_items: indexed_items as usize,
        serving,
        semantic_vector_count,
        static_embedding,
        last_indexed_at,
        llm_provider_id: config.ai.llm_provider_id.clone(),
        embedding_provider_id: config.ai.embedding_provider_id.clone(),
        queue_paused: queue_status.paused,
        queue_concurrency: queue_status.concurrency,
        queued_jobs: queue_status.queued,
        running_jobs: queue_status.running,
        failed_jobs: queue_status.failed,
        recent_jobs: queue_status.recent_jobs,
        recent_jobs_next_cursor: queue_status.recent_jobs_next_cursor,
        semantic_sidecar_bytes: vectors.bytes,
        warning,
        warning_code,
    })
}

/// Renders the English MODEL-facing / legacy text for an index-health warning CODE.
///
/// The wire now carries the stable [`AiIndexWarning`] CODE so the FE localizes it; this keeps the
/// legacy `AiIndexStatus.warning` string populated (for backward compatibility and any non-localizing
/// consumer) from the SAME code, so the code and its English rendering can never drift. Interpolated
/// variants compose the same sentence shape the prior `format!` calls produced.
pub(super) fn ai_index_warning_text(code: &AiIndexWarning) -> String {
    match code {
        AiIndexWarning::ArchiveNotInitialized => {
            "Initialize the archive before using AI analysis features.".to_string()
        }
        AiIndexWarning::NoEmbeddingProvider => {
            "Select an embedding provider in Settings before enabling semantic retrieval."
                .to_string()
        }
        AiIndexWarning::EmbeddingProviderMissing { provider_id } => {
            format!("Embedding provider {provider_id} is no longer available in Settings.")
        }
        AiIndexWarning::EmbeddingProviderDisabled { provider_name } => {
            format!("Enable provider {provider_name} before using semantic retrieval.")
        }
        AiIndexWarning::EmbeddingProviderNoApiKey { provider_name } => {
            format!(
                "Store an API key for provider {provider_name} before using semantic retrieval."
            )
        }
        AiIndexWarning::EmbeddingProviderNoModel { provider_name } => {
            format!(
                "Choose a default model for provider {provider_name} before using semantic retrieval."
            )
        }
        AiIndexWarning::IndexNotBuilt => {
            "Run Build index after configuring an embedding provider to enable semantic search."
                .to_string()
        }
        AiIndexWarning::IndexVectorsMissing => {
            "The semantic index has metadata rows but no vectors were written. Rebuild the index."
                .to_string()
        }
        AiIndexWarning::IndexStale { reason } => reason.model_facing_text().to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
fn ai_index_state_and_warning(
    config: &AppConfig,
    provider_readiness: &ProviderReadiness,
    queue_status: &AiQueueStatus,
    index_queue_counts: &ai_queue::QueueJobCounts,
    staleness_reason: Option<AiSemanticStaleness>,
    ready: bool,
    vectors_missing: bool,
) -> (String, Option<String>, Option<AiIndexWarning>) {
    let state = if !config.ai.enabled {
        "disabled".to_string()
    } else if !provider_readiness.available {
        "degraded".to_string()
    } else if index_queue_counts.running > 0 {
        "rebuilding".to_string()
    } else if queue_status.paused && index_queue_counts.queued > 0 {
        "paused".to_string()
    } else if vectors_missing {
        // Metadata rows but no vectors (F3): the index is present-but-unusable → degraded, not ready.
        "degraded".to_string()
    } else if staleness_reason.is_some() {
        "stale".to_string()
    } else if ready {
        "ready".to_string()
    } else if index_queue_counts.queued > 0 {
        "queued".to_string()
    } else {
        "empty".to_string()
    };
    // Keep the stable code and its model-facing text together.
    let (warning, warning_code) = if !provider_readiness.available {
        (provider_readiness.warning.clone(), provider_readiness.warning_code.clone())
    } else if vectors_missing {
        let code = AiIndexWarning::IndexVectorsMissing;
        (Some(ai_index_warning_text(&code)), Some(code))
    } else if let Some(reason) = staleness_reason {
        let code = AiIndexWarning::IndexStale { reason };
        (Some(ai_index_warning_text(&code)), Some(code))
    } else if config.ai.enabled && !ready {
        let code = AiIndexWarning::IndexNotBuilt;
        (Some(ai_index_warning_text(&code)), Some(code))
    } else {
        (None, None)
    };
    (state, warning, warning_code)
}

/// Resolves the built-in static embedding provider's readiness + download state for the UI (F1).
///
/// Returns `None` only when the merged config somehow lacks the built-in static provider (it is
/// normally always present via [`crate::models::merge_embedding_providers`]). `model_downloaded`
/// checks the consent-gated download target on disk (files present and verified, hashed only when
/// they changed since they last passed); `selected` mirrors the active embedding selection. Reads
/// only the config and the model folder (it may rewrite the verified marker), no network and no
/// archive, so it can be surfaced even before the archive is initialized. Every app snapshot asks
/// it, so it runs before the Intelligence read session opens.
fn static_embedding_status(
    paths: &ProjectPaths,
    config: &AppConfig,
) -> Option<StaticEmbeddingStatus> {
    let provider = config
        .ai
        .embedding_providers
        .iter()
        .find(|provider| provider.id == BUILT_IN_STATIC_EMBEDDING_PROVIDER_ID)?;
    let repo = if provider.default_model.trim().is_empty() {
        DEFAULT_STATIC_MODEL_REPO
    } else {
        provider.default_model.as_str()
    };
    let model_dir = open_model_directory(paths, repo).ok();
    let files = builtin_model_files().ok()?;
    let verified = model_dir.as_ref().filter(|dir| model_files_verified(dir.path(), files));
    let model_downloaded = verified.is_some();
    // On-disk size only AFTER the files are present + verified; 0 before download (the FE shows a
    // static pre-download estimate). Summed from the real files so the Settings card states the honest
    // footprint instead of a guess.
    let model_size_bytes = verified.map_or(0, |dir| static_model_size_bytes(dir.path(), files));
    Some(StaticEmbeddingStatus {
        provider_id: provider.id.clone(),
        model_repo: repo.to_string(),
        model_downloaded,
        selected: config.ai.embedding_provider_id.as_deref() == Some(provider.id.as_str()),
        is_default: true,
        // The honest pooled width (D4: read from the safetensors at load, never the 1536 the FE would
        // otherwise infer from an absent provider-config dimension).
        dimensions: STATIC_EMBEDDING_DIM,
        model_size_bytes,
    })
}

/// Sums the on-disk byte size of the static model's manifest files under `model_dir`.
///
/// A missing/unreadable file contributes 0 (defensive — the caller only calls this once the model is
/// present + verified, so every file should exist; a transient stat failure must not panic the status
/// read). One `stat` per file (3 files), so this is cheap.
fn static_model_size_bytes(model_dir: &std::path::Path, files: &[ModelFile]) -> u64 {
    files
        .iter()
        .map(|file| {
            std::fs::metadata(model_dir.join(file.name)).map(|meta| meta.len()).unwrap_or(0)
        })
        .sum()
}

/// Loads the persisted AI queue read model.
pub fn ai_queue_status(vault: &crate::Vault) -> Result<AiQueueStatus> {
    ai_queue::load_ai_queue_status(
        vault,
        vault.config().ai.job_queue_paused,
        vault.config().ai.job_queue_concurrency,
        AI_QUEUE_RECENT_LIMIT,
    )
}

/// How long after its last heartbeat a running AI job is considered orphaned + recoverable.
/// Mirrors the drain's `claim_next_ai_job(&conn, 300)` stale window so the kick signal and the
/// eventual stale-sweep + reclaim agree on which running jobs are dead.
const AI_QUEUE_RECOVERY_STALE_SECONDS: i64 = 300;

/// Counts AI queue jobs a background drain could make progress on right now — queued/stale work AND
/// jobs orphaned in `running` by a worker that died (app quit/crash).
///
/// This exists because the drain pool is spawned only when there is recoverable work; gating that on
/// the read-model `queued` count (which never sees an orphaned `running` job) let an interrupted index
/// build sit wedged across every launch and never resume. Polling this lets the next status tick kick
/// the drain, which reclaims the orphaned job from its persisted cursor.
pub fn recoverable_ai_jobs(vault: &crate::Vault) -> Result<u32> {
    ai_queue::count_recoverable_ai_jobs(vault, AI_QUEUE_RECOVERY_STALE_SECONDS)
}

/// Makes the saved jobs follow the updated Settings: semantic search turned off ends its builds,
/// and the queue's pause holds or releases the waiting jobs.
pub fn reconcile_ai_queue_controls(
    vault: &crate::Vault,
    previous_config: &AppConfig,
    next_config: &AppConfig,
) -> Result<()> {
    let indexes = |config: &AppConfig| config.ai.enabled && config.ai.semantic_index_enabled;
    if indexes(previous_config) && !indexes(next_config) {
        ai_queue::cancel_index_builds(vault)?;
    }
    if previous_config.ai.job_queue_paused != next_config.ai.job_queue_paused {
        if next_config.ai.job_queue_paused {
            ai_queue::pause_queued_jobs(vault)?;
        } else {
            ai_queue::resume_paused_jobs(vault)?;
        }
    }
    Ok(())
}

/// Describes what one configured AI provider can do inside PathKeep.
pub fn provider_capabilities(config: &AiProviderConfig) -> AiProviderCapabilityReport {
    let supports_embeddings = matches!(
        (config.purpose.clone(), config.request_format.clone()),
        (
            AiProviderPurpose::Embedding,
            AiRequestFormat::OpenAi
                | AiRequestFormat::Google
                | AiRequestFormat::Ollama
                | AiRequestFormat::LmStudio
        )
    );
    let supports_chat = matches!(config.purpose, AiProviderPurpose::Llm);
    let supports_streaming = supports_chat;
    let supports_interactive_chat_format = matches!(
        config.request_format,
        AiRequestFormat::OpenAi
            | AiRequestFormat::Anthropic
            | AiRequestFormat::Google
            | AiRequestFormat::Ollama
            | AiRequestFormat::LmStudio
    );
    let supports_tool_use = supports_chat && supports_interactive_chat_format;
    let supports_structured_output = supports_chat && supports_interactive_chat_format;
    AiProviderCapabilityReport {
        supports_chat,
        supports_embeddings,
        supports_streaming,
        supports_tool_use,
        supports_structured_output,
    }
}

/// Shapes a provider connection failure into a user-facing report.
pub fn provider_connection_failure_report(
    config: &AiProviderConfig,
    message: &str,
) -> AiProviderConnectionTestReport {
    let (error_code, action_hint, retry_hint) = classify_provider_error(message, false);
    AiProviderConnectionTestReport {
        provider_id: config.id.clone(),
        purpose: match config.purpose {
            AiProviderPurpose::Embedding => "embedding".to_string(),
            AiProviderPurpose::Llm => "llm".to_string(),
        },
        model: config.default_model.clone(),
        model_kind: None,
        ok: false,
        latency_ms: 0,
        capabilities: provider_capabilities(config),
        // Resolution failed before a runtime existed, so there is no probed LLM detail to add.
        llm_capabilities: None,
        error_code,
        action_hint,
        retry_hint,
        warnings: Vec::new(),
        message: message.to_string(),
    }
}

/// Builds the manual MCP/skill integration preview shown in Settings.
pub fn preview_ai_integrations(
    paths: &ProjectPaths,
    config: &AppConfig,
) -> Result<AiIntegrationPreview> {
    preview_integrations_for_executable(
        paths,
        config,
        std::env::current_exe().ok().as_deref(),
        &vault_build::AppImageEnv::current(),
    )
}

fn preview_integrations_for_executable(
    paths: &ProjectPaths,
    config: &AppConfig,
    executable: Option<&std::path::Path>,
    environment: &vault_build::AppImageEnv,
) -> Result<AiIntegrationPreview> {
    let package = executable.and_then(|path| environment.package_for(path));
    let executable = package
        .or(executable)
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "<path-to-pathkeep>".to_string());
    let mcp_command = if package.is_some() {
        // The copyable shell command needs one word even when the AppImage name contains spaces.
        format!("'{}' --worker mcp-server", executable.replace('\'', "'\\''"))
    } else {
        format!("{executable} --worker mcp-server")
    };
    let codex_skill = "# PathKeep Search\n\nUse this skill when the user wants evidence from PathKeep.\n\n1. Make sure the local MCP server is configured in your Codex MCP settings.\n2. Use the `search_history` tool to find visits relevant to the question.\n3. Quote the visit date, URL, and profile when answering.\n\nIf the archive is encrypted, remind the user that the database key must be available in the system keyring before MCP queries can work.\n".to_string();
    let mcp_config = json!({
        "mcpServers": {
            "pathkeep": {
                "command": executable,
                "args": ["--worker", "mcp-server"]
            }
        }
    });
    let providerless_note = if config.ai.embedding_provider_id.is_some() {
        "Semantic retrieval can use the configured embedding provider when the semantic index is built.".to_string()
    } else {
        "No embedding provider is selected right now, so MCP and external assistants fall back to lexical recall only. They still respect archive visibility and App Lock."
            .to_string()
    };
    Ok(AiIntegrationPreview {
        mcp_command,
        consent_summary:
            "External AI integrations stay local-first and explicit. PathKeep only exposes localhost MCP tools after you turn on AI + MCP in Settings, and the current app session must stay unlocked."
                .to_string(),
        manual_steps: vec![
            "Enable MCP or Skill integration in Settings first. Both are off by default.".to_string(),
            "Store the database key in the native keyring if the archive is encrypted, so background and MCP lookups can unlock the archive.".to_string(),
            "Copy the generated MCP JSON into your local MCP client configuration and restart that client.".to_string(),
            "Copy the generated skill markdown into your local skills directory if you want a reusable history-research workflow.".to_string(),
        ],
        capability_notes: vec![
            if config.ai.mcp_enabled {
                "MCP server toggle is currently enabled in saved Settings.".to_string()
            } else {
                "MCP server toggle is currently disabled in saved Settings.".to_string()
            },
            if config.ai.skill_enabled {
                if config.ai.mcp_enabled {
                    "Usage guide is enabled: the MCP server serves a read-only guide teaching connected tools how to query effectively. It exposes no extra data.".to_string()
                } else {
                    "Usage guide is enabled but unreachable: it is only served while the MCP server above is also on. It exposes no extra data when reachable.".to_string()
                }
            } else {
                "Usage guide is disabled in saved Settings, so connected tools receive only a short disabled notice instead of the querying guide.".to_string()
            },
            providerless_note,
        ],
        scope_boundary: vec![
            "Queries only see currently visible archive facts. Reverted visits stay hidden even if an old embedding row still exists.".to_string(),
            "If App Lock re-locks the session, MCP search returns a locked refusal instead of reading the archive behind the UI.".to_string(),
            "The MCP surface is localhost-only and never publishes the archive to a remote PathKeep service.".to_string(),
        ],
        audit_trace: vec![
            "Every MCP request is recorded as a dedicated `mcp_query` run in the unified archive ledger.".to_string(),
            "Assistant answers keep their provider snapshot, retrieval provider, and citations inside `ai_assistant_runs`.".to_string(),
            format!(
                "Derived AI state lives beside the archive at {} and can be cleared/rebuilt without touching canonical visits.",
                paths.app_root.display()
            ),
        ],
        generated_files: vec![
            crate::models::GeneratedFile {
                relative_path: vault_layout::spec(vault_layout::ArtifactId::McpIntegration).path.relative().to_string(),
                absolute_path: Some(
                    paths.artifact_path(vault_layout::ArtifactId::McpIntegration)
                        .display()
                        .to_string(),
                ),
                purpose: "Local MCP client configuration snippet for PathKeep.".to_string(),
                contents: serde_json::to_string_pretty(&mcp_config)?,
            },
            crate::models::GeneratedFile {
                relative_path: vault_layout::spec(vault_layout::ArtifactId::SkillIntegration).path.relative().to_string(),
                absolute_path: Some(
                    paths.artifact_path(vault_layout::ArtifactId::SkillIntegration)
                        .display()
                        .to_string(),
                ),
                purpose: "Codex skill starter that teaches an external assistant how to query PathKeep through MCP.".to_string(),
                contents: codex_skill,
            },
        ],
        warnings: if config.ai.mcp_enabled || config.ai.skill_enabled {
            Vec::new()
        } else {
            vec!["MCP and skill integration are both disabled in Settings right now.".to_string()]
        },
    })
}

#[cfg(all(test, target_os = "linux"))]
mod appimage_tests {
    use super::*;

    #[test]
    fn appimage_mcp_client_can_launch_after_the_mount_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::project_paths_with_root(dir.path());
        let desktop = dir.path().join(".mount_PathKeep/usr/bin/pathkeep-desktop");
        let image = dir.path().join("PathKeep Desktop.AppImage");
        std::fs::write(&image, []).unwrap();
        for (appdir, expected) in [(None, &desktop), (desktop.parent(), &image)] {
            let environment = vault_build::AppImageEnv {
                appdir: appdir.map(Into::into),
                appimage: Some(image.clone()),
            };
            let preview = preview_integrations_for_executable(
                &paths,
                &AppConfig::default(),
                Some(&desktop),
                &environment,
            )
            .unwrap();
            let config: serde_json::Value =
                serde_json::from_str(&preview.generated_files[0].contents).unwrap();
            let server = &config["mcpServers"]["pathkeep"];
            assert_eq!(server["command"], expected.to_str().unwrap());
            assert_eq!(server["args"], json!(["--worker", "mcp-server"]));
            let word = if appdir.is_some() {
                format!("'{}'", expected.display())
            } else {
                expected.display().to_string()
            };
            assert_eq!(preview.mcp_command, format!("{word} --worker mcp-server"));
        }
    }
}
