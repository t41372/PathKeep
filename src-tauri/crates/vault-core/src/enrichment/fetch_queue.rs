//! Publish one batch at a time. Queue rows represent the next requests, while
//! the archive and a small continuation describe all later work.
use super::{
    content_fetch_api::{PageProvenance, resolve_page},
    fetch_backlog::{self, boundary, delete_ids},
    fetch_run::{Pass, Run, latest_visit},
    fetch_selection::{self, Candidate},
};
use crate::{
    Vault,
    intelligence_runtime::{EnrichmentJobPayload, enqueue_content_fetch_job},
};
use anyhow::Result;
use std::{collections::HashSet, sync::atomic::Ordering};
use vault_store::{Db, OptionalRow, Priority, Session, params_owned as params};

/// Bounds live page requests, never the number of searchable pages.
pub const PAGE_SUMMARY_LIMIT: usize = 2_000;
pub(super) use PAGE_SUMMARY_LIMIT as LIMIT;

/// First open of an earlier version starts a normal selection. Subsequent
/// opens seek only visits committed since the last selection.
pub fn prepare_page_summary_backlog(v: &Vault) -> Result<()> {
    let enabled = v.config().ai.content_fetch_enabled;
    let _lock = v.fetch_selection.lock().unwrap();
    let generation = v.fetch_generation.load(Ordering::Acquire);
    let (old, oversized, pending) = v.read(Db::Intelligence, |s| {
        let mark = boundary(s)?;
        let pending = s.query_one(
            "SELECT EXISTS(SELECT 1 FROM intelligence_jobs
            WHERE job_type='content-fetch' AND state IN ('queued','awaiting_archive') AND id>?1)",
            [mark],
            |r| Ok(r.get::<i64>(0)? != 0),
        )?;
        Ok((Run::load(s)?, fetch_backlog::oversized(s, mark)?, pending))
    })?;
    if oversized || (!enabled && pending) {
        let epoch = v.fetch_generation.clone();
        v.write(Db::Intelligence, Priority::Batch, move |s| {
            if epoch.load(Ordering::Acquire) == generation {
                fetch_backlog::clear(s)?;
            }
            Ok(())
        })?;
    }
    if !enabled {
        return Ok(());
    }
    match old {
        Some(run) if !oversized => {
            pick(v, run, true, 512, generation)?;
        }
        old => {
            let mut run = Run::new(old.and_then(|r| r.after));
            run.pass = Pass::Untried;
            pick(v, run, false, 512, generation)?;
        }
    }
    Ok(())
}

/// Fetch now and enable deliberately lift any previous cancellation cutoff.
/// Returns how many pages are left to fetch, in this batch and after it.
pub fn enqueue_content_fetch_working_set(v: &Vault, page_size: usize) -> Result<usize> {
    if !v.config().ai.content_fetch_enabled {
        return Ok(0);
    }
    let generation = v.fetch_generation.load(Ordering::Acquire);
    let _lock = v.fetch_selection.lock().unwrap();
    pick(v, Run::new(None), false, page_size, generation)?;
    v.read(Db::Intelligence, super::fetch_status::waiting)
}

/// Called for committed visits, including revisits after Cancel all.
pub(super) fn arrivals(v: &Vault) -> Result<usize> {
    if !v.config().ai.content_fetch_enabled {
        return Ok(0);
    }
    let _lock = v.fetch_selection.lock().unwrap();
    let generation = v.fetch_generation.load(Ordering::Acquire);
    let Some(run) = v.read(Db::Intelligence, Run::load)? else { return Ok(0) };
    pick(v, run, true, 512, generation)
}

pub(super) fn refill(v: &Vault) -> Result<()> {
    let _lock = v.fetch_selection.lock().unwrap();
    let generation = v.fetch_generation.load(Ordering::Acquire);
    if let Some(run) = v.read(Db::Intelligence, Run::load)?
        && run.outside > 0
    {
        pick(v, run, false, 512, generation)?;
    }
    Ok(())
}

/// Reconcile the bounded old batch once. Repeated selections keep existing
/// claims and deadlines, including a connection wait on a previously tried job.
fn begin_batch(
    s: &Session<'_>,
    run: &mut Run,
    keep: Option<HashSet<String>>,
    total: i64,
) -> Result<()> {
    let mut mark = boundary(s)?;
    if fetch_backlog::oversized(s, mark)? {
        fetch_backlog::clear(s)?;
        mark = boundary(s)?;
    }
    let Some(keep) = keep else {
        // On a delta, total counts only first visits within the current scope.
        // Promotion of an older candidate uses a slot already in outside.
        run.outside += total;
        return Ok(());
    };
    let live = s.query(
        "SELECT id,canonical_url FROM intelligence_jobs INDEXED BY idx_intelligence_jobs_awaiting
         WHERE job_type='content-fetch' AND state='queued' AND id>?1",
        [mark],
        |r| Ok((r.get::<i64>(0)?, r.get::<String>(1)?)),
    )?;
    let mut retired = Vec::new();
    run.outside = total;
    for (id, url) in live {
        if keep.contains(&url) {
            run.outside -= 1;
        } else {
            retired.push(id);
        }
    }
    delete_ids(s, &retired)
}

