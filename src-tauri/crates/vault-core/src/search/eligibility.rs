//! Responsibilities: canonical same-visit and text constraints, membership and hydration SQL.
//! Not responsible for: posting retrieval, ranking, indexing or opening databases.
//! Failure modes: dates and profiles match different visits; revokes leak from stale
//! index snapshots; wildcard input changes filter meaning; broad filters sort the archive;
//! a page changed after the snapshot is answered from its stored summary; oldest first
//! takes the newest visit, or another profile's first, as the scope's first; a scope pass
//! counts hidden visits or ones after the pin, gives a url row with no visit in scope (or one
//! twice), or seeks each visit's url row (7 s at 14.4M visits).
//! Tests: search::tests, search::summary_tests and the plan assertions below.
use super::{SearchHit, SearchRequest};
use crate::archive::search_query::ParsedHistorySearchQuery;
use std::collections::HashMap;
use vault_store::{Db, Result, Session, Store, Value};
/// The index's part of a site or domain condition: a page whose URL holds the value
/// (`instr(lower(p.url),…)`) holds its letters and digits in a row in its compact text, so a
/// page without them is ruled out before its visits are read. Only ASCII values qualify:
/// what the URL matched is then ASCII too, and the compact text lowers ASCII the same way.
/// The last character stays out, because normalization folds it into a combining mark that
/// follows it in the URL (`e` + U+0301 is `é`). A `|` splits the compact text, so a value
/// with one gets no filter. Changed pages are read whatever the filter says.
pub(super) fn url_prefilter(
    request: &SearchRequest,
    parsed: &ParsedHistorySearchQuery,
) -> Option<vault_search::Ast> {
    let mut parts: Vec<_> = request
        .domain
        .iter()
        .map(|domain| domain.to_lowercase())
        .chain(parsed.required_sites.iter().cloned())
        .filter_map(|value| {
            if !value.is_ascii() || value.contains('|') {
                return None;
            }
            let mut text: String = value
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .map(|character| character.to_ascii_lowercase())
                .collect();
            text.pop();
            (text.len() >= 3).then_some(vault_search::Ast::Substring { text })
        })
        .collect();
    match parts.len() {
        0 => None,
        1 => parts.pop(),
        _ => Some(vault_search::Ast::And(parts)),
    }
}

pub(super) const PAGE_VISITS: &str = "pages p CROSS JOIN urls u ON u.page_id=p.id CROSS JOIN visits v INDEXED BY idx_visits_visible_url_time ON v.url_id=u.id JOIN source_profiles sp ON sp.id=v.source_profile_id";

