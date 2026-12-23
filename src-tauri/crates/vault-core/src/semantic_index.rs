//! Responsibilities: choose a serving index and expose its durable build state.
//! Not responsible for: secrets, model requests, queue mutations or archive scans.
use crate::ai::page_vectors;
use crate::{AppConfig, EmbeddingIndexRef, IndexBuildJob, SemanticIndexState, Vault, ai_queue};
use anyhow::Result;
use vault_store::{Db, OptionalRow, Session, params_owned as params};

/// Resolves selection without opening a provider or reading secrets.
pub fn chosen(config: &AppConfig) -> Option<EmbeddingIndexRef> {
    let id = config.ai.embedding_provider_id.as_deref()?;
    let provider = config.ai.embedding_providers.iter().find(|p| p.id == id)?;
    Some(EmbeddingIndexRef { provider_id: id.to_owned(), model: provider.default_model.clone() })
}

/// The pair's ledger state and the index version it was written for.
fn ledger(s: &Session<'_>, pair: &EmbeddingIndexRef) -> Result<Option<(String, String)>> {
    Ok(s.query_one(
        "SELECT state,index_version FROM ai_index_ledger WHERE provider_id=?1 AND model=?2",
        params![pair.provider_id, pair.model],
        |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?)),
    )
    .optional()?)
}

pub(crate) fn complete(s: &Session<'_>, pair: &EmbeddingIndexRef) -> Result<bool> {
    Ok(ledger(s, pair)?.is_some_and(|(state, version)| {
        state == "ready" && version == crate::ai::AI_INDEX_LEDGER_VERSION
    }))
}

/// The pair's index of visits from v0.5 or earlier was complete and no index of pages has
/// replaced it. Whether it can be moved is in its file (`unmovable`), which a session can't read.
pub(crate) fn left_by_v05(s: &Session<'_>, pair: &EmbeddingIndexRef) -> Result<bool> {
    Ok(ledger(s, pair)?.is_some_and(|(state, version)| {
        state == "ready" && version == crate::ai::PER_VISIT_LEDGER_VERSION
    }))
}

/// v0.5 left a complete index for the pair that this version can't copy from: it was made from an
/// older version of the page text, its files are gone, or the row was handed to 0.5.0, which
/// names none (`store_schema::embedding_rows`). Building the pair's index then sends every page
/// to the embedding service, as any first build does, and only the person starts one. An index
/// that can be copied from is moved by the pair's next automatic update.
pub(crate) fn unmovable(vault: &Vault, pair: &EmbeddingIndexRef) -> Result<bool> {
    let row = pair.clone();
    Ok(vault.read(Db::Intelligence, move |s| left_by_v05(s, &row))?
        && !page_vectors::copies_visits(vault, &pair.provider_id, &pair.model))
}

/// Uses ledger primary-key prefixes and the active-state job index, never the archive or
/// vectors; of an index v0.5 left, the header of its file.
pub fn load_state(vault: &Vault) -> Result<SemanticIndexState> {
    let config = vault.config().clone();
    Ok(with_files(vault, vault.read(Db::Intelligence, move |s| load_state_from(s, &config))?))
}

/// Adds to what the ledger says (`load_state_from`) what only the files can: whether the index
/// v0.5 left can be moved.
pub(crate) fn with_files(vault: &Vault, mut state: SemanticIndexState) -> SemanticIndexState {
    state.older_to_move = state.older_to_move
        && state
            .chosen
            .as_ref()
            .is_some_and(|pair| page_vectors::copies_visits(vault, &pair.provider_id, &pair.model));
    state
}

/// The state as the ledger and the queue have it; `with_files` completes it.
pub(crate) fn load_state_from(s: &Session<'_>, config: &AppConfig) -> Result<SemanticIndexState> {
    let chosen = chosen(config);
    let chosen_complete =
        chosen.as_ref().map(|pair| complete(s, pair)).transpose()?.unwrap_or(false);
    let older_to_move =
        chosen.as_ref().map(|pair| left_by_v05(s, pair)).transpose()?.unwrap_or(false);
    let serving = if chosen_complete {
        chosen.clone()
    } else {
        let mut completed = Vec::new();
        for provider in &config.ai.embedding_providers {
            completed.extend(s.query(
                "SELECT model,build_finished_at FROM ai_index_ledger WHERE provider_id=?1 AND state='ready' AND index_version=?2 AND build_finished_at IS NOT NULL",
                params![provider.id, crate::ai::AI_INDEX_LEDGER_VERSION], |r| Ok((r.get::<String>(1)?, EmbeddingIndexRef {
                    provider_id: provider.id.clone(), model: r.get(0)?,
                })))?);
        }
        completed.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.provider_id.cmp(&b.1.provider_id))
                .then_with(|| a.1.model.cmp(&b.1.model))
        });
        completed.into_iter().next().map(|(_, pair)| pair).or_else(|| chosen.clone())
    };
    let build = ai_queue::index_control::active_jobs(s)?.into_iter().find_map(|(job, payload)| {
        let pair = ai_queue::index_control::payload_pair(&payload, config);
        if chosen.is_none() || pair != chosen {
            return None;
        }
        let ai_queue::AiJobPayload::Index { progress, .. } = payload else {
            return None;
        };
        Some(IndexBuildJob {
            job_id: job.id,
            state: if job.state == "stale" { "queued".into() } else { job.state },
            paused_by: job.paused_by,
            pause_message: job.error_message,
            model_error: job.model_error,
            progress,
            done: progress.done,
            total: progress.total,
        })
    });
    Ok(SemanticIndexState { chosen, serving, chosen_complete, older_to_move, build })
}
