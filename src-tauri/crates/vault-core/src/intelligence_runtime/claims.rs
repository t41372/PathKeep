//! Not responsible for: archive ingestion, provider execution or connection ownership.
//! Failure modes: duplicate claims, lost recovery progress, overwritten cancellation,
//! hidden jobs, or a read initializes storage. Tests: runtime native queue regressions.
//! Queue claim and scheduling-order helpers.
//!
//! ## Responsibilities
//! - Claim deterministic and enrichment jobs safely under compare-and-set SQL.
//! - Surface the next runnable queue items in worker execution order.

use super::*;
use crate::utils::now_rfc3339;
use vault_store::{OptionalRow, Session, params_owned as params};

pub fn intelligence_job_stop_requested_in_session(
    connection: &Session<'_>,
    job_id: i64,
) -> Result<bool> {
    connection
        .query_one(
            "SELECT stop_requested
             FROM intelligence_jobs
             WHERE id = ?1",
            [job_id],
            |row| Ok(row.get::<i64>(0)?),
        )
        .optional()
        .map(|value| value.unwrap_or(0) != 0)
        .with_context(|| format!("loading stop flag for intelligence job {job_id}"))
}

/// Claims one Core Intelligence job by id and returns its request payload.
pub fn claim_core_intelligence_job_in_session(
    connection: &Session<'_>,
    job_id: i64,
) -> Result<Option<DeterministicRebuildJobPayload>> {
    let now = now_rfc3339();
    let lease_owner = lease_owner_label();
    let lease_expires_at = lease_expires_at(INTELLIGENCE_JOB_LEASE_SECONDS);
    let updated = connection.execute(
        "UPDATE intelligence_jobs
         SET state = 'running',
             trigger_cursor=COALESCE((SELECT MAX(id) FROM intelligence_job_triggers WHERE job_id=?4),0),
             attempt = attempt + 1,
             started_at = COALESCE(started_at, ?1),
             finished_at = NULL,
             updated_at = ?1,
             heartbeat_at = ?1,
             lease_owner = ?2,
             lease_expires_at = ?3,
             last_error = NULL,
             cancellation_reason = NULL,
             stop_requested = 0
         WHERE id = ?4
           AND state = 'queued'",
        params![now, lease_owner, lease_expires_at, job_id],
    )?;
    if updated == 0 {
        return Ok(None);
    }
    let payload_json = connection.query_one(
        "SELECT payload_json FROM intelligence_jobs WHERE id=?1",
        [job_id],
        |r| Ok(r.get::<String>(0)?),
    )?;
    match serde_json::from_str::<DeterministicRebuildJobPayload>(&payload_json) {
        Ok(payload) => Ok(Some(payload)),
        Err(error) => {
            let message = format!("parsing Core Intelligence payload for job {job_id}: {error}");
            mark_intelligence_job_failed_in_session(connection, job_id, &message)?;
            Err(error)
                .with_context(|| format!("parsing Core Intelligence payload for job {job_id}"))
        }
    }
}

/// Claims one full rebuild job by id and returns its request payload when the row matches.
pub fn claim_deterministic_rebuild_job_in_session(
    connection: &Session<'_>,
    job_id: i64,
) -> Result<Option<DeterministicRebuildJobPayload>> {
    Ok(claim_core_intelligence_job_in_session(connection, job_id)?
        .filter(|payload| payload.job_type == RebuildMode::FullRebuild.job_type()))
}

pub(crate) fn claim_enrichment_job_by_id(
    connection: &Session<'_>,
    job_id: i64,
) -> Result<Option<ClaimedEnrichmentJob>> {
    claim_typed_enrichment_job_by_id(connection, job_id, ENRICHMENT_JOB_TYPE)
}

