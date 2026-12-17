//! Responsibilities: the `runs` rows of AI work, and the ledger row of each model's index: the
//! mirror of its files that says whether it is complete, and when it was last built or failed.
//! Not responsible for: vectors, model calls or search candidate selection.
//! Failure modes: the ledger says ready for an index that is not complete, a stop that won
//! over a success is recorded as a success, or changes committed while a build ran wait for
//! the next backup.

use super::*;
use vault_store::{OptionalRow, Session, params_owned as params};

/// The ledger row of one provider/model pair, as status reads it.
#[derive(Debug, Clone, Default)]
pub(super) struct AiIndexLedgerRow {
    pub last_indexed_at: Option<String>,
}

/// Returns the host timezone name recorded into unified AI runs.
pub(super) fn current_timezone_name() -> String {
    get_timezone().unwrap_or_else(|_| "UTC".to_string())
}

pub(super) fn load_index_ledger(
    s: &Session<'_>,
    provider: &str,
    model: &str,
) -> Result<AiIndexLedgerRow> {
    Ok(s.query_one(
        "SELECT last_indexed_at FROM ai_index_ledger WHERE provider_id=?1 AND model=?2",
        params![provider, model],
        |r| Ok(AiIndexLedgerRow { last_indexed_at: r.get(0)? }),
    )
    .optional()?
    .unwrap_or_default())
}

pub(super) fn begin_ai_run(
    vault: &crate::Vault,
    run_type: &str,
    trigger: &str,
    stats_json: serde_json::Value,
) -> Result<i64> {
    let run_type = run_type.to_owned();
    let trigger = trigger.to_owned();
    vault.write(vault_store::Db::Archive, vault_store::Priority::Batch, move |connection| {
        let run_type = run_type.as_str();
        let trigger = trigger.as_str();

        let started_at = now_rfc3339();
        let id = connection.query_one(
            "INSERT INTO runs (
           run_type,
           trigger,
           started_at,
           timezone,
           status,
           profile_scope_json,
           warnings_json,
           stats_json,
           due_only
         )
         VALUES (?1, ?2, ?3, ?4, 'running', '[]', '[]', ?5, 0) RETURNING id",
            params![
                run_type,
                trigger,
                started_at,
                current_timezone_name(),
                serde_json::to_string(&stats_json)?,
            ],
            |r| Ok(r.get::<i64>(0)?),
        )?;
        Ok(id)
    })
}

pub(super) fn finalize_ai_run_success(
    vault: &crate::Vault,
    run_id: i64,
    stats_json: serde_json::Value,
) -> Result<()> {
    vault.write(vault_store::Db::Archive, vault_store::Priority::Batch, move |connection| {
        let finished_at = now_rfc3339();
        connection.execute(
            "UPDATE runs
         SET finished_at = ?1,
             status = 'success',
             error_message = NULL,
             warnings_json = '[]',
             stats_json = ?2
         WHERE id = ?3 AND status = 'running'",
            params![finished_at, serde_json::to_string(&stats_json)?, run_id],
        )?;
        Ok(())
    })
}

/// Ends an AI run that failed with `error`, `interrupted` when it was cancelled. The caller goes
/// on to return `error`, so a failure to record the end is printed rather than returned (it hid
/// why the run failed); the next time the archive opens, a run left running is interrupted.
pub(super) fn end_failed_ai_run(
    vault: &crate::Vault,
    run_id: i64,
    error: &anyhow::Error,
    stats_json: serde_json::Value,
) {
    let status = crate::archive::write_runs::failure_status(error);
    let message = format!("{error:#}");
    let recorded =
        vault.write(vault_store::Db::Archive, vault_store::Priority::Batch, move |connection| {
            connection.execute(
                "UPDATE runs
             SET finished_at = ?1,
                 status = ?2,
                 error_message = ?3,
                 stats_json = ?4
             WHERE id = ?5 AND status = 'running'",
                params![
                    now_rfc3339(),
                    status,
                    message.as_str(),
                    serde_json::to_string(&stats_json)?,
                    run_id
                ],
            )?;
            Ok(())
        });
    if let Err(recording) = recorded {
        eprintln!(
            "pathkeep: AI run {run_id} failed ({error:#}), and so did recording it: {recording:#}"
        );
    }
}

/// The ledger's state for a model's index as its files are now: `ready` only when the index
/// published for it is complete and made with this provider as configured.
fn ledger_state(vault: &crate::Vault, provider: &AiProviderRuntime) -> Result<&'static str> {
    let generation =
        super::page_vectors::current(vault, &provider.config.id, &provider.config.default_model)?;
    Ok(if generation.is_some_and(|g| g.complete && g.matches(&provider.config)) {
        "ready"
    } else {
        "incomplete"
    })
}

