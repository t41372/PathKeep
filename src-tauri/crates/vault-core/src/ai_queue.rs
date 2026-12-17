//! Responsibilities: route queue operations and pause recovery through the Vault owner.
//! Not responsible for: providers, embeddings or schema installation.
//! Failure modes: claims lost after restart, finished work repeated, cancellation
//! overwritten, or jobs hidden beyond a status preview. Tests: tests and ai_queue_turso.

pub(crate) mod index_control;
#[cfg(test)]
mod index_control_tests;
pub(crate) mod store;
#[cfg(test)]
mod tests;
mod types;
use crate::{
    Vault,
    models::{
        AiAssistantRequest, AiIndexRequest, AiQueueJob, AiQueueJobState, AiQueueJobType,
        AiQueueStatus,
    },
    utils::now_rfc3339,
};
use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
pub use types::*;
use vault_store::{Db, Priority};

/// Continues the newest-first queue history without a lifetime record cap.
pub fn list_ai_jobs(vault: &Vault, cursor: Option<i64>, limit: usize) -> Result<AiJobPage> {
    vault.read(Db::Intelligence, move |s| store::list_jobs(s, cursor, limit))
}

/// Startup owns every lease; workers from the previous owner cannot still be alive.
pub(crate) fn recover_owner_claims(
    storage: &vault_store::Store,
    queue_paused: bool,
) -> vault_store::Result<()> {
    storage.write(Db::Intelligence, Priority::Interactive, move |s| {
        let now = now_rfc3339();
        s.execute("UPDATE ai_jobs SET state=CASE WHEN stop_requested=1 THEN 'cancelled' WHEN stop_requested=2 THEN 'paused' ELSE 'queued' END,
            lease_owner=NULL,lease_expires_at=NULL,updated_at=?1 WHERE state='running'", [now.as_str()])?;
        index_control::retire_ambiguous_progress(s)?;
        if !queue_paused {
            s.execute("UPDATE ai_jobs SET state='queued',stop_requested=0,available_at=?1 WHERE state='paused' AND error_code IS NULL", [now.as_str()])?;
        }
        retire_assistant_jobs(s, &now)?;
        Ok(())
    })
}

/// Why a questions-in-the-queue job ended without an answer; Background work says it in words.
pub const ASSISTANT_RETIRED: &str = "assistant-retired";

/// Ask answers as it streams (`ai_chat_send`) and no longer queues questions; an older archive may
/// still hold queued ones. Answering a question asked long ago helps no one, so they end as
/// cancelled with [`ASSISTANT_RETIRED`] instead of running, and are not tried again.
fn retire_assistant_jobs(s: &vault_store::Session<'_>, now: &str) -> vault_store::Result<()> {
    s.execute(
        "UPDATE ai_jobs SET state='cancelled',error_code=?2,
            error_message='Ask no longer answers questions in the background; this one was not answered.',
            finished_at=?1,updated_at=?1,lease_owner=NULL,lease_expires_at=NULL
         WHERE job_type='assistant' AND state NOT IN ('succeeded','failed','cancelled')",
        [now, ASSISTANT_RETIRED],
    )?;
    Ok(())
}

/// Uses the current owner for `enqueue_index_job`.
pub fn enqueue_index_job(
    vault: &Vault,
    request: &AiIndexRequest,
    paused: bool,
) -> Result<AiQueueJob> {
    let request = request.clone();
    let model = request
        .provider_id
        .as_ref()
        .and_then(|id| vault.config().ai.embedding_providers.iter().find(|p| &p.id == id))
        .map(|p| p.default_model.clone());
    vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        store::enqueue_index_job(s, &request, model.as_deref(), paused)
    })
}

/// Uses the current owner for `load_ai_queue_status`.
pub fn load_ai_queue_status(
    vault: &Vault,
    paused: bool,
    concurrency: u32,
    limit: usize,
) -> Result<AiQueueStatus> {
    let config = vault.config().clone();
    let mut status = vault.read(Db::Intelligence, move |s| {
        let mut status = store::load_ai_queue_status(s, paused, concurrency, limit)?;
        status.semantic_index = crate::semantic_index::load_state_from(s, &config)?;
        Ok(status)
    })?;
    status.semantic_index = crate::semantic_index::with_files(vault, status.semantic_index);
    Ok(status)
}

