//! Not responsible for: archive ingestion, provider execution or connection ownership.
//! Failure modes: duplicate claims, lost recovery progress, overwritten cancellation,
//! hidden jobs, or a read initializes storage. Tests: runtime native queue regressions.
//! Queue recovery helpers.
//!
//! ## Responsibilities
//! - Requeue or cancel stale running jobs when leases expire or the process
//!   restarts unexpectedly.
//! - Keep one-time runtime recovery scoped per archive path so foreground
//!   snapshot loads do not repeatedly mutate queue state.

use super::*;
use crate::utils::now_rfc3339;
use vault_store::{Session, params_owned as params};

/// The only page job that can need recovery is a claimed one.
pub(super) fn running_ids(s: &Session<'_>) -> vault_store::Result<Vec<i64>> {
    s.query(
        &format!(
            "SELECT id FROM {INSIGHTS_JOBS} WHERE state='running'
         UNION ALL SELECT id FROM intelligence_jobs INDEXED BY idx_intelligence_jobs_state
         WHERE job_type='content-fetch' AND state='running'"
        ),
        (),
        |r| Ok(r.get(0)?),
    )
}

pub(crate) fn recover_expired_intelligence_jobs(connection: &Session<'_>) -> Result<()> {
    let now = now_rfc3339();
    for id in running_ids(connection)? {
        connection.execute(
            "UPDATE intelligence_jobs
             SET state=CASE WHEN stop_requested=1 THEN 'cancelled' ELSE 'queued' END,
                 scheduled_at=CASE WHEN stop_requested=1 THEN scheduled_at ELSE ?1 END,
                 started_at=CASE WHEN stop_requested=1 THEN started_at ELSE NULL END,
                 finished_at=CASE WHEN stop_requested=1 THEN ?1 ELSE NULL END,
                 heartbeat_at=CASE WHEN stop_requested=1 THEN ?1 ELSE NULL END,
                 lease_owner=NULL, lease_expires_at=NULL, updated_at=?1,
                 last_error=CASE WHEN stop_requested=1 THEN NULL
                                 ELSE 'PathKeep recovered an expired intelligence lease.' END,
                 cancellation_reason=CASE WHEN stop_requested=1 THEN cancellation_reason ELSE NULL END
             WHERE id=?2 AND state='running' AND lease_expires_at<=?1",
            params![now, id],
        )?;
    }
    Ok(())
}
