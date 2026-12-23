//! Select due canonical pages for a run or merge the visits since its last backup.
//! Only the bounded selection and a single read page live in memory. No queue writes here.
use super::{
    content_fetch::allowed_extractor,
    fetch_queue::LIMIT,
    fetch_run::{Pass, Run},
    fetch_schedule::request_site,
    rate_limit::next_token_eta_secs,
};
use crate::{
    Vault,
    ai::{WorkingSetCandidate, changed_candidate, select_working_set},
    intelligence_runtime::content_fetch_job_due,
};
use anyhow::Result;
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::Ordering,
};
use vault_store::{Db, OptionalRow, Session, params_owned as params};

/// Sites able to accept a request come first. Scores order pages within that group.
#[derive(Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Candidate {
    pub delay: u64,
    pub priority: i64,
    pub url: String,
    pub title: Option<String>,
    pub artifact: Option<String>,
    pub site: String,
}

/// Apply the same limits to a sorted pass and to a merge with an existing queue.
/// Publishing a result already in storage needs no request.
#[derive(Default)]
pub(super) struct Quota {
    taken: usize,
    per_site: HashMap<String, usize>,
}

impl Quota {
    pub fn admit(&mut self, site: &str) -> bool {
        if self.taken == LIMIT {
            return false;
        }
        if !site.is_empty() {
            let n = self.per_site.entry(site.to_owned()).or_default();
            if *n == 120 {
                return false;
            }
            *n += 1;
        }
        self.taken += 1;
        true
    }
}

#[derive(Default)]
pub(super) struct Pick {
    pub best: Vec<Candidate>,
    pub due: i64,
    pub additions: i64,
    sites: HashSet<String>,
}

impl Pick {
    // A page already outranked by a full batch or 120 from its own site
    // cannot qualify later. Keep no more than two batches during the scan.
    fn compact(&mut self) {
        self.best.sort_unstable();
        let mut quota = Quota::default();
        self.best.retain(|c| quota.admit(&c.site));
    }
    fn push(&mut self, candidate: Candidate) {
        self.due += 1;
        if self.sites.len() <= LIMIT {
            self.sites.insert(candidate.site.clone());
        }
        self.best.push(candidate);
        if self.best.len() == 2 * LIMIT {
            self.compact();
        }
    }
}

/// A revisit counts once, even across read chunks. The earlier visit test is
/// restricted to this canonical URL and the interval that is still in scope.
fn visits(
    v: &Vault,
    from: i64,
    after: i64,
    through: i64,
    floor: i64,
    now: i64,
) -> Result<(Vec<(WorkingSetCandidate, bool)>, Option<i64>)> {
    v.read(Db::Archive, move |s| {
        let visits = s.query(
            "SELECT v.id,p.canonical_url FROM visits v
            CROSS JOIN urls u ON u.id=v.url_id CROSS JOIN pages p ON p.id=u.page_id
            WHERE v.id>?1 AND v.id<=?2 AND v.reverted_at IS NULL ORDER BY v.id LIMIT 512",
            params![after, through],
            |r| Ok((r.get::<i64>(0)?, r.get::<String>(1)?)),
        )?;
        let next = visits.last().map(|r| r.0);
        let mut prior = s.prepare(
            "SELECT EXISTS(SELECT 1 FROM pages p
            CROSS JOIN urls u ON u.page_id=p.id
            CROSS JOIN visits v INDEXED BY idx_visits_visible_url_time ON v.url_id=u.id
            WHERE p.canonical_url=?1 AND v.reverted_at IS NULL AND v.id>?2 AND v.id<=?3)",
        )?;
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        for (_, key) in visits {
            if !seen.insert(key.clone()) {
                continue;
            }
            let mut visited = |lo: i64, hi: i64| {
                prior.query_one(params![key.clone(), lo, hi], |r| Ok(r.get::<i64>(0)? != 0))
            };
            if after > from && visited(from, after)? {
                continue;
            }
            let old = from > floor && visited(floor, from)?;
            let item = changed_candidate(s, &key, now)?;
            if item.score > 0. {
                items.push((item, old));
            }
        }
        Ok((items, next))
    })
}

/// A stored result can still need publication when the process stopped between databases.
fn publication(s: &Session<'_>, key: &str, source: &str) -> Result<Option<String>> {
    let (summary, metadata) = s.query_one(
        "SELECT enrichment_summary,extraction_json FROM page_content_enrichments
         WHERE canonical_url=?1 AND content_source=?2",
        params![key, source],
        |r| Ok((r.get::<Option<String>>(0)?, r.get::<String>(1)?)),
    )?;
    let text = crate::archive::enrichment_text_for_index(summary.as_deref(), Some(&metadata));
    let missing = s.query_one(
        "SELECT EXISTS(SELECT 1 FROM archive.pages p CROSS JOIN archive.search_documents d
         ON d.page_id=p.id WHERE p.canonical_url=?1 AND d.enrichment_text<>?2 LIMIT 1 OFFSET 0)",
        params![key, text],
        |r| Ok(r.get::<i64>(0)? != 0),
    )?;
    Ok(missing.then(|| {
        serde_json::json!({
            "contentStored":true,"contentSource":source,"hasSummary":summary.is_some()
        })
        .to_string()
    }))
}

