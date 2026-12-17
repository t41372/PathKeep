//! Responsibilities: find related pages from the serving index's vectors without model calls.
//! Not responsible for: building indexes, changing history filters, or naming subjects.
//! Failure modes: the source or a duplicate returns; hidden/deleted visits leak; an index read
//! from another archive names other pages; folding leaves fewer than six; single/identical/zero
//! vectors fail; an unindexed URL borrows another vector; `_` shortens `download_manga.py` to
//! `download`.
//! Tests: numeric/folding edges below, the cut-off's in `page_vectors::score`;
//! semantic-index.spec.ts covers the real panel, visibility, site balance, selection and optional
//! availability.

use super::AiProviderRuntime;
use super::page_vectors::{Opened, Serving};
use crate::{HistoryEntry, Vault};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};
use vault_store::{CancelToken, Db, params_owned as params};

const LIMIT: usize = 6;
/// Positions read before settling for what was found: three batches, 256, 512 and 1,024.
const MAX_CANDIDATES: usize = 1_792;
const SCORE_EPSILON: f32 = 8. * f32::EPSILON;

/// Preserves the archived identity so a related row can become History's selection.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelatedPage {
    pub history_id: i64,
    pub url: String,
    pub title: Option<String>,
    pub domain: String,
    pub profile_id: String,
    pub last_visit_time: i64,
    pub score: f32,
}

/// Keeps absence, an index publication and a genuinely empty result distinct in the panel.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum RelatedPages {
    Unavailable {
        reason: String,
    },
    #[serde(rename_all = "camelCase")]
    NotIndexed {
        static_model: bool,
    },
    #[serde(rename_all = "camelCase")]
    Updating {
        static_model: bool,
    },
    #[serde(rename_all = "camelCase")]
    Ready {
        static_model: bool,
        items: Vec<RelatedPage>,
    },
}

impl RelatedPages {
    /// Provider resolution failures hide the optional section without failing URL details.
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self::Unavailable { reason: reason.into() }
    }
}

#[derive(Default, Serialize)]
pub(super) struct Timings {
    point_lookup_ms: f64,
    cutoff_ms: f64,
    scan_ms: f64,
    top_k_ms: f64,
    reverse_lookups_ms: f64,
    hydrate_ms: f64,
    total_ms: f64,
}

fn elapsed(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}

/// Reuses the serving model's vectors; this read never embeds text or starts a search session.
pub fn related_pages(
    vault: &Vault,
    provider: Option<&AiProviderRuntime>,
    url: &str,
    visit: Option<i64>,
) -> Result<RelatedPages> {
    measured(vault, provider, url, visit, &mut Timings::default())
}