#[derive(Clone)]
pub(super) struct Scope {
    pub sql: String,
    pub params: Vec<Value>,
    /// Only visibility, profile and browser decide which visits count: each page's stored
    /// summary of its visible visits per profile answers the scope without reading them.
    pub summarized: bool,
    /// Only those and a date range (both ends included) decide: a page's summary answers it
    /// when each profile's visits lie wholly inside or wholly outside the range.
    pub range: Option<(i64, i64)>,
    /// Nothing but visibility and the pin decides: a pass reads the visits' url index alone.
    whole: bool,
    /// The newest visit the scope counts, once pinned.
    through: Option<i64>,
}
impl Scope {
    pub fn new(request: &SearchRequest, parsed: &ParsedHistorySearchQuery) -> Self {
        let mut scope = Self {
            sql: "v.reverted_at IS NULL".into(),
            params: Vec::new(),
            summarized: false,
            range: None,
            whole: false,
            through: None,
        };
        let visibility_only = scope.sql.len();
        if let Some(id) = &request.profile_id {
            scope.bind("sp.profile_key=", Value::Text(id.clone()));
        }
        if let Some(kind) = &request.browser_kind {
            scope.bind("sp.browser_kind=", Value::Text(kind.clone()));
        }
        // Anything added below is a condition no summary holds.
        let profiles_only = scope.sql.len();
        let start = request.start_time_ms.into_iter().chain(parsed.after_ms).max();
        let end = request.end_time_ms.into_iter().chain(parsed.before_ms).min();
        if let Some(time) = start {
            scope.bind("v.visit_time_ms>=", Value::Integer(time));
        }
        if let Some(time) = end {
            scope.bind("v.visit_time_ms<=", Value::Integer(time));
        }
        let dates_only = scope.sql.len();
        if let Some(domain) = &request.domain {
            scope.contains("lower(p.url)", &domain.to_lowercase(), false);
        }
        for (values, negative) in [(&parsed.required_sites, false), (&parsed.excluded_sites, true)]
        {
            for value in values {
                scope.contains("lower(p.url)", value, negative);
            }
        }
        for (values, negative) in [(&parsed.required_tags, false), (&parsed.excluded_tags, true)] {
            for value in values {
                scope.exists(
                    "SELECT 1 FROM url_tags t WHERE t.url=p.url AND lower(t.tag)=",
                    value,
                    negative,
                );
            }
        }
        for (values, negative) in [(&parsed.required_notes, false), (&parsed.excluded_notes, true)]
        {
            for value in values {
                let index = scope.param(Value::Text(value.clone()));
                scope.sql.push_str(&format!(" AND {}EXISTS(SELECT 1 FROM url_annotations a WHERE a.url=p.url AND instr(lower(a.notes),?{index})>0)",if negative{"NOT "}else{""}));
            }
        }
        for (values, negative) in
            [(&parsed.required_filetypes, false), (&parsed.excluded_filetypes, true)]
        {
            for ext in values {
                let index = scope.param(Value::Text(format!(".{ext}")));
                scope.sql.push_str(&format!(" AND {}(lower(p.url) LIKE '%'||?{index} OR instr(lower(p.url),?{index}||'?')>0 OR instr(lower(p.url),?{index}||'#')>0)",if negative{"NOT "}else{""}));
            }
        }
        for (columns, positive, negative) in [
            (
                ["title", "normalized_title"],
                &parsed.required_title_terms,
                &parsed.excluded_title_terms,
            ),
            (["url", "normalized_url"], &parsed.required_url_terms, &parsed.excluded_url_terms),
        ] {
            for value in positive {
                scope.document_text(&columns, value, false);
            }
            for value in negative {
                scope.document_text(&columns, value, true);
            }
        }
        for value in &parsed.excluded_terms {
            scope.document_text(
                &[
                    "url",
                    "title",
                    "normalized_url",
                    "normalized_title",
                    "normalized_search_terms",
                    "compact_text",
                ],
                value,
                true,
            );
        }
        if request.starred {
            scope.sql.push_str(" AND EXISTS(SELECT 1 FROM star st WHERE (st.entity_kind='url' AND st.entity_key=p.canonical_url) OR (st.entity_kind='domain' AND st.entity_key=p.registrable_domain))");
        }
        scope.summarized = scope.sql.len() == profiles_only;
        scope.whole = scope.sql.len() == visibility_only;
        if scope.sql.len() == dates_only && (start.is_some() || end.is_some()) {
            scope.range = Some((start.unwrap_or(i64::MIN), end.unwrap_or(i64::MAX)));
        }
        scope
    }
    fn document_text(&mut self, columns: &[&str], value: &str, negative: bool) {
        let index = self.param(Value::Text(value.into()));
        let terms = columns
            .iter()
            .map(|column| format!("instr(lower(d.{column}),?{index})>0"))
            .collect::<Vec<_>>()
            .join(" OR ");
        self.sql.push_str(&format!(
            " AND {}EXISTS(SELECT 1 FROM search_documents d WHERE d.page_id=p.id AND ({terms}))",
            if negative { "NOT " } else { "" }
        ));
    }
    pub(super) fn pin_visits(&mut self, through: i64) {
        self.through = Some(through);
        self.bind("v.id<=", Value::Integer(through));
    }
    fn param(&mut self, value: Value) -> usize {
        self.params.push(value);
        self.params.len()
    }
    fn bind(&mut self, left: &str, value: Value) {
        let index = self.param(value);
        self.sql.push_str(&format!(" AND {left}?{index}"));
    }
    fn contains(&mut self, field: &str, value: &str, negative: bool) {
        let index = self.param(Value::Text(value.into()));
        self.sql.push_str(&format!(
            " AND instr({field},?{index}){}0",
            if negative { "=" } else { ">" }
        ));
    }
    fn exists(&mut self, select: &str, value: &str, negative: bool) {
        let index = self.param(Value::Text(value.into()));
        self.sql.push_str(&format!(
            " AND {}EXISTS({select}?{index})",
            if negative { "NOT " } else { "" }
        ));
    }
    pub fn from(&self) -> &'static str {
        // Visits, URLs and pages are linked by NOT NULL foreign keys, so a scope that only tests
        // visits needs no page or profile row. Skipping them made a whole-archive pass at 1M
        // visits 30 % faster (552 → 385 ms).
        if !self.sql.contains("p.") {
            "visits v INDEXED BY idx_visits_visible_time_id CROSS JOIN urls u ON u.id=v.url_id"
        } else if self.sql.contains("sp.profile_key=") || self.sql.contains("sp.browser_kind=") {
            "source_profiles sp CROSS JOIN visits v INDEXED BY idx_visits_visible_profile_time_id ON v.source_profile_id=sp.id CROSS JOIN urls u ON u.id=v.url_id CROSS JOIN pages p ON p.id=u.page_id"
        } else {
            "visits v INDEXED BY idx_visits_visible_time_id CROSS JOIN urls u ON u.id=v.url_id CROSS JOIN pages p ON p.id=u.page_id JOIN source_profiles sp ON sp.id=v.source_profile_id"
        }
    }
}

