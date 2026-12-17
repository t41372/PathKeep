//! Responsibilities: rank all currently served keyword searches against one search vector.
//! Not responsible for: window clustering, lexical wordings, or embedding inference.
//! Failure modes: undone searches return; short/self/known wordings occupy rows; a missing source
//! borrows a vector; ties vary; one-vector and identical corpora fail at the sampled cut-off; an
//! index read from another archive answers for this one.
//! Tests: semantic-index.spec.ts exercises reads and navigation.
use super::AiProviderRuntime;
use super::page_vectors::Serving;
use crate::Vault;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};
use vault_store::{CancelToken, Db, params_owned as params};

/// A wording links directly to its own drill-in, preserving its all-time search evidence.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimilarSearch {
    pub query: String,
    pub searches: u64,
    pub last_searched_at: i64,
}

/// Optional availability is separate from a source whose vector has not been built yet.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum SimilarSearches {
    Unavailable {
        reason: String,
    },
    #[serde(rename_all = "camelCase")]
    NotIndexed {
        static_model: bool,
    },
    #[serde(rename_all = "camelCase")]
    Ready {
        static_model: bool,
        items: Vec<SimilarSearch>,
    },
}
impl SimilarSearches {
    /// Session/provider failures hide this optional section without failing the search page.
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self::Unavailable { reason: reason.into() }
    }
}
fn normalized(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// This read reuses the serving model, even while another model is selected for a new build.
pub fn similar_searches(
    vault: &Vault,
    provider: Option<&AiProviderRuntime>,
    query: &str,
    wordings: &[String],
) -> Result<SimilarSearches> {
    if !vault.config().ai.enabled || !vault.config().ai.semantic_index_enabled {
        return Ok(SimilarSearches::unavailable("semantic search is off"));
    }
    let Some(provider) = provider else {
        return Ok(SimilarSearches::unavailable("no embedding provider is configured"));
    };
    let serving = match Serving::for_provider(vault, provider, &CancelToken::new())? {
        Ok(serving) => serving,
        Err(why) => return Ok(SimilarSearches::unavailable(why.to_string())),
    };
    read(vault, &serving, query, wordings, super::runtime_uses_static(provider))
}

/// Ranks the current searches against `query`'s vector in `serving`.
pub(super) fn read(
    vault: &Vault,
    serving: &Serving,
    query: &str,
    wordings: &[String],
    static_model: bool,
) -> Result<SimilarSearches> {
    let source = normalized(query);
    let mut excluded = wordings.iter().map(|s| normalized(s)).collect::<HashSet<_>>();
    excluded.insert(source.clone());
    let current = current_searches(vault, serving)?;
    let Some(source_number) = serving.query_number(&source)? else {
        return Ok(SimilarSearches::NotIndexed { static_model });
    };
    if !current.rows.contains_key(&source_number) {
        return Ok(SimilarSearches::NotIndexed { static_model });
    }
    let vector = serving.query_vectors(&[source_number])?.remove(0);
    let threshold = current.threshold;
    let scores = serving.query_scores(&vector, &CancelToken::new())?;
    let mut top = Vec::<(u32, f32, i64)>::new();
    for &number in &current.listable {
        let score = scores[number as usize];
        let row = &current.rows[&number];
        if !score.is_finite()
            || score + 8. * f32::EPSILON < threshold
            || excluded.contains(&row.query)
        {
            continue;
        }
        top.push((number, score, row.last_searched_at));
        top.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then(b.2.cmp(&a.2))
                .then(current.rows[&a.0].query.cmp(&current.rows[&b.0].query))
        });
        top.truncate(8);
    }
    let mut items = top.into_iter().map(|(n, _, _)| current.rows[&n].clone()).collect::<Vec<_>>();
    // Only the eight selected wordings need their original spelling: one index seek each for its
    // newest event. (A correlated subquery over `json_each` was not planned as seeks: 0.9 s.)
    let queries = items.iter().map(|row| row.query.clone()).collect::<Vec<_>>();
    let spellings = vault.read(Db::Intelligence, move |session| {
        let mut spellings = Vec::with_capacity(queries.len());
        for query in queries {
            let spelling = session
                .query(
                    "SELECT e.raw_query FROM search_events_rows e INDEXED BY idx_search_events_query_time
                     CROSS JOIN archive.visits v ON v.id=e.visit_id
                     WHERE e.query_kind='keyword' AND e.normalized_query=?1 AND v.reverted_at IS NULL
                       AND e.generation IN (SELECT navigation FROM intelligence_generations)
                     ORDER BY e.visit_time_ms DESC,e.visit_id DESC LIMIT 1",
                    params![query.clone()],
                    |row| Ok(row.get::<String>(0)?),
                )?
                .into_iter()
                .next();
            spellings.push((query, spelling));
        }
        Ok(spellings)
    })?;
    let spellings = spellings.into_iter().collect::<HashMap<_, _>>();
    items.retain_mut(|row| {
        let Some(Some(spelling)) = spellings.get(&row.query) else {
            return false;
        };
        row.query.clone_from(spelling);
        true
    });
    Ok(SimilarSearches::Ready { static_model, items })
}