/// Uses the current owner for `load_queue_job_counts`.
pub fn load_queue_job_counts(
    vault: &Vault,
    job_types: &[AiQueueJobType],
) -> Result<QueueJobCounts> {
    let job_types = job_types.to_vec();
    vault.read(Db::Intelligence, move |s| store::load_queue_job_counts(s, &job_types))
}

/// Uses the current owner for `count_recoverable_ai_jobs`.
pub fn count_recoverable_ai_jobs(vault: &Vault, stale_after_seconds: i64) -> Result<u32> {
    vault.read(Db::Intelligence, move |s| store::count_recoverable_ai_jobs(s, stale_after_seconds))
}

/// Uses the current owner for `claim_next_ai_job`.
pub fn claim_next_ai_job(vault: &Vault, stale_after_seconds: i64) -> Result<Option<StoredAiJob>> {
    vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        store::claim_next_ai_job(s, stale_after_seconds)
    })
}

/// Uses the current owner for `claim_ai_job_by_id`.
pub fn claim_ai_job_by_id(
    vault: &Vault,
    job_id: i64,
    stale_after_seconds: i64,
) -> Result<Option<StoredAiJob>> {
    vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        store::claim_ai_job_by_id(s, job_id, stale_after_seconds)
    })
}

/// Uses the current owner for `heartbeat_ai_job`.
pub fn heartbeat_ai_job(vault: &Vault, job_id: i64) -> Result<()> {
    vault
        .write(Db::Intelligence, Priority::Interactive, move |s| store::heartbeat_ai_job(s, job_id))
}

/// Keeps where a running index build is with its job. `saved` says the build's files hold what
/// it read so far, which earns back the job's retries.
pub fn persist_index_progress(
    vault: &Vault,
    job_id: i64,
    progress: crate::IndexBuildProgress,
    saved: bool,
) -> Result<ProgressPersistOutcome> {
    vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        store::persist_index_progress(s, job_id, progress, saved)
    })
}

/// Uses the current owner for `mark_ai_job_succeeded`.
pub fn mark_ai_job_succeeded(
    vault: &Vault,
    job_id: i64,
    run_id: Option<i64>,
    summary: Option<&str>,
) -> Result<bool> {
    let summary = summary.map(str::to_owned);
    vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        store::mark_ai_job_succeeded(s, job_id, run_id, summary.as_deref())
    })
}

/// Uses the current owner for `mark_ai_job_failed`.
pub fn mark_ai_job_failed(
    vault: &Vault,
    job_id: i64,
    run_id: Option<i64>,
    failure: &AiJobFailure,
    paused: bool,
) -> Result<AiQueueJob> {
    // An archive closing under a job says nothing about the job: left running, the next open
    // queues it again, as it does after a quit.
    if vault.is_closing() {
        return load_ai_job(vault, job_id);
    }
    let failure = failure.clone();
    vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        store::mark_ai_job_failed(s, job_id, run_id, &failure, paused)
    })
}

/// Uses the current owner for `ai_job_stop_requested`.
pub fn ai_job_stop_requested(vault: &Vault, job_id: i64) -> Result<bool> {
    vault.read(Db::Intelligence, move |s| store::ai_job_stop_requested(s, job_id))
}

/// Uses the current owner for `mark_running_ai_job_cancelled`. A rebuild that stops cancelled,
/// not paused, leaves no files.
pub fn mark_running_ai_job_cancelled(
    vault: &Vault,
    job_id: i64,
    summary: Option<&str>,
) -> Result<AiQueueJob> {
    let summary = summary.map(str::to_owned);
    let (job, payload) = vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        let job = store::mark_running_ai_job_cancelled(s, job_id, summary.as_deref())?;
        Ok((job, store::load_ai_job_payload(s, job_id).ok()))
    })?;
    if job.state == "cancelled" {
        discard_cancelled_rebuild(vault, payload.as_ref());
    }
    Ok(job)
}

/// Uses the current owner for `replay_ai_job`.
pub fn replay_ai_job(vault: &Vault, job_id: i64, paused: bool) -> Result<AiQueueJob> {
    vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        store::replay_ai_job(s, job_id, paused)
    })
}