/// What a session matched against, so hydration can recheck pages written after its snapshot.
pub(super) struct TextCheck {
    pub ast: vault_search::Ast,
    pub fuzzy: Option<super::query::FuzzyQuery>,
    pub indexed_seq: u64,
}

pub(super) struct Membership {
    bits: Vec<u64>,
    checked: Vec<u64>,
    complete: bool,
    newest: Vec<i64>,
    /// Each page's first visit in scope, kept only for the oldest-first order: another
    /// entry per page of the archive (2.9M at 14.4M visits) that no other order reads.
    first: Option<Vec<i64>>,
    counts: Vec<u64>,
}
impl Membership {
    fn new(max: usize, first: bool) -> Self {
        Self {
            bits: vec![0; max / 64 + 1],
            checked: vec![0; max / 64 + 1],
            complete: false,
            newest: vec![0; max + 1],
            first: first.then(|| vec![0; max + 1]),
            counts: vec![0; max + 1],
        }
    }
    fn insert(&mut self, id: usize, time: i64) {
        self.insert_visits(id, 1, time, time);
    }
    /// Adds `visits` of the page's visits in scope, the newest at `newest` and the first at
    /// `earliest`.
    fn insert_visits(&mut self, id: usize, visits: u64, newest: i64, earliest: i64) {
        self.counts[id] += visits;
        let new = !self.contains(id as u64);
        if new || self.newest[id] < newest {
            self.newest[id] = newest;
        }
        if let Some(first) = &mut self.first
            && (new || first[id] > earliest)
        {
            first[id] = earliest;
        }
        self.bits[id / 64] |= 1u64 << (id % 64);
    }
    pub fn contains(&self, id: u64) -> bool {
        self.bits.get(id as usize / 64).is_some_and(|word| word & (1u64 << (id % 64)) != 0)
    }
    pub(super) fn newest_times(&self) -> &[i64] {
        &self.newest
    }
    pub fn count(&self, id: u64) -> u64 {
        self.counts.get(id as usize).copied().unwrap_or(0)
    }
    pub fn newest(&self, id: u64) -> i64 {
        self.newest.get(id as usize).copied().unwrap_or(0)
    }
    /// The page's first visit in scope; its newest when first visits are not kept.
    pub fn first(&self, id: u64) -> i64 {
        match &self.first {
            Some(first) => first.get(id as usize).copied().unwrap_or(0),
            None => self.newest(id),
        }
    }
}
fn maximum_page_id(s: &Session<'_>) -> Result<usize> {
    Ok(s.query("SELECT id FROM pages ORDER BY id DESC LIMIT 1", (), |r| {
        Ok(r.get::<i64>(0)? as usize)
    })?
    .pop()
    .unwrap_or(0))
}
fn maximum_url_id(s: &Session<'_>) -> Result<usize> {
    Ok(s.query("SELECT id FROM urls ORDER BY id DESC LIMIT 1", (), |r| {
        Ok(r.get::<i64>(0)? as usize)
    })?
    .pop()
    .unwrap_or(0))
}

pub(super) fn load(
    store: &Store,
    scope: Scope,
    first: bool,
    cancel: vault_store::CancelToken,
) -> Result<Membership> {
    load_visits(store, scope, first, cancel, (), |_, _| {}).map(|(membership, ())| membership)
}

/// A url row with a visit in a search's scope, as a caller of `SearchSession::resolve_scope`
/// sees it: once each, whichever way the pass reads the visits.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScopeUrl {
    /// What a semantic index gives a vector.
    pub url: i64,
    pub page: u64,
}

/// Every url row's page, from the page index alone.
const URL_PAGES: &str = "SELECT u.id,u.page_id FROM urls u INDEXED BY idx_urls_page_id";
/// A whole-archive scope's url rows and their visits in it, counted in one pass over the
/// visits' url index alone. Seeking each visit's url row from the time index read 14.4M visits
/// in 7 s of a 7.6 s semantic search (M5 Max, encrypted archive); this read takes 1.25 s (1.4 s
/// with the first visits) and [`URL_PAGES`] 0.3 s.
const WHOLE_SCOPE_URLS: &str = "SELECT v.url_id,count(*),max(v.visit_time_ms) FROM visits v INDEXED BY idx_visits_visible_url_time WHERE v.reverted_at IS NULL AND v.id<=?1 GROUP BY v.url_id";
/// [`WHOLE_SCOPE_URLS`] with each url row's first visit, for the oldest-first order.
const WHOLE_SCOPE_URLS_FIRST: &str = "SELECT v.url_id,count(*),max(v.visit_time_ms),min(v.visit_time_ms) FROM visits v INDEXED BY idx_visits_visible_url_time WHERE v.reverted_at IS NULL AND v.id<=?1 GROUP BY v.url_id";

