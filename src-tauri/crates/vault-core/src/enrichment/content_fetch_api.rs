//! Resolve page provenance and drain individual summary jobs outside the writer.
//! Batch ranking and scheduling live in fetch_queue and fetch_schedule.

use super::content_fetch::{content_fetch_allowed, execute_content_fetch_job_by_id};
use super::fetch_queue::trim;
use crate::Vault;
use crate::intelligence_runtime::{
    EnrichmentJobPayload, enqueue_content_fetch_job, next_content_fetch_schedule_eta_secs,
    next_queued_content_fetch_job,
};
use crate::models::{ContentFetchNowRequest, ContentFetchNowResult, VisitEnrichmentRecord};
use anyhow::Result;
use vault_store::{Db, OptionalRow, Priority, Session, params_owned as params};

/// Runs one due fetch outside the database writer.
pub fn drain_one_content_fetch_job(vault: &Vault) -> Result<bool> {
    drain_step(vault, false)
}

/// Let the worker recheck lock, pause and consent after a potentially long selection.
pub fn advance_content_fetch(vault: &Vault) -> Result<bool> {
    drain_step(vault, true)
}

fn drain_step(vault: &Vault, yield_after_selection: bool) -> Result<bool> {
    if !vault.config().ai.content_fetch_enabled {
        return Ok(false);
    }
    use super::fetch_schedule::{Schedule, schedule};
    let id = match schedule(vault)? {
        Schedule::Ready(id) => id,
        Schedule::Refill => {
            super::fetch_queue::refill(vault)?;
            if yield_after_selection {
                return Ok(true);
            }
            let Some(id) = next_queued_content_fetch_job(vault)? else { return Ok(false) };
            id
        }
        _ => return Ok(false),
    };
    match execute_content_fetch_job_by_id(vault, id) {
        Ok(ran) => Ok(ran),
        Err(error) => {
            // A malformed payload or an execution error can already be terminal.
            // Only continue if the failed page really left the queue.
            let failed = vault.read(Db::Intelligence, move |s| {
                let sql = "SELECT EXISTS(SELECT 1 FROM intelligence_jobs
                           WHERE id=?1 AND state='failed')";
                Ok(s.query_one(sql, [id], |r| Ok(r.get::<i64>(0)? != 0))?)
            })?;
            if failed { Ok(true) } else { Err(error) }
        }
    }
}

/// Provides the worker's next wake-up without claiming or changing a job.
pub fn content_fetch_schedule_eta_secs(vault: &Vault) -> Result<Option<u64>> {
    if !vault.config().ai.content_fetch_enabled {
        return Ok(None);
    }
    next_content_fetch_schedule_eta_secs(vault)
}

/// Manual fetch keeps its consent result explicit and its durable claim native.
pub fn enqueue_content_fetch_now(
    vault: &Vault,
    request: &ContentFetchNowRequest,
) -> Result<ContentFetchNowResult> {
    if !content_fetch_allowed(vault.config(), &request.url) {
        return Ok(ContentFetchNowResult {
            job_id: 0,
            state: "disabled".into(),
            note: "content_fetch.disabled_for_url".into(),
        });
    }
    let key = crate::pages::canonical_key(&request.url);
    let page = vault.read(Db::Archive, move |s| resolve_page(s, &key))?;
    let payload = EnrichmentJobPayload {
        history_id: page.as_ref().and_then(|p| p.history_id),
        profile_id: page.and_then(|p| p.profile_id),
        url: request.url.clone(),
        title: request.title.clone(),
    };
    vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        let job_id = enqueue_content_fetch_job(s, &payload)?;
        trim(s, Some(job_id))?;
        let state =
            s.query_one("SELECT state FROM intelligence_jobs WHERE id=?1", [job_id], |r| {
                Ok(r.get::<String>(0)?)
            })?;
        Ok(ContentFetchNowResult { job_id, state, note: "content_fetch.queued".into() })
    })
}

/// Each source contributes at most one row per visit; all sources are returned.
pub fn list_visit_enrichment(vault: &Vault, history_id: i64) -> Result<Vec<VisitEnrichmentRecord>> {
    let key=vault.read(Db::Archive,move |s|Ok(s.query_one("SELECT p.canonical_url FROM visits v JOIN urls u ON u.id=v.url_id JOIN pages p ON p.id=u.page_id WHERE v.id=?1",[history_id],|r|Ok(r.get::<String>(0)?)).optional()?))?;
    let Some(key) = key else {
        return Ok(Vec::new());
    };
    vault.read(Db::Intelligence, move |connection| {
        let mut statement = connection.prepare(
            "SELECT content_source, fetch_status, fetched_at, readable_title, enrichment_summary,
                extractor_version, extraction_json, final_url, http_status, refetch_after
         FROM page_content_enrichments
         WHERE canonical_url = ?1
         ORDER BY fetched_at DESC",
        )?;
        let rows = statement.query_map(params![key], |row| {
            Ok(VisitEnrichmentRecord {
                content_source: row.get(0)?,
                fetch_status: row.get(1)?,
                fetched_at: row.get(2)?,
                readable_title: row.get(3)?,
                summary: row.get(4)?,
                extractor_version: row.get(5)?,
                metadata_json: row.get::<Option<String>>(6)?,
                final_url: row.get(7)?,
                http_status: row.get(8)?,
                refetch_after: row.get(9)?,
            })
        })?;
        rows.collect::<vault_store::Result<Vec<_>>>().map_err(Into::into)
    })
}