/// The searches the current Insights generation still serves, with the drill-in's cut-off.
struct Current {
    stamp: Stamp,
    /// Each current search with a vector, by its vector's number.
    rows: HashMap<u32, SimilarSearch>,
    /// The vector numbers of the searches that can be listed (current, not short).
    listable: Vec<u32>,
    threshold: f32,
}

/// What `Current` depends on: the archive folder, the searches Insights holds, the last archive
/// run that can show or hide visits, and the publication the vector numbers belong to.
#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    root: std::path::PathBuf,
    searches: String,
    archive_run: i64,
    publication: String,
}

/// Reading every search event takes about two seconds at a million distinct searches, and the
/// answer only changes with an Insights build, an archive run or a publication, so it is kept
/// until one of those moves.
fn current_searches(vault: &Vault, serving: &Serving) -> Result<Arc<Current>> {
    static CACHE: Mutex<Option<Arc<Current>>> = Mutex::new(None);
    let searches = super::page_vectors::searches_stamp(vault)?;
    let archive_run = vault.read(Db::Archive, |session| {
        Ok(session.query_one(
            "SELECT COALESCE(MAX(id),0) FROM runs
             WHERE run_type IN ('backup','import','rollback','restore','snapshot_restore')",
            (),
            |row| Ok(row.get::<i64>(0)?),
        )?)
    })?;
    let stamp = Stamp {
        root: vault.paths().app_root.clone(),
        searches,
        archive_run,
        publication: serving.stamp(),
    };
    if let Some(cached) = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
        && cached.stamp == stamp
    {
        return Ok(Arc::clone(cached));
    }
    let searches = vault.read(Db::Intelligence, move |session| {
        let mut searches = Vec::new();
        session.for_each(
            "SELECT e.normalized_query,COUNT(*),MAX(e.visit_time_ms)
             FROM search_events_rows e INDEXED BY idx_search_events_query_time
             CROSS JOIN archive.visits v ON v.id=e.visit_id
             WHERE e.query_kind='keyword' AND e.generation IN (SELECT navigation FROM intelligence_generations)
               AND v.reverted_at IS NULL
             GROUP BY e.normalized_query",
            (),
            |row| {
                searches.push(SimilarSearch {
                    query: row.get::<String>(0)?,
                    searches: row.get::<i64>(1)?.max(0) as u64,
                    last_searched_at: row.get(2)?,
                });
                Ok(())
            },
        )?;
        Ok(searches)
    })?;
    let mut rows = HashMap::with_capacity(searches.len());
    let mut listable = Vec::new();
    for search in searches {
        let Some(number) = serving.query_number(&search.query)? else { continue };
        if !is_short(&search.query) {
            listable.push(number);
        }
        rows.insert(number, search);
    }
    listable.sort_unstable();
    // Sample only the current generation's listable vectors: removed searches do not move the cut.
    let threshold = serving.query_cutoff(&listable, 99)?;
    let current = Arc::new(Current { stamp, rows, listable, threshold });
    *CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&current));
    Ok(current)
}

/// The short-word rule is shared by the report and drill-in, including supplementary CJK.
pub(super) fn is_short(query: &str) -> bool {
    let mut characters = query.chars().filter(|character| !character.is_whitespace());
    let Some(first) = characters.next() else {
        return true;
    };
    let second = characters.next();
    if characters.next().is_some() {
        return false;
    }
    if second.is_none()
        && (crate::visit_taxonomy::is_cjk_like(first) || matches!(first as u32, 0x20000..=0x323af))
    {
        return true;
    }
    static LATIN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^[\p{Latin}\p{Nd}\s]+$").expect("literal short-search pattern")
    });
    LATIN.is_match(query)
}