pub(super) fn load_visits<T: Send + 'static>(
    store: &Store,
    scope: Scope,
    first: bool,
    cancel: vault_store::CancelToken,
    mut state: T,
    mut url: impl FnMut(&mut T, ScopeUrl) + Send + 'static,
) -> Result<(Membership, T)> {
    store.read(Db::Archive, move |s| {
        let mut membership = Membership::new(maximum_page_id(s)?, first);
        let urls = maximum_url_id(s)?;
        if scope.whole {
            // url row -> its page (u32::MAX: none, so a visit without its row counts nowhere, as
            // in a join). Page ids fit: membership above holds an entry for each of them.
            let mut pages = vec![u32::MAX; urls + 1];
            s.for_each(URL_PAGES, (), |r| {
                cancel.check()?;
                if let Some(page) = pages.get_mut(r.get::<i64>(0)? as usize) {
                    *page = u32::try_from(r.get::<i64>(1)?)
                        .map_err(|error| vault_store::Error::Operation(Box::new(error)))?;
                }
                Ok(())
            })?;
            let sql = if first { WHOLE_SCOPE_URLS_FIRST } else { WHOLE_SCOPE_URLS };
            s.for_each(sql, [scope.through.unwrap_or(i64::MAX)], |r| {
                cancel.check()?;
                let id = r.get::<i64>(0)?;
                let Some(&page) = pages.get(id as usize).filter(|page| **page != u32::MAX) else {
                    return Ok(());
                };
                let newest = r.get::<i64>(2)?;
                let earliest = if first { r.get::<i64>(3)? } else { newest };
                membership.insert_visits(page as usize, r.get::<i64>(1)? as u64, newest, earliest);
                url(&mut state, ScopeUrl { url: id, page: u64::from(page) });
                Ok(())
            })?;
        } else {
            let mut given = vec![0u64; urls / 64 + 1];
            s.for_each(
                &format!(
                    "SELECT u.page_id,v.visit_time_ms,v.url_id FROM {} WHERE {}",
                    scope.from(),
                    scope.sql
                ),
                scope.params,
                |r| {
                    cancel.check()?;
                    let page = r.get::<i64>(0)? as usize;
                    membership.insert(page, r.get(1)?);
                    let id = r.get::<i64>(2)?;
                    let (word, bit) = (id as usize / 64, 1u64 << (id as usize % 64));
                    if let Some(word) = given.get_mut(word)
                        && *word & bit == 0
                    {
                        *word |= bit;
                        url(&mut state, ScopeUrl { url: id, page: page as u64 });
                    }
                    Ok(())
                },
            )?;
        }
        membership.complete = true;
        Ok((membership, state))
    })
}

/// Identify changed candidates in the same transaction that reads their visits and text.
/// Only a lagging reader needs stamp evidence. An absent stamp then requires verification.
pub(super) fn changed_pages(
    s: &Session<'_>,
    ids: impl IntoIterator<Item = i64>,
    indexed_seq: u64,
) -> Result<Vec<i64>> {
    if super::documents::watermark(s)? <= indexed_seq {
        return Ok(Vec::new());
    }
    let mut params = ids.into_iter().collect::<Vec<_>>();
    let values = vec!["(?)"; params.len()].join(",");
    params.push(indexed_seq as i64);
    s.query(
        &format!(
            "WITH requested(id) AS (VALUES {values})
            SELECT r.id FROM requested r LEFT JOIN search_page_changes c ON c.page_id=r.id
            WHERE c.last_seq IS NULL OR c.last_seq>?"
        ),
        params,
        |r| Ok(r.get::<i64>(0)?),
    )
}

/// A missing or invisible document also invalidates a stale posting.
fn text_mismatches(
    s: &Session<'_>,
    ids: &[i64],
    ast: &vault_search::Ast,
    fuzzy: Option<&super::query::FuzzyQuery>,
) -> Result<Vec<u64>> {
    let mut valid = std::collections::HashSet::new();
    let fields = fuzzy.map_or(super::query::fields_read(ast), |fuzzy| {
        fuzzy.fields_read().union(super::query::fields_read(ast))
    });
    s.for_each(
        &format!(
            "SELECT {} FROM search_documents d WHERE d.page_id IN ({}) AND d.newest_visit_ms IS NOT NULL",
            super::documents::columns(fields),
            vec!["?"; ids.len()].join(",")
        ),
        ids.to_vec(),
        |row| {
            let doc = super::documents::document(row)?;
            let matches = super::query::matches_document(ast, &doc)
                && fuzzy.is_none_or(|fuzzy| fuzzy.matches(&doc));
            if matches {
                valid.insert(doc.page_id);
            }
            Ok(())
        },
    )?;
    Ok(ids.iter().map(|id| *id as u64).filter(|id| !valid.contains(id)).collect())
}