pub(super) struct PageProvenance {
    pub(super) history_id: Option<i64>,
    pub(super) profile_id: Option<String>,
}
pub(super) fn resolve_page(s: &Session<'_>, key: &str) -> Result<Option<PageProvenance>> {
    let mut pages=s.prepare("SELECT u.id,sp.profile_key,u.last_visit_ms FROM pages p LEFT JOIN urls u ON u.page_id=p.id LEFT JOIN source_profiles sp ON sp.id=u.source_profile_id WHERE p.canonical_url=?1")?;
    let mut visits=s.prepare("SELECT id,visit_time_ms FROM visits INDEXED BY idx_visits_visible_url_time WHERE url_id=?1 AND reverted_at IS NULL ORDER BY visit_time_ms DESC,id DESC LIMIT 1")?;
    let mut found = false;
    let mut newest = None::<(i64, i64, Option<String>)>;
    let mut fallback = None::<(i64, i64, Option<String>)>;
    for row in pages.query_map([key], |r| {
        Ok((r.get::<Option<i64>>(0)?, r.get::<Option<String>>(1)?, r.get::<Option<i64>>(2)?))
    })? {
        found = true;
        let (Some(url), profile, time) = row? else {
            continue;
        };
        let rank = (time.unwrap_or(0), url);
        if fallback.as_ref().is_none_or(|old| rank > (old.0, old.1)) {
            fallback = Some((rank.0, rank.1, profile.clone()));
        }
        if let Some((id, time)) =
            visits.query_one([url], |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?))).optional()?
            && newest.as_ref().is_none_or(|old| (time, id) > (old.0, old.1))
        {
            newest = Some((time, id, profile));
        }
    }
    Ok(found.then(|| PageProvenance {
        history_id: newest.as_ref().map(|row| row.1),
        profile_id: newest.and_then(|row| row.2).or_else(|| fallback.and_then(|row| row.2)),
    }))
}

/// Offer visits since the last backup or import. Explicit pre-archive jobs
/// also become runnable when the page arrives without a visit.
pub fn reoffer_archived_candidates(vault: &Vault) -> Result<usize> {
    let mut after = vault.read(Db::Intelligence, super::fetch_backlog::boundary)?;
    let mut count = super::fetch_queue::arrivals(vault)?;
    loop {
        let rows = vault.read(Db::Intelligence, move |s| {
            Ok(s.query(
                "SELECT id,canonical_url FROM intelligence_jobs
                 WHERE job_type='content-fetch' AND state='awaiting_archive' AND id>?1
                 ORDER BY id LIMIT 256",
                [after],
                |r| Ok((r.get::<i64>(0)?, r.get::<String>(1)?)),
            )?)
        })?;
        if rows.is_empty() {
            break;
        }
        after = rows.last().unwrap().0;
        let ready = vault.read(Db::Archive, move |s| {
            let mut ready = Vec::new();
            for (id, key) in rows {
                if let Some(page) = resolve_page(s, &key)? {
                    ready.push((id, page));
                }
            }
            Ok(ready)
        })?;
        if ready.is_empty() {
            continue;
        }
        count += vault.write(Db::Intelligence, Priority::Batch, move |s| {
            let mut offered = Vec::new();
            let cancelled = super::fetch_backlog::boundary(s)?;
            for (id, page) in ready {
                if id <= cancelled {
                    continue;
                }
                // Cancellation may have removed the job during the archive read.
                let json = s
                    .query_one(
                        "SELECT payload_json FROM intelligence_jobs
                     WHERE id=?1 AND state='awaiting_archive'",
                        [id],
                        |r| Ok(r.get::<String>(0)?),
                    )
                    .optional()?;
                let Some(json) = json else {
                    continue;
                };
                let mut payload: EnrichmentJobPayload = serde_json::from_str(&json)?;
                payload.history_id = page.history_id;
                payload.profile_id = page.profile_id;
                let changed = s.execute(
                    "UPDATE intelligence_jobs SET state='queued',payload_json=?2,
                        scheduled_at=?3,updated_at=?3,finished_at=NULL
                     WHERE id=?1 AND state='awaiting_archive'",
                    params![id, serde_json::to_string(&payload)?, crate::utils::now_rfc3339()],
                )?;
                if changed > 0 {
                    offered.push(id);
                }
            }
            trim(s, None)?;
            Ok(offered.len())
        })?;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drain_one_content_fetch_job_is_noop_without_consent() {
        assert!(!drain_one_content_fetch_job(&Vault::open_temp().unwrap()).unwrap());
    }
}