/// Ends every index job, as a reset does before it starts a rebuild from nothing. A rebuild
/// that was not running leaves no files at once; a running one stops at its next check and
/// leaves none then.
pub fn clear_index_jobs(vault: &Vault) -> Result<usize> {
    let (cleared, ended) = vault.write(Db::Intelligence, Priority::Interactive, |s| {
        let ended: Vec<AiJobPayload> = index_control::all_active_index_jobs(s)?
            .into_iter()
            .filter(|(job, _)| job.state != "running")
            .map(|(_, payload)| payload)
            .collect();
        Ok((store::clear_index_jobs(s)?, ended))
    })?;
    for payload in &ended {
        discard_cancelled_rebuild(vault, Some(payload));
    }
    Ok(cleared)
}

/// Uses the current owner for `cancel_ai_job`. A rebuild that was not running leaves no files
/// at once; a running one stops at its next check and leaves none then.
pub fn cancel_ai_job(vault: &Vault, job_id: i64) -> Result<AiQueueJob> {
    let (job, payload) = vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        let job = store::cancel_ai_job(s, job_id)?;
        Ok((job, store::load_ai_job_payload(s, job_id).ok()))
    })?;
    if job.state == "cancelled" {
        discard_cancelled_rebuild(vault, payload.as_ref());
    }
    Ok(job)
}

/// Ends every unfinished build, as turning semantic search off does: no page is read or sent to
/// the embedding service after that. What an update saved stays, and the build asked for when it
/// is turned on again goes on after it. Clearing an index goes on, because it only deletes.
pub fn cancel_index_builds(vault: &Vault) -> Result<()> {
    let ended = vault.write(Db::Intelligence, Priority::Interactive, |s| {
        let mut ended = Vec::new();
        for (job, payload) in index_control::active_jobs(s)? {
            if store::cancel_ai_job(s, job.id)?.state == "cancelled" {
                ended.push(payload);
            }
        }
        Ok(ended)
    })?;
    for payload in &ended {
        discard_cancelled_rebuild(vault, Some(payload));
    }
    Ok(())
}

/// A cancelled rebuild leaves no files: the index it would have replaced stays, and no job goes
/// on with it. One that cannot be removed now is dropped by the next update.
fn discard_cancelled_rebuild(vault: &Vault, payload: Option<&AiJobPayload>) {
    if let Some(AiJobPayload::Index { request, model: Some(model), .. }) = payload
        && request.full_rebuild
        && let Some(provider) = request.provider_id.as_deref()
        && let Err(error) = crate::ai::page_vectors::discard_rebuild(vault, provider, model)
    {
        eprintln!("Removing a cancelled rebuild of the semantic index: {error:#}");
    }
}

/// Uses the current owner for `pause_queued_jobs`.
pub fn pause_queued_jobs(vault: &Vault) -> Result<usize> {
    vault.write(Db::Intelligence, Priority::Interactive, store::pause_queued_jobs)
}

/// Uses the current owner for `resume_paused_jobs`.
pub fn resume_paused_jobs(vault: &Vault) -> Result<usize> {
    vault.write(Db::Intelligence, Priority::Interactive, store::resume_paused_jobs)
}

/// Uses the current owner for `load_ai_job`.
pub fn load_ai_job(vault: &Vault, job_id: i64) -> Result<AiQueueJob> {
    vault.read(Db::Intelligence, move |s| store::load_ai_job(s, job_id))
}

/// Uses the current owner for `load_ai_job_payload`.
pub fn load_ai_job_payload(vault: &Vault, job_id: i64) -> Result<AiJobPayload> {
    vault.read(Db::Intelligence, move |s| store::load_ai_job_payload(s, job_id))
}

/// Deduplicates a user build or conditionally enqueues the after-backup update in one transaction.
/// An update after a backup that brought the index nothing to read is not asked for. A change
/// committed after that check comes with its own backup's request, or the request a finished
/// build makes when the feeds moved on while it ran. Nor is the build that would replace an
/// index v0.5 left that can't be moved: it waits for the person (`semantic_index::unmovable`).
pub fn request_index_job(
    vault: &Vault,
    request: &AiIndexRequest,
    automatic: bool,
) -> Result<Option<AiQueueJob>> {
    let (request, config) = (request.clone(), vault.config().clone());
    if automatic
        && let Some(pair) = crate::semantic_index::chosen(&config)
        && (!crate::ai::page_vectors::has_work(vault, &pair.provider_id, &pair.model)?
            || crate::semantic_index::unmovable(vault, &pair)?)
    {
        return Ok(None);
    }
    vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        index_control::request_index_job(s, &config, &request, automatic)
    })
}