/// [`text_mismatches`] of a typo search for pages unchanged since the pinned index, which
/// answered the walk's own query and each exact part (`evidence`, bits as
/// [`super::query::FuzzyQuery::evidence`] numbers them): only the misspelled words are left to
/// look for, so only the fields a misspelling is looked for in are read and tokenized. That
/// was a typo search's whole time at 14.4M visits: most nominated pages match nothing.
fn typo_mismatches(
    s: &Session<'_>,
    ids: &[i64],
    evidence: &HashMap<i64, u64>,
    fuzzy: &super::query::FuzzyQuery,
) -> Result<Vec<u64>> {
    let mut valid = std::collections::HashSet::new();
    s.for_each(
        &format!(
            "SELECT {} FROM search_documents d WHERE d.page_id IN ({}) AND d.newest_visit_ms IS NOT NULL",
            super::documents::columns(super::documents::Fields::TYPO),
            vec!["?"; ids.len()].join(",")
        ),
        ids.to_vec(),
        |row| {
            let doc = super::documents::document(row)?;
            if evidence
                .get(&(doc.page_id as i64))
                .is_some_and(|bits| fuzzy.matches_with(*bits, &doc))
            {
                valid.insert(doc.page_id);
            }
            Ok(())
        },
    )?;
    Ok(ids.iter().map(|id| *id as u64).filter(|id| !valid.contains(id)).collect())
}

/// Each page's row shows its newest visit in scope, or its first when `first` (oldest first).
pub(super) fn hydrate(
    s: &Session<'_>,
    scope: &Scope,
    hits: &[vault_search::Hit],
    text: &TextCheck,
    first: bool,
) -> Result<Vec<SearchHit>> {
    if hits.is_empty() {
        return Ok(Vec::new());
    }
    let mut params = scope.params.clone();
    let keys = hits
        .iter()
        .map(|h| {
            params.push(Value::Integer(h.page_id as i64));
            format!("?{}", params.len())
        })
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT p.id,v.id,sp.profile_key,p.url,u.title,v.visit_time_ms,v.visit_time_iso,v.visit_duration_ms,v.transition_type,v.source_visit_id,v.app_id,d.enrichment_text FROM {PAGE_VISITS} LEFT JOIN search_documents d ON d.page_id=p.id WHERE p.id IN ({keys}) AND {}",
        scope.sql
    );
    let mut rows: HashMap<i64, crate::HistoryEntry> = HashMap::new();
    s.for_each(&sql, params, |r| {
        let page = r.get::<i64>(0)?;
        let id = r.get::<i64>(1)?;
        let time = r.get::<i64>(5)?;
        let count = rows.get(&page).and_then(|v| v.visit_count).unwrap_or(0) + 1;
        let shown = rows.get(&page).is_none_or(|v| {
            if first {
                (time, id) < (v.visit_time, v.id)
            } else {
                (time, id) > (v.visit_time, v.id)
            }
        });
        if shown {
            let url = r.get::<String>(3)?;
            rows.insert(
                page,
                crate::HistoryEntry {
                    id,
                    profile_id: r.get::<Option<String>>(2)?.unwrap_or_default(),
                    domain: crate::utils::url_domain(&url),
                    url,
                    title: r.get(4)?,
                    visit_time: time,
                    visited_at: chrono::DateTime::from_timestamp_millis(time)
                        .map(|time| time.to_rfc3339())
                        .unwrap_or_default(),
                    duration_ms: r.get(7)?,
                    transition: r.get(8)?,
                    source_visit_id: r
                        .get::<Option<String>>(9)?
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(0),
                    app_id: r.get(10)?,
                    favicon: None,
                    enrichment_excerpt: r
                        .get::<Option<String>>(11)?
                        .and_then(|text| crate::archive::cap_enrichment_excerpt(&text)),
                    visit_count: Some(count),
                },
            );
        } else {
            rows.get_mut(&page).unwrap().visit_count = Some(count);
        }
        Ok(())
    })?;
    let ids = hits.iter().map(|hit| hit.page_id as i64);
    let ids = changed_pages(s, ids, text.indexed_seq)?;
    if !ids.is_empty() {
        for id in text_mismatches(s, &ids, &text.ast, text.fuzzy.as_ref())? {
            rows.remove(&(id as i64));
        }
    }
    Ok(hits
        .iter()
        .filter_map(|h| {
            rows.remove(&(h.page_id as i64)).map(|visit| SearchHit {
                reason: None,
                page_id: h.page_id as i64,
                score: h.score,
                visit,
            })
        })
        .collect())
}