/// Claims one queued content-fetch job by id (W-ENRICH-1). Mirrors [`claim_enrichment_job_by_id`] but
/// scoped to the `content-fetch` job type so the two drain lanes never claim each other's rows.
pub(crate) fn claim_content_fetch_job_by_id(
    connection: &Session<'_>,
    job_id: i64,
) -> Result<Option<ClaimedEnrichmentJob>> {
    // Cancellation can commit between scheduling and the claim. Physical
    // deletion follows later, so a queued state alone cannot grant the claim.
    if job_id <= crate::enrichment::fetch_backlog::boundary(connection)? {
        return Ok(None);
    }
    claim_typed_enrichment_job_by_id(connection, job_id, CONTENT_FETCH_JOB_TYPE)
}

/// Shared claim for the enrichment-shaped queues (offline enrichment + content-fetch), scoped by type.
fn claim_typed_enrichment_job_by_id(
    connection: &Session<'_>,
    job_id: i64,
    job_type: &str,
) -> Result<Option<ClaimedEnrichmentJob>> {
    let snapshot = connection
        .query_one(
            "SELECT plugin_id, attempt, payload_json
             FROM intelligence_jobs
             WHERE id = ?1
               AND job_type = ?2
               AND state = 'queued'",
            params![job_id, job_type],
            |row| Ok((row.get::<String>(0)?, row.get::<i64>(1)?, row.get::<String>(2)?)),
        )
        .optional()?;
    let Some((plugin_id, attempt, payload_json)) = snapshot else {
        return Ok(None);
    };
    let payload = match serde_json::from_str::<EnrichmentJobPayload>(&payload_json) {
        Ok(payload) => payload,
        Err(error) => {
            quarantine_queued_intelligence_job(
                connection,
                job_id,
                &format!("parsing enrichment payload for job {job_id}: {error}"),
            )?;
            return Err(error)
                .with_context(|| format!("parsing enrichment payload for job {job_id}"));
        }
    };
    let claimed_at = now_rfc3339();
    if !try_claim_enrichment_job(connection, job_id, &claimed_at)? {
        return Ok(None);
    }

    Ok(Some(ClaimedEnrichmentJob {
        id: job_id,
        plugin_id,
        attempt: attempt.max(0) as usize + 1,
        payload,
    }))
}

/// Moves an unclaimable queued row to a terminal, reviewable state.
///
/// Payload decoding happens before the enrichment compare-and-set claim. Without this transition,
/// one malformed head row remains `queued` and every bounded worker immediately selects it again.
fn quarantine_queued_intelligence_job(
    connection: &Session<'_>,
    job_id: i64,
    error: &str,
) -> Result<bool> {
    let now = now_rfc3339();
    let updated = connection.execute(
        "UPDATE intelligence_jobs
         SET state = 'failed',
             finished_at = ?1,
             heartbeat_at = ?1,
             lease_owner = NULL,
             lease_expires_at = NULL,
             updated_at = ?1,
             last_error = ?2
         WHERE id = ?3
           AND state = 'queued'",
        params![now, error, job_id],
    )?;
    Ok(updated == 1)
}

pub(super) fn try_claim_enrichment_job(
    connection: &Session<'_>,
    job_id: i64,
    claimed_at: &str,
) -> Result<bool> {
    let lease_owner = lease_owner_label();
    let lease_expires_at = lease_expires_at(INTELLIGENCE_JOB_LEASE_SECONDS);
    let updated = connection.execute(
        "UPDATE intelligence_jobs
         SET state = 'running',
             trigger_cursor=COALESCE((SELECT MAX(id) FROM intelligence_job_triggers WHERE job_id=?4),0),
             attempt = attempt + 1,
             started_at = COALESCE(started_at, ?1),
             finished_at = NULL,
             updated_at = ?1,
             heartbeat_at = ?1,
             lease_owner = ?2,
             lease_expires_at = ?3,
             last_error = NULL,
             cancellation_reason = NULL,
             stop_requested = 0
         WHERE id = ?4
           AND state = 'queued'",
        params![claimed_at, lease_owner, lease_expires_at, job_id],
    )?;
    Ok(updated == 1)
}

