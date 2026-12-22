//! Choose one ready request, an archive refill or the earliest retry.
//! Scheduling never claims a page, spends a token or changes the queue.
use super::{
    extractors::{Extractor, resolve_extractor},
    fetch_backlog,
    fetch_run::Run,
    rate_limit::next_token_eta_secs,
};
use crate::utils::url_domain;
use chrono::{DateTime, Utc};
use std::collections::HashSet;
use vault_store::Session;

pub(crate) enum Schedule {
    Ready(i64),
    Waiting(i64, &'static str),
    Refill,
    Empty,
}

pub(crate) fn schedule(v: &crate::Vault) -> anyhow::Result<Schedule> {
    let until = v.fetch_silence.lock().unwrap().until;
    v.read(vault_store::Db::Intelligence, move |s| pending(s, until))
}

pub(super) fn pending(s: &Session<'_>, until: i64) -> anyhow::Result<Schedule> {
    let mark = fetch_backlog::boundary(s)?;
    if fetch_backlog::oversized(s, mark)? {
        return Ok(Schedule::Empty);
    }
    let now = Utc::now().timestamp_millis();
    if until > now
        && (fetch_backlog::queued(s, mark)?.0 > 0 || Run::load(s)?.is_some_and(|r| r.outside > 0))
    {
        return Ok(Schedule::Waiting(until, "connection"));
    }
    let mut first = None::<i64>;
    let mut sites = HashSet::new();
    let mut statement = s.prepare(
        "SELECT id,canonical_url,scheduled_at,artifact_json
         FROM intelligence_jobs INDEXED BY idx_intelligence_jobs_awaiting
         WHERE job_type='content-fetch' AND state='queued' AND id>?1
         ORDER BY (artifact_json='{\"waitingFor\":\"connection\"}') DESC,priority,scheduled_at,id",
    )?;
    let rows = statement.query_map([mark], |r| {
        Ok((
            r.get::<i64>(0)?,
            r.get::<Option<String>>(1)?,
            r.get::<String>(2)?,
            r.get::<String>(3)?,
        ))
    })?;
    for row in rows {
        let (id, url, scheduled, artifact) = row?;
        let scheduled =
            DateTime::parse_from_rfc3339(&scheduled).map_or(now, |d| d.timestamp_millis());
        let metadata = (artifact != "{}")
            .then(|| serde_json::from_str::<serde_json::Value>(&artifact).ok())
            .flatten();
        if scheduled > now && metadata.as_ref().is_some_and(|a| a["waitingFor"] == "connection") {
            return Ok(Schedule::Waiting(scheduled, "connection"));
        }
        let site = if metadata.as_ref().is_some_and(|a| a["contentStored"] == true) {
            String::new()
        } else {
            let url = url.as_deref().unwrap_or_default();
            request_site(url, resolve_extractor(url).as_deref())
        };
        let at = scheduled.max(now + next_token_eta_secs(&site) as i64 * 1000);
        if at <= now {
            return Ok(Schedule::Ready(id));
        }
        sites.insert(site);
        first = Some(first.map_or(at, |old| old.min(at)));
    }
    if let Some(run) = Run::load(s)?
        && run.outside > 0
    {
        let Some(at) = first else { return Ok(Schedule::Refill) };
        if sites.len() < run.sites {
            let next = run.counted_at + 15 * 60 * 1000;
            if now >= next {
                return Ok(Schedule::Refill);
            }
            first = Some(at.min(next));
        }
    }
    Ok(first.map_or(Schedule::Empty, |at| Schedule::Waiting(at, "site")))
}

/// The GitHub repository extractor spends API tokens rather than page-host tokens.
pub(super) fn request_site(url: &str, extractor: Option<&dyn Extractor>) -> String {
    if !url.starts_with("https://") {
        return String::new();
    }
    let api = extractor.and_then(|e| e.api_request(url));
    url_domain(api.as_ref().map_or(url, |r| r.url.as_str())).to_ascii_lowercase()
}