impl Membership {
    pub(super) fn empty(store: &Store, first: bool) -> Result<Self> {
        store.read(Db::Archive, move |s| {
            let max = maximum_page_id(s)?;
            Ok(Self::new(max, first))
        })
    }
    /// Batches bound the SQL request, not the candidate universe. Both ranking and
    /// counting share this session's canonical membership, so a page is read once.
    ///
    /// A page unchanged since the pinned index is answered by the index: its text matched
    /// there, and its stored summary (when the walk read one) is its visible visits in scope.
    /// Only a changed page, or a matching page without a summary, reads its visits. In a typo
    /// search the index's postings only nominate a page; one the proof does not hold is read
    /// and checked as well, unchanged ones only for the misspelled words (`typo_mismatches`).
    pub(super) fn ensure(
        &mut self,
        store: &Store,
        scope: &Scope,
        candidates: &[vault_search::Candidate],
        cancel: &vault_store::CancelToken,
        ast: &vault_search::Ast,
        indexed_seq: u64,
        fuzzy: Option<&super::query::FuzzyQuery>,
    ) -> Result<()> {
        let pending: Vec<vault_search::Candidate> = candidates
            .iter()
            .filter(|candidate| !self.resolved(candidate.hit.page_id))
            .copied()
            .collect();
        if pending.is_empty() {
            return Ok(());
        }
        let requested = pending.iter().map(|c| c.hit.page_id as i64).collect::<Vec<_>>();
        let typo = fuzzy.is_some();
        let ast = ast.clone();
        let fuzzy = fuzzy.cloned();
        let scope = scope.clone();
        let cancel = cancel.clone();
        let read = pending.clone();
        let (found, changed) = store.read(Db::Archive, move |s| {
            // The dictionary and the summaries describe the pinned projection. A changed or
            // unstamped page from the legacy posting stream still gets the full check.
            let changed = changed_pages(s, requested, indexed_seq)?
                .into_iter()
                .collect::<std::collections::HashSet<_>>();
            // One pass, since a typo search nominates nearly every page: which pages need
            // their visits read, whose text is checked first, and how. A set or a map of every
            // candidate cost a misspelled common word, whose pages the proof nearly all holds,
            // more than its checks. A walk yields each page once.
            let mut ids = Vec::new();
            let mut whole = Vec::new();
            let mut typo_only = Vec::new();
            let mut evidence = HashMap::new();
            for c in &read {
                let id = c.hit.page_id as i64;
                let changed_page = changed.contains(&id);
                if !(changed_page || (c.possible && (c.summary.is_none() || (typo && !c.proven)))) {
                    continue;
                }
                ids.push(id);
                // The text first: grams only nominate fuzzy candidates, so a typo search
                // nominates nearly every page and few match. Check every one the proof does not
                // hold on its first resolution, and every changed page; read visits only for
                // those that pass.
                let checked = changed_page || (typo && !c.proven);
                if !checked {
                    continue;
                }
                // An unchanged page from a walk that answered the exact parts is checked only
                // for the misspelled words; a changed one, or one without answers, whole.
                match c.evidence.filter(|_| typo && !changed_page) {
                    Some(bits) => {
                        evidence.insert(id, bits);
                        typo_only.push(id);
                    }
                    None => whole.push(id),
                }
            }
            let mut mismatched = std::collections::HashSet::new();
            if !whole.is_empty() {
                mismatched.extend(text_mismatches(s, &whole, &ast, fuzzy.as_ref())?);
            }
            if let Some(fuzzy) = fuzzy.as_ref().filter(|_| !typo_only.is_empty()) {
                mismatched.extend(typo_mismatches(s, &typo_only, &evidence, fuzzy)?);
            }
            ids.retain(|id| !mismatched.contains(&(*id as u64)));
            if ids.is_empty() {
                return Ok((HashMap::new(), changed));
            }
            let mut params = scope.params;
            let keys = ids
                .iter()
                .map(|id| {
                    params.push(Value::Integer(*id));
                    format!("?{}", params.len())
                })
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!(
                "SELECT p.id,v.visit_time_ms FROM {PAGE_VISITS} WHERE p.id IN ({keys}) AND {}",
                scope.sql
            );
            // page -> (visits, newest, first)
            let mut pages: HashMap<usize, (u64, i64, i64)> = HashMap::new();
            s.for_each(&sql, params, |r| {
                cancel.check()?;
                let id = r.get::<i64>(0)? as usize;
                let time = r.get::<i64>(1)?;
                let entry = pages.entry(id).or_insert((0, time, time));
                entry.0 += 1;
                entry.1 = entry.1.max(time);
                entry.2 = entry.2.min(time);
                Ok(())
            })?;
            Ok((pages, changed))
        })?;
        let mut found = found;
        for candidate in &pending {
            let id = candidate.hit.page_id as usize;
            if let Some(summary) = candidate.summary
                && candidate.possible
                && (!typo || candidate.proven)
                && summary.visits > 0
                && !changed.contains(&(id as i64))
            {
                found
                    .insert(id, (summary.visits, summary.newest_visit_ms, summary.oldest_visit_ms));
            }
        }
        for candidate in pending {
            let id = candidate.hit.page_id as usize;
            if id >= self.newest.len() {
                self.newest.resize(id + 1, 0);
                if let Some(first) = &mut self.first {
                    first.resize(id + 1, 0);
                }
                self.counts.resize(id + 1, 0);
                self.bits.resize(id / 64 + 1, 0);
                self.checked.resize(id / 64 + 1, 0);
            }
            self.checked[id / 64] |= 1u64 << (id % 64);
        }
        for (id, (count, newest, earliest)) in found {
            self.bits[id / 64] |= 1u64 << (id % 64);
            self.counts[id] = count;
            self.newest[id] = newest;
            if let Some(first) = &mut self.first {
                first[id] = earliest;
            }
        }
        Ok(())
    }
    fn resolved(&self, id: u64) -> bool {
        self.complete
            || self
                .checked
                .get(id as usize / 64)
                .is_some_and(|word| word & (1u64 << (id % 64)) != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vault_store::{CancelToken, Priority, params};

    /// Visits 1–9: page 1 has two url rows in one profile, the second with only a hidden
    /// visit; page 2 one row in each profile; page 3 only a hidden visit; page 4 only a visit
    /// after the pin; page 5 one before it and one after. Returns the pin.
    fn seed_scope(vault: &crate::Vault) -> i64 {
        vault
            .store()
            .write(Db::Archive, Priority::Batch, |s| {
                for (id, key) in [(1, "chrome:Default"), (2, "firefox:other")] {
                    s.execute("INSERT INTO source_profiles(id,profile_key,browser_kind,profile_name,profile_path,discovered_at) VALUES(?1,?2,?2,'test','test','now')", params![id, key])?;
                }
                for page in 1..=5i64 {
                    let url = format!("https://scope.test/{page}");
                    s.execute(
                        "INSERT INTO pages(id,url,canonical_url) VALUES(?1,?2,?2)",
                        params![page, url.as_str()],
                    )?;
                }
                // (url row, page, profile)
                let urls = [(1, 1, 1), (2, 1, 1), (3, 2, 2), (4, 2, 1), (5, 3, 1), (6, 4, 1), (7, 5, 1)];
                for (url, page, profile) in urls {
                    let text = format!("https://scope.test/{page}");
                    s.execute("INSERT INTO urls(id,page_id,url,title,source_profile_id,source_url_id,first_visit_ms,first_visit_iso,last_visit_ms,last_visit_iso,created_by_run_id) VALUES(?1,?2,?3,'t',?4,?1,0,'then',0,'then',0)", params![url, page, text.as_str(), profile])?;
                }
                // (visit, url row, time, hidden)
                for (id, url, time, hidden) in [
                    (1, 1, 100, false),
                    (2, 1, 300, false),
                    (3, 2, 200, true),
                    (4, 3, 150, false),
                    (5, 4, 50, false),
                    (6, 5, 400, true),
                    (7, 7, 700, false),
                    (8, 6, 500, false),
                    (9, 7, 900, false),
                ] {
                    let profile = urls.iter().find(|row| row.0 == url).unwrap().2;
                    s.execute("INSERT INTO visits(id,url_id,source_profile_id,visit_time_ms,visit_time_iso,created_by_run_id,reverted_at) VALUES(?1,?2,?3,?4,'then',0,?5)", params![id, url, profile, time, hidden.then_some("2026-01-01")])?;
                }
                Ok(())
            })
            .unwrap();
        7
    }

    /// The pages in scope as (page, visits, newest, first), and the url rows the pass gave.
    /// A pass without first visits must agree on everything else.
    fn pass(
        vault: &crate::Vault,
        request: SearchRequest,
        through: i64,
    ) -> (Vec<(u64, u64, i64, i64)>, Vec<i64>) {
        let read = |first: bool| {
            let mut scope = Scope::new(&request, &ParsedHistorySearchQuery::default());
            scope.pin_visits(through);
            let (membership, mut urls) = load_visits(
                vault.store(),
                scope,
                first,
                CancelToken::new(),
                Vec::new(),
                |urls: &mut Vec<i64>, url| urls.push(url.url),
            )
            .unwrap();
            urls.sort_unstable();
            let pages = (1..=5)
                .filter(|page| membership.contains(*page))
                .map(|page| {
                    (page, membership.count(page), membership.newest(page), membership.first(page))
                })
                .collect::<Vec<_>>();
            (pages, urls)
        };
        let (with_first, without) = (read(true), read(false));
        let unordered = |pages: &[(u64, u64, i64, i64)]| {
            pages.iter().map(|page| (page.0, page.1, page.2)).collect::<Vec<_>>()
        };
        assert_eq!((unordered(&with_first.0), &with_first.1), (unordered(&without.0), &without.1));
        with_first
    }

    #[test]
    fn scope_passes_count_visible_pinned_visits_and_give_each_url_row_once() {
        let vault = crate::Vault::open_temp().unwrap();
        let through = seed_scope(&vault);
        // The whole archive: page 1's row 2, page 3 and whatever came after the pin stay out.
        assert_eq!(
            pass(&vault, SearchRequest::default(), through),
            (vec![(1, 2, 300, 100), (2, 2, 150, 50), (5, 1, 700, 700)], vec![1, 3, 4, 7])
        );
        // One profile: page 2's row in the other one stays out.
        let profile =
            SearchRequest { profile_id: Some("chrome:Default".into()), ..Default::default() };
        assert_eq!(
            pass(&vault, profile, through),
            (vec![(1, 2, 300, 100), (2, 1, 50, 50), (5, 1, 700, 700)], vec![1, 4, 7])
        );
        // Dates, both ends included.
        let dates = SearchRequest {
            start_time_ms: Some(100),
            end_time_ms: Some(300),
            ..Default::default()
        };
        assert_eq!(
            pass(&vault, dates, through),
            (vec![(1, 2, 300, 100), (2, 1, 150, 150)], vec![1, 3])
        );
    }

    #[test]
    fn whole_archive_passes_read_the_url_and_page_indexes_alone() {
        let vault = crate::Vault::open_temp().unwrap();
        for (sql, index, params) in [
            (WHOLE_SCOPE_URLS, "idx_visits_visible_url_time", vec![Value::Integer(1)]),
            (WHOLE_SCOPE_URLS_FIRST, "idx_visits_visible_url_time", vec![Value::Integer(1)]),
            (URL_PAGES, "idx_urls_page_id", Vec::new()),
        ] {
            let explain = format!("EXPLAIN QUERY PLAN {sql}");
            let plan = vault
                .store()
                .read(Db::Archive, move |s| s.query(&explain, params, |r| Ok(r.get::<String>(3)?)))
                .unwrap()
                .join("\n");
            assert!(plan.contains(&format!("COVERING INDEX {index}")), "{plan}");
            // Turso says "USE SORTER FOR GROUP BY" when the index order does not serve the
            // grouping: the read would then hold every visit before giving a row.
            let plan = plan.to_lowercase();
            assert!(!plan.contains("sorter") && !plan.contains("temp b-tree"), "{plan}");
        }
    }

    #[test]
    fn a_cancelled_scope_pass_stops() {
        let vault = crate::Vault::open_temp().unwrap();
        let through = seed_scope(&vault);
        let cancel = CancelToken::new();
        cancel.cancel();
        let mut scope = Scope::new(&SearchRequest::default(), &ParsedHistorySearchQuery::default());
        scope.pin_visits(through);
        assert!(load_visits(vault.store(), scope, false, cancel, (), |_, _| {}).is_err());
    }
    #[test]
    fn posting_batches_seek_page_urls_and_visible_visits_without_archive_scans() {
        let vault = crate::Vault::open_temp().unwrap();
        let plan=vault.store().read(Db::Archive,|s|s.query(
            &format!("EXPLAIN QUERY PLAN SELECT p.id,v.visit_time_ms FROM {PAGE_VISITS} WHERE p.id IN (1,2) AND v.reverted_at IS NULL"),
            (),|r|Ok(r.get::<String>(3)?))).unwrap().join("\n");
        assert!(plan.contains("idx_urls_page_id"), "{plan}");
        assert!(plan.contains("idx_visits_visible_url_time"), "{plan}");
        assert!(
            !plan.contains("SCAN v") && !plan.contains("SCAN p") && !plan.contains("SCAN u"),
            "{plan}"
        );
        assert!(!plan.to_lowercase().contains("temp b-tree"), "{plan}");
    }
    #[test]
    fn selective_scopes_seek_canonical_time_indexes_without_sorting() {
        let vault = crate::Vault::open_temp().unwrap();
        for request in [
            SearchRequest { start_time_ms: Some(8), end_time_ms: Some(12), ..Default::default() },
            SearchRequest {
                profile_id: Some("chrome".into()),
                start_time_ms: Some(8),
                ..Default::default()
            },
        ] {
            let expected = if request.profile_id.is_some() {
                "idx_visits_visible_profile_time_id"
            } else {
                "idx_visits_visible_time_id"
            };
            let scope = Scope::new(&request, &ParsedHistorySearchQuery::default());
            let sql = format!(
                "EXPLAIN QUERY PLAN SELECT u.page_id,v.visit_time_ms FROM {} WHERE {}",
                scope.from(),
                scope.sql
            );
            let plan = vault
                .store()
                .read(Db::Archive, move |s| {
                    s.query(&sql, scope.params, |r| Ok(r.get::<String>(3)?))
                })
                .unwrap()
                .join("\n");
            assert!(plan.contains(expected), "{plan}");
            assert!(!plan.to_lowercase().contains("temp b-tree"), "{plan}");
        }
    }
}