/// Returns the next queued intelligence job in worker execution order.
pub fn next_queued_intelligence_job_in_session(
    connection: &Session<'_>,
) -> Result<Option<QueuedIntelligenceJob>> {
    super::recovery::recover_expired_intelligence_jobs(connection)?;
    connection
        .query_one(
            &format!(
                "SELECT id, job_type
             FROM {INSIGHTS_JOBS}
             WHERE state = 'queued'
               AND job_type IN (?1, ?2, ?3, ?4)
             ORDER BY priority ASC,
                      scheduled_at ASC,
                      id ASC
             LIMIT 1"
            ),
            [
                VISIT_DERIVE_JOB_TYPE,
                DAILY_ROLLUP_JOB_TYPE,
                STRUCTURAL_REBUILD_JOB_TYPE,
                FULL_REBUILD_JOB_TYPE,
            ],
            |row| Ok(QueuedIntelligenceJob { id: row.get(0)?, job_type: row.get(1)? }),
        )
        .optional()
        .context("loading next queued intelligence job")
}

/// Returns the next queued enrichment job in execution order.
pub fn next_queued_enrichment_job_in_session(connection: &Session<'_>) -> Result<Option<i64>> {
    super::recovery::recover_expired_intelligence_jobs(connection)?;
    connection
        .query_one(
            "SELECT id
             FROM intelligence_jobs
             WHERE job_type = ?1
               AND state = 'queued'
             ORDER BY priority DESC, scheduled_at ASC, id ASC
             LIMIT 1",
            [ENRICHMENT_JOB_TYPE],
            |row| Ok(row.get::<i64>(0)?),
        )
        .optional()
        .context("loading next queued enrichment job")
}

/// Check extractor version and the existing negative-cache window at one selection instant.
/// Bad timestamps remain due. Compare instants, since the two writers use different offsets.
pub(crate) fn content_fetch_job_due(
    stored_version: Option<i64>,
    extractor_version: i64,
    refetch_after: Option<&str>,
    now: i64,
) -> bool {
    stored_version != Some(extractor_version)
        || refetch_after.is_some_and(|stamp| {
            chrono::DateTime::parse_from_rfc3339(stamp)
                .map_or(true, |t| t.timestamp_millis() <= now)
        })
}

/// Requeues a running content-fetch job for a later drain at `scheduled_at` (W-ENRICH-1).
///
/// A rate-limited egress is BACK-PRESSURE, not a failure: rather than terminally cancelling the job
/// (which the queued-only drain selector would never re-pick), we put it back to `queued` with a
/// FUTURE `scheduled_at` (= the host's token-refill ETA) so [`next_queued_content_fetch_job_in_session`] — which
/// gates on `scheduled_at <= now` — picks it up exactly when the host bucket has a token again. Clears
/// the lease/error/cancellation fields so the requeued row is a clean queued job. Scoped to `running`
/// (the claim owns it) so a concurrent transition can't be clobbered. Returns whether a row changed.
pub(crate) fn requeue_content_fetch_job_after(
    connection: &Session<'_>,
    job_id: i64,
    scheduled_at: &str,
) -> Result<bool> {
    let now = now_rfc3339();
    let updated = connection.execute(
        "UPDATE intelligence_jobs
         SET state = 'queued',
             artifact_json = '{}',
             scheduled_at = ?1,
             started_at = NULL,
             finished_at = NULL,
             heartbeat_at = NULL,
             lease_owner = NULL,
             lease_expires_at = NULL,
             updated_at = ?2,
             last_error = NULL,
             cancellation_reason = NULL,
             stop_requested = 0
         WHERE id = ?3
           AND state = 'running'",
        params![scheduled_at, now, job_id],
    )?;
    Ok(updated == 1)
}

/// Payload errors have already moved their job to failed; commit that transition.
/// Storage errors still fail the transaction and roll it back.
pub(crate) fn claim_result<T>(result: Result<T>) -> Result<Result<T>> {
    match result {
        Err(error) if error.is::<serde_json::Error>() => Ok(Err(error)),
        result => result.map(Ok),
    }
}