impl Candidate {
    fn publish(self, s: &Session<'_>, page: PageProvenance, mark: i64) -> Result<bool> {
        let key = format!("content-fetch:{}", self.url);
        let live = s
            .query_one(
                "SELECT id,priority FROM intelligence_jobs WHERE dedupe_key=?1 AND state='queued'",
                [key],
                |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
            )
            .optional()?;
        if let Some((id, priority)) = live
            && id > mark
        {
            if priority != self.priority {
                s.execute(
                    "UPDATE intelligence_jobs SET priority=?1 WHERE id=?2",
                    params![self.priority, id],
                )?;
            }
            return Ok(false);
        }
        let payload = EnrichmentJobPayload {
            url: self.url,
            title: self.title,
            history_id: page.history_id,
            profile_id: page.profile_id,
        };
        let id = enqueue_content_fetch_job(s, &payload)?;
        let artifact = self.artifact.unwrap_or_else(|| "{}".into());
        s.execute(
            "UPDATE intelligence_jobs SET priority=?2,artifact_json=?3
            WHERE id=?1 AND state='queued'",
            params![id, self.priority, artifact],
        )?;
        Ok(true)
    }
}

fn pick(v: &Vault, mut run: Run, delta: bool, size: usize, generation: u64) -> Result<usize> {
    let Some(pick) = fetch_selection::select(v, &mut run, delta, size, generation)? else {
        return Ok(0);
    };
    let keep = (!delta).then(|| pick.best.iter().map(|c| c.url.clone()).collect());
    let mut start = Some((keep, if delta { pick.additions } else { pick.due }));
    let count = pick.best.len();
    let mut candidates = pick.best.into_iter();
    loop {
        let batch = candidates.by_ref().take(256).collect::<Vec<_>>();
        let offers = v.read(Db::Archive, move |s| {
            let mut offers = Vec::new();
            for item in batch {
                if let Some(page) = resolve_page(s, &item.url)? {
                    offers.push((item, page));
                }
            }
            Ok(offers)
        })?;
        let epoch = v.fetch_generation.clone();
        let initial = start.take();
        let last = candidates.len() == 0;
        let next = v.write(Db::Intelligence, Priority::Batch, move |s| {
            if epoch.load(Ordering::Acquire) != generation {
                return Ok(None);
            }
            if let Some((keep, total)) = initial {
                begin_batch(s, &mut run, keep, total)?;
            }
            let mark = boundary(s)?;
            for (offer, page) in offers {
                if offer.publish(s, page, mark)? {
                    run.outside -= 1;
                }
            }
            if delta {
                run.outside += trim_excess(s, None)? as i64;
            } else if last && run.outside > 0 && fetch_backlog::queued(s, mark)?.0 == 0 {
                // All selected pages disappeared before publication. End
                // this pass instead of immediately repeating the same scan.
                run.outside = 0;
            }
            run.save(s)?;
            Ok(Some(run))
        })?;
        let Some(next) = next else { return Ok(0) };
        run = next;
        if last {
            return Ok(count);
        }
    }
}

/// A direct request gets a slot. An evicted candidate remains due in the archive.
pub(super) fn trim(s: &Session<'_>, explicit: Option<i64>) -> Result<()> {
    let excess = trim_excess(s, explicit)?;
    if excess > 0
        && let Some(mut run) = Run::load(s)?
    {
        run.outside += excess as i64;
        run.sites = LIMIT + 1;
        run.save(s)?;
    }
    Ok(())
}

fn trim_excess(s: &Session<'_>, explicit: Option<i64>) -> Result<usize> {
    let mark = boundary(s)?;
    let mut ranked = s.prepare(
        "SELECT id,canonical_url,json_extract(artifact_json,'$.contentStored')
         FROM intelligence_jobs INDEXED BY idx_intelligence_jobs_awaiting
         WHERE job_type='content-fetch' AND state='queued' AND id>?1
         ORDER BY (id IS ?2) DESC,priority,canonical_url",
    )?;
    let mut quota = fetch_selection::Quota::default();
    let mut ids = Vec::new();
    for row in ranked.query_map(params![mark, explicit], |r| {
        Ok((r.get::<i64>(0)?, r.get::<String>(1)?, r.get::<Option<i64>>(2)?))
    })? {
        let (id, url, stored) = row?;
        let site = if stored == Some(1) {
            String::new()
        } else {
            super::fetch_schedule::request_site(
                &url,
                super::extractors::resolve_extractor(&url).as_deref(),
            )
        };
        if !quota.admit(&site) {
            ids.push(id);
        }
    }
    delete_ids(s, &ids)?;
    Ok(ids.len())
}

/// Commit the visit cutoff and the queue boundary together. New visits may
/// include an older URL, even one whose cancelled job still awaits deletion.
pub fn cancel_page_summaries(v: &Vault) -> Result<()> {
    let generation = v.fetch_generation.clone();
    v.write(Db::Intelligence, Priority::Interactive, move |s| {
        generation.fetch_add(1, Ordering::AcqRel);
        fetch_backlog::clear(s)?;
        Run::new(Some(latest_visit(s)?)).save(s)?;
        s.execute(
            "UPDATE intelligence_jobs SET state='cancelled',stop_requested=1,
            finished_at=?1,updated_at=?1,lease_owner=NULL,lease_expires_at=NULL
            WHERE job_type='content-fetch' AND state='running'",
            [crate::utils::now_rfc3339()],
        )?;
        Ok(())
    })
}