/// Records that a build or a clear of a model's index started. A complete index stays `ready`
/// while it runs: it keeps serving until the build publishes.
pub(super) fn record_index_ledger_start(
    vault: &crate::Vault,
    provider: &AiProviderRuntime,
    run_id: i64,
    started_at: &str,
    request: &AiIndexRequest,
) -> Result<()> {
    let state = match ledger_state(vault, provider)? {
        "ready" => "ready",
        _ if request.clear_only => "clearing",
        _ => "building",
    };
    let (id, model, started_at) =
        (provider.config.id.clone(), provider.config.default_model.clone(), started_at.to_owned());
    vault.write(vault_store::Db::Intelligence, vault_store::Priority::Batch, move |s| {
        s.execute(
            "INSERT INTO ai_index_ledger (
           provider_id, model, sidecar_table, index_version, state, source_watermark,
           last_run_id, build_started_at, build_finished_at, last_indexed_at, last_cleared_at,
           last_failure_at, failure_reason
         )
         VALUES (?1, ?2, '', ?3, ?4, 0, ?5, ?6, NULL, NULL, NULL, NULL, NULL)
         ON CONFLICT(provider_id, model) DO UPDATE SET
           index_version = excluded.index_version,
           state = excluded.state,
           last_run_id = excluded.last_run_id,
           build_started_at = excluded.build_started_at,
           last_failure_at = NULL,
           failure_reason = NULL",
            params![id, model, AI_INDEX_LEDGER_VERSION, state, run_id, started_at],
        )?;
        Ok(())
    })
}

/// Keeps the queue outcome and its explanation at the same commit as the ledger's.
pub(super) struct IndexJobSuccess {
    pub id: i64,
    pub summary: String,
}

/// Records a finished build or clear, unless a stop requested for its job won over this
/// success: then it writes nothing and returns false, which the build reports as stopped. In
/// the same commit, a build whose index read the feeds only to `read` asks for the next build
/// when they moved on meanwhile: a backup that finished while it ran found it running and asked
/// for none.
pub(super) fn record_index_ledger_success(
    vault: &crate::Vault,
    provider: &AiProviderRuntime,
    run_id: i64,
    finished_at: &str,
    request: &AiIndexRequest,
    read: Option<super::page_vectors::Positions>,
    queue_job: Option<IndexJobSuccess>,
) -> Result<bool> {
    let state = if request.clear_only { "cleared" } else { ledger_state(vault, provider)? };
    let config = match (&queue_job, &read) {
        (Some(_), Some(_)) => Some(crate::load_config(vault.paths())?),
        _ => None,
    };
    let provider = provider.clone();
    let finished_at = finished_at.to_owned();
    vault.write(vault_store::Db::Intelligence, vault_store::Priority::Batch, move |s| {
        if let Some(job) = &queue_job {
            let can_finish = s.query_one(
                "SELECT state='running' AND stop_requested=0 FROM ai_jobs WHERE id=?1",
                [job.id],
                |r| Ok(r.get::<i64>(0)?),
            )? != 0;
            if !can_finish {
                return Ok(false);
            }
        }
        s.execute(
            "UPDATE ai_index_ledger
         SET state = ?1,
             index_version = ?2,
             last_run_id = ?3,
             build_finished_at = CASE WHEN ?1 = 'incomplete' THEN build_finished_at ELSE ?4 END,
             last_indexed_at = CASE WHEN ?1 = 'ready' THEN ?4 ELSE last_indexed_at END,
             last_cleared_at = CASE WHEN ?1 = 'cleared' THEN ?4 ELSE last_cleared_at END,
             last_failure_at = NULL,
             failure_reason = NULL
         WHERE provider_id = ?5 AND model = ?6",
            params![
                state,
                AI_INDEX_LEDGER_VERSION,
                run_id,
                finished_at.as_str(),
                provider.config.id.as_str(),
                provider.config.default_model.as_str(),
            ],
        )?;
        if let Some(job) = &queue_job {
            // Queue success is irrevocable at the same point as the ledger's.
            crate::ai_queue::store::mark_ai_job_succeeded(
                s,
                job.id,
                Some(run_id),
                Some(&job.summary),
            )?;
            if let (Some(config), Some(read)) = (&config, &read) {
                follow_up(s, config, &provider, read)?;
            }
        }
        Ok(true)
    })
}

/// Asks for the next build of the chosen model's index when the feeds moved past what this one
/// read, and builds after backups are on.
fn follow_up(
    s: &Session<'_>,
    config: &AppConfig,
    provider: &AiProviderRuntime,
    read: &super::page_vectors::Positions,
) -> Result<()> {
    if !(config.ai.enabled && config.ai.semantic_index_enabled && config.ai.auto_index_after_backup)
    {
        return Ok(());
    }
    let Some(chosen) = crate::semantic_index::chosen(config) else { return Ok(()) };
    if chosen.provider_id == provider.config.id
        && chosen.model == provider.config.default_model
        && super::page_vectors::moved_on(s, read)?
    {
        crate::ai_queue::index_control::request_index_job(
            s,
            config,
            &AiIndexRequest::default(),
            true,
        )?;
    }
    Ok(())
}

/// Records a build or clear that failed or stopped. A complete index stays `ready`: it serves
/// as it did.
pub(super) fn record_index_ledger_failure(
    vault: &crate::Vault,
    provider: &AiProviderRuntime,
    run_id: i64,
    error_message: &str,
) -> Result<()> {
    let state = ledger_state(vault, provider)?;
    let (id, model) = (provider.config.id.clone(), provider.config.default_model.clone());
    let error_message = error_message.to_owned();
    vault.write(vault_store::Db::Intelligence, vault_store::Priority::Batch, move |s| {
        s.execute(
            "UPDATE ai_index_ledger
         SET state = ?1,
             index_version = ?2,
             last_run_id = ?3,
             last_failure_at = ?4,
             failure_reason = ?5
         WHERE provider_id = ?6 AND model = ?7",
            params![
                state,
                AI_INDEX_LEDGER_VERSION,
                run_id,
                now_rfc3339(),
                error_message,
                id,
                model
            ],
        )?;
        Ok(())
    })
}