pub(super) fn measured(
    vault: &Vault,
    provider: Option<&AiProviderRuntime>,
    url: &str,
    visit: Option<i64>,
    timings: &mut Timings,
) -> Result<RelatedPages> {
    let total = Instant::now();
    let config = vault.config();
    if !config.ai.enabled || !config.ai.semantic_index_enabled {
        return Ok(RelatedPages::unavailable("semantic search is off"));
    }
    let Some(provider) = provider else {
        return Ok(RelatedPages::unavailable("no embedding provider is configured"));
    };
    if let Err(error) = super::validate_provider(provider, crate::AiProviderPurpose::Embedding) {
        return Ok(RelatedPages::unavailable(error.to_string()));
    }
    let static_model = super::runtime_uses_static(provider);
    let cancel = CancelToken::new();
    let serving =
        match Serving::open(vault, &provider.config.id, &provider.config.default_model, &cancel)? {
            Opened::Serving(serving) => *serving,
            Opened::Empty => return Ok(RelatedPages::unavailable("the semantic index is empty")),
            // Its url rows name other pages until the check of every page replaces it.
            Opened::OtherArchive => return Ok(RelatedPages::Updating { static_model }),
        };
    // Match topics' availability checks, without inference.
    if !serving.generation.matches(&provider.config) {
        return Ok(RelatedPages::unavailable("the semantic index has drifted from this model"));
    }
    let start = Instant::now();
    let source = source(vault, url, visit, &serving)?;
    timings.point_lookup_ms = elapsed(start);
    let Some((source, vector)) = source else {
        return Ok(RelatedPages::NotIndexed { static_model });
    };
    let values = serving.vectors(&[vector])?.remove(0);
    if !values.iter().any(|v| *v != 0.) {
        return Ok(RelatedPages::NotIndexed { static_model });
    }
    let source_key = fold_key(&source);
    let start = Instant::now();
    let threshold = serving.related_cutoff()?;
    timings.cutoff_ms = elapsed(start);
    let start = Instant::now();
    let scores = serving.scores(&values, &cancel)?;
    timings.scan_ms = elapsed(start);
    let start = Instant::now();
    let mut candidates = scores
        .into_iter()
        .enumerate()
        .filter(|(n, score)| {
            *n as u32 != vector && score.is_finite() && *score + SCORE_EPSILON >= threshold
        })
        .map(|(n, score)| (n as u32, score))
        .collect::<Vec<_>>();
    timings.top_k_ms += elapsed(start);
    let mut rows = Vec::new();
    let mut batch = 256;
    let mut read = 0;
    let items = loop {
        let start = Instant::now();
        let count = batch.min(candidates.len());
        let compare = |a: &(u32, f32), b: &(u32, f32)| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0));
        if count < candidates.len() {
            candidates.select_nth_unstable_by(count, compare);
        }
        let mut top = candidates.drain(..count).collect::<Vec<_>>();
        top.sort_unstable_by(compare);
        // Read the entire boundary tie so recency, not vector order, decides the last row.
        if let Some((_, boundary)) = top.last().copied() {
            candidates.retain(|candidate| {
                if candidate.1 == boundary {
                    top.push(*candidate);
                    false
                } else {
                    true
                }
            });
        }
        read += top.len();
        let scores = top.into_iter().collect::<HashMap<_, _>>();
        timings.top_k_ms += elapsed(start);
        let start = Instant::now();
        let mut by_url = HashMap::new();
        for (vector, urls) in serving.urls_of(&scores.keys().copied().collect::<HashSet<_>>()) {
            for url in urls {
                by_url.insert(url, scores[&vector]);
            }
        }
        timings.reverse_lookups_ms += elapsed(start);
        let start = Instant::now();
        let visits = crate::search::newest_visible_by_url_page(
            vault,
            &by_url.keys().copied().collect::<Vec<_>>(),
        )?;
        // A page's url rows can each read a vector; the page keeps its best score.
        let mut pages = HashMap::<i64, RelatedPage>::new();
        for (url, v) in visits {
            let score = by_url[&url];
            match pages.get_mut(&v.id) {
                Some(row) => row.score = row.score.max(score),
                None => {
                    pages.insert(
                        v.id,
                        RelatedPage {
                            history_id: v.id,
                            domain: site(&v.url),
                            url: v.url,
                            title: v.title,
                            profile_id: v.profile_id,
                            last_visit_time: v.visit_time,
                            score,
                        },
                    );
                }
            }
        }
        rows.extend(pages.into_values());
        timings.hydrate_ms += elapsed(start);
        let start = Instant::now();
        let selected = select(rows.clone(), url, &source_key);
        // Beyond six rows, read further only to replace the source site's fourth row, and only so
        // far: most pages' neighbours are all on their own site, which no amount of reading changes.
        let balanced = selected.iter().filter(|row| row.domain == source_key.0).count() <= 3;
        let done = candidates.is_empty()
            || read >= MAX_CANDIDATES
            || (selected.len() == LIMIT && balanced);
        timings.top_k_ms += elapsed(start);
        if done {
            break selected;
        }
        batch *= 2;
    };
    if !serving.is_current()? {
        return Ok(RelatedPages::Updating { static_model });
    }
    timings.total_ms = elapsed(total);
    Ok(RelatedPages::Ready { static_model, items })
}

fn site(url: &str) -> String {
    crate::visit_taxonomy::registrable_domain_for_url(url)
        .unwrap_or_else(|| crate::utils::url_domain(url))
}

fn fold_key(visit: &HistoryEntry) -> (String, String) {
    (site(&visit.url), headline(visit.title.as_deref().unwrap_or("")))
}

/// The visit the panel was opened for when its url row has a vector, or else the newest
/// visible visit of a url row of `url` that has one, with the vector.
fn source(
    vault: &Vault,
    url: &str,
    visit: Option<i64>,
    serving: &Serving,
) -> Result<Option<(HistoryEntry, u32)>> {
    if let Some(id) = visit {
        let selected = crate::search::visits(vault, &[id])?.into_iter().find(|row| row.url == url);
        if let Some(selected) = selected {
            let url_row = vault.store().read(Db::Archive, move |s| {
                s.query_one("SELECT url_id FROM visits WHERE id=?1", params![id], |r| {
                    Ok(r.get::<i64>(0)?)
                })
            })?;
            if let Some(vector) = serving.url_vector(url_row) {
                return Ok(Some((selected, vector)));
            }
        }
    }
    let address = url.to_owned();
    let urls = vault.store().read(Db::Archive, move |s| {
        s.query("SELECT id FROM urls WHERE url=?1", params![address], |r| Ok(r.get::<i64>(0)?))
    })?;
    let mut best: Option<(i64, i64, u32)> = None;
    for url_id in urls {
        let Some(vector) = serving.url_vector(url_id) else { continue };
        // One seek per url row, not a sort or walk of all the URL's visits.
        let newest = vault.store().read(Db::Archive, move |s| {
            s.query(
                "SELECT id,visit_time_ms FROM visits INDEXED BY idx_visits_visible_url_time
                 WHERE url_id=?1 AND reverted_at IS NULL ORDER BY visit_time_ms DESC,id DESC LIMIT 1",
                params![url_id],
                |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
            )
        })?;
        if let Some(&(id, time)) = newest.first()
            && best.is_none_or(|(at, vid, _)| (time, id) > (at, vid))
        {
            best = Some((time, id, vector));
        }
    }
    let Some((_, id, vector)) = best else { return Ok(None) };
    Ok(crate::search::visits(vault, &[id])?.into_iter().next().map(|v| (v, vector)))
}