/// What an opened archive owes its semantic index. When updates after backups are on, it gets
/// the update a backup would ask for, if its index has something to read: an archive a restore
/// or an import put in place (its index was read from another one, and searches say it is being
/// checked), or a model whose index of visits from v0.5 or earlier was complete and can be
/// copied from (the update moves it over). Returns the jobs a drain can take, so a build the
/// last session left queued or interrupted goes on without Settings open.
pub fn resume_index_work(vault: &Vault) -> Result<u32> {
    let config = vault.config();
    if config.ai.enabled && config.ai.semantic_index_enabled && config.ai.auto_index_after_backup {
        request_index_job(vault, &AiIndexRequest::default(), true)?;
    }
    crate::recoverable_ai_jobs(vault)
}

/// The window and bridge submit the same setup completion to one live owner. Keep only job
/// IDs in the process that issued them; replayable job payloads carry no transfer identity.
pub fn request_setup_build(
    vault: &Vault,
    request: &AiIndexRequest,
    transfer_id: &str,
) -> Result<(i64, bool)> {
    anyhow::ensure!(
        request.provider_id.as_deref() == Some(crate::BUILT_IN_STATIC_EMBEDDING_PROVIDER_ID)
            && request.scope == crate::ReembedScope::Incremental
            && !request.clear_only
            && !request.full_rebuild
            && request.limit.is_none(),
        "model setup requires an incremental build for the built-in provider"
    );
    index_control::requested_pair(vault.config(), request)?;
    let repository = crate::model_dir_for_repo(vault.paths(), crate::DEFAULT_STATIC_MODEL_REPO);
    crate::ai::model_download::builds::enqueue_once(&repository, transfer_id, || {
        // The writer can have waited behind other work. Read the live selection at
        // enqueue, with the request still pinned to the built-in provider.
        let paths = vault.paths().clone();
        let request = request.clone();
        vault.write(Db::Intelligence, Priority::Interactive, move |s| {
            let config = crate::load_config(&paths)?;
            crate::ensure_ai_capability_enabled(&config, crate::AiCapability::SemanticIndex)?;
            Ok(index_control::request_index_job(s, &config, &request, false)?
                .context("setup build must return a job")?
                .id)
        })
    })
}

/// Stops an index build at its last saved piece; replay goes on from there.
pub fn pause_ai_job(vault: &Vault, job_id: i64) -> Result<AiQueueJob> {
    vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        index_control::pause_ai_job(s, job_id)
    })
}

/// Keeps a partially executed job from being advertised as a complete index.
pub fn mark_index_job_incomplete(vault: &Vault, job_id: i64) -> Result<()> {
    vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        index_control::mark_incomplete(s, job_id)
    })
}

/// Keeps a retry drain alive until due work can be claimed, even with every UI closed.
pub fn next_index_retry_at(vault: &Vault) -> Result<Option<String>> {
    vault.read(Db::Intelligence, |s| {
        use vault_store::OptionalRow;
        Ok(s.query_one("SELECT available_at FROM ai_jobs WHERE state='queued' AND job_type IN ('index-build','index-clear') ORDER BY available_at LIMIT 1", (), |r| Ok(r.get(0)?)).optional()?)
    })
}

/// Adds a cleanup warning after the job outcome is settled, preserving the index and job state.
pub fn fail_index_cleanup(vault: &Vault, job_id: i64, message: &str) -> Result<()> {
    eprintln!("PathKeep index job {job_id} cleanup failed: {message}");
    let message = format!("Index cleanup failed; the next job will retry: {message}");
    vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        s.execute(
            "UPDATE ai_jobs SET summary=COALESCE(summary || ' ', '') || ?1 WHERE id=?2",
            vault_store::params![message, job_id],
        )?;
        Ok(())
    })
}
