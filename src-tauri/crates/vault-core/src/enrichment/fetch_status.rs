//! Read the page-summary queue and its outcomes without waking a worker.
//! The caller owns local calendar boundaries and presentation.
use super::{
    fetch_backlog::{boundary, queued},
    fetch_run::Run,
    fetch_schedule::{Schedule, pending},
};
use crate::{ContentFetchSettings, Vault};
use anyhow::Result;
use vault_store::{Db, Session, params_owned as params};

/// Settings reports all stored outcomes, including negative-cache entries.
/// An extractor can return a useful title even for an empty body.
pub fn content_fetch_settings(vault: &Vault) -> Result<ContentFetchSettings> {
    let config = &vault.config().ai;
    let mut settings = ContentFetchSettings {
        enabled: config.content_fetch_enabled,
        extractors: config.content_fetch_extractors.clone(),
        domains: config.content_fetch_domains.clone(),
        ..Default::default()
    };
    vault.read(Db::Intelligence, move |s| {
        let count = |state: &str| -> Result<usize> {
            let total = s.query_one(
                "SELECT COUNT(*) FROM intelligence_jobs
                 WHERE job_type='content-fetch' AND state=?1",
                [state],
                |r| Ok(r.get::<i64>(0)?),
            )?;
            Ok(total as usize)
        };
        let (total, summarized) = s.query_one(
            "SELECT COUNT(*), COUNT(NULLIF(TRIM(enrichment_summary),''))
             FROM page_content_enrichments
             WHERE content_source IN ('github-repo','generic-readable')",
            (),
            |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
        )?;
        settings.queued_jobs = if settings.enabled { waiting(s)? } else { 0 };
        settings.running_jobs = count("running")?;
        settings.failed_jobs = count("failed")?;
        settings.summarized_pages = summarized as usize;
        settings.unavailable_pages = (total - summarized) as usize;
        Ok(settings)
    })
}

/// A single snapshot for the task list and rail. Only finished jobs contribute
/// to today's totals. A page waiting to be retried still belongs to the batch.
pub struct PageSummaryProgress {
    pub left: i64,
    pub summarized: i64,
    pub unavailable: i64,
    pub first_created: Option<String>,
    pub last_finish: Option<String>,
    pub next_attempt_at: Option<i64>,
    pub waiting_for: Option<&'static str>,
}

/// Every page still to be fetched except the one being fetched, not only this batch.
pub(super) fn waiting(s: &Session<'_>) -> Result<usize> {
    let outside = Run::load(s)?.map_or(0, |run| run.outside);
    Ok((queued(s, boundary(s)?)?.0 + outside) as usize)
}

/// Take the earliest wake from the same eligibility check as the worker.
/// The index on (job_type,state,updated_at) bounds the completed-job read by day.
pub fn page_summary_progress(
    vault: &Vault,
    from: String,
    to: String,
) -> Result<PageSummaryProgress> {
    let enabled = vault.config().ai.content_fetch_enabled;
    let paused = vault.config().ai.job_queue_paused;
    let until = vault.fetch_silence.lock().unwrap().until;
    vault.read(Db::Intelligence, move |s| {
        let (left, first_created, next_attempt_at, waiting_for) = if enabled {
            let run = Run::load(s)?;
            let (queued, first) = queued(s, boundary(s)?)?;
            let (running, created) = s.query_one(
                "SELECT COUNT(*),MIN(created_at) FROM intelligence_jobs
                 WHERE job_type='content-fetch' AND state='running' AND stop_requested=0",
                (),
                |r| Ok((r.get::<i64>(0)?, r.get::<Option<String>>(1)?)),
            )?;
            let mut wake = None;
            let mut reason = None;
            let outside = run.as_ref().map_or(0, |r| r.outside);
            if queued + outside > 0
                && running == 0
                && !paused
                && let Schedule::Waiting(at, why) = pending(s, until)?
            {
                wake = Some(at);
                reason = Some(why);
            }

            (
                queued + running + outside,
                first.into_iter().chain(created).min().or_else(|| run.map(|r| r.started)),
                wake,
                reason,
            )
        } else {
            (0, None, None, None)
        };
        let (handled, summarized, last_finish) = s.query_one(
            "SELECT COUNT(*),COUNT(CASE WHEN has_summary THEN 1 END),MAX(finished_at)
             FROM (
                SELECT finished_at,json_extract(artifact_json,'$.hasSummary') AS has_summary
                FROM intelligence_jobs INDEXED BY idx_intelligence_jobs_state
                WHERE job_type='content-fetch' AND state='succeeded'
                  AND updated_at>=?1 AND finished_at>=?1 AND finished_at<?2
                UNION ALL
                SELECT finished_at,0 AS has_summary
                FROM intelligence_jobs INDEXED BY idx_intelligence_jobs_state
                WHERE job_type='content-fetch' AND state='failed'
                  AND updated_at>=?1 AND finished_at>=?1 AND finished_at<?2
             )",
            params![from, to],
            |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?, r.get::<Option<String>>(2)?)),
        )?;
        Ok(PageSummaryProgress {
            left,
            summarized,
            unavailable: handled - summarized,
            first_created,
            last_finish,
            next_attempt_at,
            waiting_for,
        })
    })
}