pub(super) fn select(
    v: &Vault,
    run: &mut Run,
    delta: bool,
    limit: usize,
    generation: u64,
) -> Result<Option<Pick>> {
    let now = chrono::Utc::now().timestamp_millis();
    let through = v.read(Db::Intelligence, super::fetch_run::latest_visit)?;
    if delta {
        if through <= run.through {
            return Ok(None);
        }
        // After completion, even later batches of a large import must only
        // revisit pages brought in since this cursor.
        if run.outside == 0
            && v.read(Db::Intelligence, |s| {
                Ok(s.query_one(
                    "SELECT NOT EXISTS(SELECT 1 FROM intelligence_jobs
                WHERE job_type='content-fetch' AND state IN ('queued','running') AND id>?1)",
                    [super::fetch_backlog::boundary(s)?],
                    |r| Ok(r.get::<i64>(0)? != 0),
                )?)
            })?
        {
            *run = Run::new(Some(run.through));
        }
    }
    let from = if delta { Some(run.through) } else { run.after };

    let delays = (!delta).then(|| std::sync::Arc::new(super::rate_limit::site_delays()));
    let floor = run.after.unwrap_or_default();
    let mut cursor = None;
    let mut pick = Pick::default();
    let start = chrono::DateTime::parse_from_rfc3339(&run.started)?;
    let untried = run.pass == Pass::Untried;
    loop {
        if v.is_closing() || v.fetch_generation.load(Ordering::Acquire) != generation {
            return Ok(None);
        }
        let (items, next) = if let Some(start) = from {
            visits(v, start, cursor.unwrap_or(start), through, floor, now)?
        } else {
            let page =
                select_working_set(v, &Default::default(), now, limit.clamp(1, 512), cursor)?;
            (page.items.into_iter().map(|item| (item, false)).collect(), page.next_cursor)
        };
        let config = v.config().clone();
        let started = run.started.clone();
        let delays = delays.clone();
        let counted_at = run.counted_at;
        let outside = run.outside;
        pick = v.read(Db::Intelligence, move |s| {
            let mut cache = s.prepare(
                "SELECT extractor_version,refetch_after,fetched_at
                FROM page_content_enrichments WHERE canonical_url=?1 AND content_source=?2",
            )?;
            let mark = super::fetch_backlog::boundary(s)?;
            let mut jobs = s.prepare(
                "SELECT id,state,finished_at FROM intelligence_jobs WHERE dedupe_key=?1",
            )?;
            for (item, old) in items {
                let url = item.canonical_url;
                if !url.starts_with("https://") {
                    continue;
                }
                let Some(extractor) = allowed_extractor(&config, &url) else { continue };
                let source = extractor.id();
                let stored = cache
                    .query_one(params![url.clone(), source], |r| {
                        Ok((
                            r.get::<Option<i64>>(0)?,
                            r.get::<Option<String>>(1)?,
                            r.get::<String>(2)?,
                        ))
                    })
                    .optional()?;
                let mut artifact = None;
                let mut cooled = false;
                if let Some((version, refetch, at)) = stored {
                    let tried = chrono::DateTime::parse_from_rfc3339(&at).is_ok_and(|t| t >= start);
                    if untried
                        || tried
                        || !content_fetch_job_due(
                            version,
                            extractor.version() as i64,
                            refetch.as_deref(),
                            now,
                        )
                    {
                        artifact = publication(s, &url, source)?;
                        if artifact.is_none() {
                            continue;
                        }
                    }
                    cooled = refetch
                        .and_then(|t| chrono::DateTime::parse_from_rfc3339(&t).ok())
                        .is_some_and(|t| t.timestamp_millis() > counted_at);
                }
                // A failed internal job has no cache entry. Do not loop on it this run.
                let mut live = false;
                if let Some((id, state, finished)) = jobs
                    .query_one([format!("content-fetch:{url}")], |r| {
                        Ok((r.get::<i64>(0)?, r.get::<String>(1)?, r.get::<Option<String>>(2)?))
                    })
                    .optional()?
                {
                    if state == "running"
                        || (state == "failed" && finished.is_some_and(|t| t >= started))
                    {
                        continue;
                    }
                    live = id > mark && state == "queued";
                }
                let site = if artifact.is_some() {
                    String::new()
                } else {
                    request_site(&url, Some(extractor.as_ref()))
                };
                let delay = delays.as_ref().map_or_else(
                    || next_token_eta_secs(&site),
                    |d| d.get(&site).copied().unwrap_or_default(),
                );
                if delta && !live && (!old || outside == 0 || cooled) {
                    pick.additions += 1;
                }
                pick.push(Candidate {
                    delay,
                    priority: -(item.score * 1000.) as i64,
                    url,
                    title: item.title,
                    artifact,
                    site,
                });
            }
            Ok(pick)
        })?;
        cursor = next;
        if cursor.is_none() {
            break;
        }
    }
    pick.compact();
    if !delta || from == run.after {
        run.sites = pick.sites.len();
        run.counted_at = chrono::Utc::now().timestamp_millis();
    } else if pick.due > 0 {
        // A delta cannot certify that every site is still represented.
        run.sites = LIMIT + 1;
    }
    run.through = through;
    Ok(Some(pick))
}