fn headline(title: &str) -> String {
    let title = title.to_lowercase();
    let cut = [" - ", " | ", " – ", " — ", "_"]
        .iter()
        .filter_map(|separator| title.find(separator))
        .min();
    let title = match cut {
        Some(at) if title[..at].chars().count() >= 6 => &title[..at],
        _ => &title,
    };
    // Only numeric badges are folded; ordinary parenthesised words remain meaningful.
    static COUNTS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\([0-9]+\)|\[[0-9]+\]|（[0-9]+）").expect("literal count pattern")
    });
    COUNTS.replace_all(title, "").chars().filter(|c| !c.is_whitespace()).collect()
}

fn select(rows: Vec<RelatedPage>, url: &str, source: &(String, String)) -> Vec<RelatedPage> {
    let mut folded = HashMap::<(String, String), RelatedPage>::new();
    for row in rows {
        let key = (row.domain.clone(), headline(row.title.as_deref().unwrap_or("")));
        if row.url == url || &key == source {
            continue;
        }
        folded
            .entry(key)
            .and_modify(|old| {
                let score = old.score.max(row.score);
                if (row.last_visit_time, row.history_id) > (old.last_visit_time, old.history_id) {
                    *old = row.clone();
                }
                old.score = score;
            })
            .or_insert(row);
    }
    let mut rows = folded.into_values().collect::<Vec<_>>();
    rows.sort_unstable_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(b.last_visit_time.cmp(&a.last_visit_time))
            .then(b.history_id.cmp(&a.history_id))
    });
    let mut chosen = Vec::new();
    let mut own = 0;
    for (i, row) in rows.iter().enumerate() {
        if row.domain == source.0 {
            if own == 3 {
                continue;
            }
            own += 1;
        }
        chosen.push(i);
        if chosen.len() == LIMIT {
            break;
        }
    }
    if chosen.len() < LIMIT {
        for i in 0..rows.len() {
            if !chosen.contains(&i) {
                chosen.push(i);
            }
            if chosen.len() == LIMIT {
                break;
            }
        }
    }
    chosen.sort_unstable();
    chosen.into_iter().map(|i| rows[i].clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_and_selection_keep_distinct_pages_even_at_numeric_edges() {
        assert_eq!(headline("A useful thread - Board | Forum"), "ausefulthread");
        assert_eq!(headline("短文 - Board"), "短文-board");
        assert_eq!(headline("Inbox (28) [3] （2）"), "inbox");
        assert_eq!(headline("Story (part two)"), "story(parttwo)");
        assert_eq!(headline("download_manga.py"), "download");
        let row = |id, site: &str, title: &str, score, time| RelatedPage {
            history_id: id,
            url: format!("https://{site}/{id}"),
            title: Some(title.into()),
            domain: site.into(),
            profile_id: "chrome:Default".into(),
            last_visit_time: time,
            score,
        };
        let source = ("own.example".into(), headline("Source page"));
        let mut pages = vec![
            row(1, "own.example", "Source page - Board", 1., 1),
            row(2, "own.example", "Another article", 0.99, 2),
            row(3, "own.example", "Another article | Board", 0.98, 30),
        ];
        pages.extend((4..=9).map(|id| row(id, "own.example", &format!("Own page {id}"), 0.97, id)));
        pages.extend([
            row(10, "other.example", "Across sites", 0.96, 10),
            row(11, "third.example", "Third site", 0.95, 11),
        ]);
        let result = select(pages.clone(), "https://own.example/1", &source);
        assert_eq!(result.len(), 6);
        assert!(!result.iter().any(|r| r.history_id == 1 || r.history_id == 2));
        assert_eq!(result.iter().find(|r| r.history_id == 3).unwrap().score, 0.99);
        assert!(result.iter().any(|r| r.history_id == 10));
        assert!(result.iter().any(|r| r.history_id == 11));
        pages.extend(
            (12..=16).map(|id| row(id, "other.example", &format!("Other page {id}"), 0.94, id)),
        );
        let result = select(pages, "https://own.example/1", &source);
        assert_eq!(result.iter().filter(|r| r.domain == "own.example").count(), 3);
        assert_eq!(result[1].history_id, 9); // equal scores prefer the newest visible visit
        assert!(select(Vec::new(), "", &source).is_empty());
    }
}
