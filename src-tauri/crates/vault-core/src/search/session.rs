//! Responsibilities: pin posting walks, join canonical eligibility in bounded batches,
//! collect global top-k, count independently and bind continuation keys.
//! Not responsible for: transport scheduling, database ownership or index writes.
//! Failure modes: canonical scans delay every first result; counts block ranking;
//! provisional cursors escape; backup/revocation moves pages across cursors;
//! revokes leak during hydration; a stream of writes keeps restarting a search;
//! close retains handles; summaries answer a scope they do not hold (dates, pages).
//! Tests: search::tests, summary_tests, ported_grouped, ported_regex, engine contracts.
use super::{
    Indexer, SearchCount, SearchProgress, SearchRequest, SearchStep,
    eligibility::{self, Membership, Scope},
    query,
};
use anyhow::{Context, Result, bail};
use std::{
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use vault_search::{Hit, MatchHandle, RankCollector, SortOrder};
use vault_store::{CancelToken, Db, Store};
/// Dense fused scores keep retained sessions proportional to page IDs, without hash buckets.
pub(crate) struct Scores {
    pub values: Vec<f32>,
    pub reasons: Vec<u8>,
}
impl Scores {
    fn contains(&self, id: u64) -> bool {
        self.reasons.get(id as usize).is_some_and(|reason| *reason != 0)
    }
}
const MATCH_REASONS: [&str; 8] = [
    "",
    "lexical",
    "semantic",
    "lexical+semantic",
    "",
    "lexical+starred",
    "semantic+starred",
    "lexical+semantic+starred",
];
const CANDIDATE_BATCH: usize = 1024;

/// A session retains one immutable index snapshot and its canonical page membership.
pub(super) struct RunningSession {
    store: Weak<Store>,
    indexer: Weak<Indexer>,
    scope: Scope,
    scores: Option<Arc<Scores>>,
    notes: Vec<crate::AiSearchNote>,
    ast: vault_search::Ast,
    fuzzy: Option<query::FuzzyQuery>,
    reader: Option<vault_search::SearchSession>,
    rank: Option<MatchHandle>,
    count: Option<MatchHandle>,
    collector: RankCollector,
    membership: Membership,
    rank_done: bool,
    count_done: bool,
    matched_pages: u64,
    matched_visits: u64,
    rank_progress: SearchProgress,
    count_progress: SearchProgress,
    cursor: Option<Hit>,
    after: Option<Hit>,
    token: Option<String>,
    page_size: usize,
    page: u64,
    returned: Vec<u64>,
    page_ids: Vec<u64>,
    order: SortOrder,
    cancel: CancelToken,
    regex: Option<super::regex::Scan>,
    fallback: Option<SearchRequest>,
    /// The exact words matched no page, so this is the typo search that took over: every step
    /// says so, and the screen labels its rows as similar spellings.
    similar_spellings: bool,
}
impl RunningSession {
    pub(super) fn start_owned(
        store: &Arc<Store>,
        indexer: &Arc<Indexer>,
        request: SearchRequest,
        cancel: CancelToken,
        // Whether the index may settle unchanged pages on its own: their visit summaries, the
        // URL check, the typo filter and the typo proof. Off only for the archive-reading test
        // baseline.
        from_index: bool,
    ) -> Result<Self> {
        anyhow::ensure!(request.page_size > 0, "page size must be positive");
        let mut query = if request.regex {
            query::build("", false)
        } else {
            query::build(&request.query, request.fuzzy)
        };
        let request = SearchRequest { starred: request.starred || query.starred, ..request };
        let mut scope = Scope::new(&request, &query.filters);
        let order = sort_order(request.sort.as_deref());
        let profile_id = if let Some(profile) = request.profile_id.clone() {
            let ids = store.read(Db::Archive, move |s| {
                s.query("SELECT id FROM source_profiles WHERE profile_key=?1", [profile], |r| {
                    Ok(r.get::<i64>(0)? as u64)
                })
            })?;
            let id = ids.into_iter().next();
            if id.is_none() {
                query.ast = vault_search::Ast::Or(Vec::new());
            }
            id
        } else {
            None
        };
        // A date range the index's summaries can answer resolves per posting batch like any
        // other search. Other date scopes read every visit in range up front through the
        // canonical range indexes; fuzzy candidates are validated per batch.
        let ranged = from_index && !request.regex && scope.range.is_some();
        // Ranking and counting read each unchanged page's visits from the index. A typo search
        // reads the candidates the index cannot prove (`FuzzyQuery::proof`); dates, sites, tags,
        // notes, words and stars are conditions on visits or pages that no summary holds.
        let summary = if from_index && !request.regex && (scope.summarized || ranged) {
            if request.profile_id.is_none() && request.browser_kind.is_none() {
                Some(vault_search::ProfileScope::All)
            } else {
                let (key, kind) = (request.profile_id.clone(), request.browser_kind.clone());
                let ids = store.read(Db::Archive, move |s| {
                    s.query(
                        "SELECT id FROM source_profiles WHERE (?1 IS NULL OR profile_key=?1) AND (?2 IS NULL OR browser_kind=?2)",
                        vault_store::params![key, kind],
                        |r| Ok(r.get::<i64>(0)? as u64),
                    )
                })?;
                Some(vault_search::ProfileScope::Only(ids.into()))
            }
        } else {
            None
        };
        let filters = vault_search::Filters {
            order,
            profile_id,
            range: scope.range.filter(|_| summary.is_some()),
            summary,
            ..Default::default()
        };
        // The index's reader before the archive's visits: the archive holds every write the
        // reader does, so a page written in between is one the reader is behind on, and the
        // session reads it from the archive (`changed_pages`). The other way round, a backup in
        // between left a reader newer than the pinned visits, and its summaries ranked and
        // counted visits the session never shows.
        let pinned = if request.regex {
            None
        } else {
            Some(indexer.index()?.search(query.ast.clone(), filters.clone())?)
        };
        #[cfg(test)]
        run_between_snapshots();
        let (canonical_seq, through) = store.read(Db::Archive, |s| {
            let through = s
                .query("SELECT id FROM visits ORDER BY id DESC LIMIT 1", (), |r| {
                    Ok(r.get::<i64>(0)?)
                })?
                .pop()
                .unwrap_or(0);
            Ok((super::documents::watermark(s)?, through))
        })?;
        scope.pin_visits(through);
        let regex = if request.regex {
            Some(super::regex::Scan::new(
                &request.query,
                scope.clone(),
                request.page_size + 1,
                order,
                indexer,
                store,
            )?)
        } else {
            None
        };
        let fuzzy = query.fuzzy.clone();
        let fallback = (!request.fuzzy && fuzzy.is_some() && regex.is_none())
            .then(|| SearchRequest { fuzzy: true, ..request.clone() });
        let eager = !request.fuzzy
            && !ranged
            && (request.start_time_ms.is_some()
                || request.end_time_ms.is_some()
                || query.filters.after_ms.is_some()
                || query.filters.before_ms.is_some());
        let first = order == SortOrder::Oldest;
        // What the pinned reader holds, never the index's newest commit: a commit lands on disk
        // before new sessions get its reader.
        let indexed_seq = pinned.as_ref().map_or(0, vault_search::SearchSession::last_applied_seq);
        let membership = if eager && regex.is_none() && indexed_seq >= canonical_seq {
            eligibility::load(store, scope.clone(), first, cancel.clone())?
        } else {
            Membership::empty(store, first)?
        };
        let reader = if let Some(reader) = pinned {
            // The index's newest visits are the archive's only while it holds every write the
            // session counts.
            let reader = match scope.range {
                Some((start, _)) if filters.summary.is_some() && indexed_seq >= canonical_seq => {
                    reader.requery(
                        query.ast.clone(),
                        vault_search::Filters { newer_than: Some(start), ..filters },
                    )?
                }
                _ => reader,
            };
            let typo = fuzzy
                .as_ref()
                .filter(|_| request.fuzzy && from_index)
                .and_then(query::FuzzyQuery::candidate_filter);
            let url =
                from_index.then(|| eligibility::url_prefilter(&request, &query.filters)).flatten();
            let filter = match (typo, url) {
                (Some(typo), Some(url)) => Some(vault_search::Ast::And(vec![typo, url])),
                (typo, url) => typo.or(url),
            };
            let reader = match filter {
                Some(filter) => reader.with_verifier_filter(filter)?,
                None => reader,
            };
            let proof = fuzzy
                .as_ref()
                .filter(|_| request.fuzzy && from_index)
                .and_then(query::FuzzyQuery::proof);
            let reader = match proof {
                Some(proof) => reader.with_proof_filter(proof)?,
                None => reader,
            };
            // The exact parts of a typo search, which the index answers for a page unchanged
            // since this pin: such a page is read only for the misspelled words.
            let evidence = fuzzy
                .as_ref()
                .filter(|_| request.fuzzy && from_index)
                .and_then(query::FuzzyQuery::evidence);
            Some(match evidence {
                Some(evidence) => reader.with_evidence_filters(evidence)?,
                None => reader,
            })
        } else {
            None
        };
        let rank = reader.as_ref().map(|r| r.start_matches(true)).transpose()?;
        let count = reader.as_ref().map(|r| r.start_matches(false)).transpose()?;
        Ok(Self {
            store: Arc::downgrade(store),
            indexer: Arc::downgrade(indexer),
            scope,
            scores: None,
            notes: Vec::new(),
            ast: query.ast,
            fuzzy: if request.fuzzy { fuzzy } else { None },
            reader,
            rank,
            count,
            collector: RankCollector::new(request.page_size + 1, None, order),
            membership,
            rank_done: false,
            count_done: false,
            matched_pages: 0,
            matched_visits: 0,
            rank_progress: SearchProgress::default(),
            count_progress: SearchProgress::default(),
            cursor: None,
            after: None,
            token: None,
            page_size: request.page_size,
            page: 1,
            returned: Vec::new(),
            page_ids: Vec::new(),
            order,
            cancel,
            regex,
            fallback,
            similar_spellings: false,
        })
    }
    pub fn step(&mut self, budget: Duration) -> Result<SearchStep> {
        let store = self.store.upgrade().filter(|s| s.is_open());
        if store.is_none() || self.cancel.check().is_err() {
            self.cancel();
            bail!("search session is closed or cancelled")
        }
        let store = store.unwrap();
        // Writes during the session don't restart it. New visits can't enter: the
        // scope pins the visit-ID prefix the session started with. Hydration reads
        // current visibility and rechecks the text of pages written since the
        // snapshot, so a revoked visit or text never reaches a result.
        // Restarting on every write instead let a steady stream of them (a backup,
        // link previews, page-text fetching) keep a search from ever finishing.

        if let Some(regex) = &mut self.regex {
            regex.step(&store, &self.cancel, budget, &self.returned)?;
            self.rank_done = regex.complete;
            self.count_done = regex.counted;
            self.matched_pages = regex.count;
            self.matched_visits = regex.visits;
            self.rank_progress = regex.progress();
            self.count_progress = regex.progress();
        } else if self.held_for_tests() {
            std::thread::sleep(budget);
        } else {
            // No indexed candidate and no newer canonical text is an exact zero. Test the
            // watermark at resolution: a write can land after the session pins this reader.
            if let Some(segments) =
                self.rank.as_mut().context("search closed")?.prove_empty_filter(budget / 4)?
                && store.read(Db::Archive, super::documents::watermark)?
                    <= self.reader.as_ref().context("search closed")?.last_applied_seq()
            {
                self.rank_done = true;
                self.count_done = true;
                for progress in [&mut self.rank_progress, &mut self.count_progress] {
                    progress.segments_completed = segments;
                    progress.segments_total = segments;
                }
            }
            let rank_started = std::time::Instant::now();
            while !self.rank_done {
                let step = self
                    .rank
                    .as_mut()
                    .context("search closed")?
                    .verifier_step(budget / 2, CANDIDATE_BATCH)?;
                self.resolve(&store, &step.hits)?;
                for vault_search::Candidate { mut hit, .. } in step.hits {
                    if self.membership.contains(hit.page_id)
                        && !already_returned(&self.returned, hit.page_id)
                    {
                        // Membership holds every in-scope visit of a resolved page, so the
                        // key is final here and the bounded collector stays exact.
                        hit.visit_ms = if self.order == SortOrder::Oldest {
                            self.membership.first(hit.page_id)
                        } else {
                            self.membership.newest(hit.page_id)
                        };
                        hit.visits = self.membership.count(hit.page_id);
                        self.collector.collect(hit);
                    }
                }
                self.rank_progress = step.progress.into();
                self.rank_done = !step.provisional;
                if rank_started.elapsed() >= budget / 2 {
                    break;
                }
            }
            let count_started = std::time::Instant::now();
            while !self.count_done {
                let step = self
                    .count
                    .as_mut()
                    .context("search closed")?
                    .verifier_step(budget / 2, CANDIDATE_BATCH)?;
                self.resolve(&store, &step.hits)?;
                for vault_search::Candidate { hit, .. } in step.hits {
                    if self.membership.contains(hit.page_id) {
                        self.matched_pages += 1;
                        self.matched_visits += self.membership.count(hit.page_id);
                    }
                }
                self.count_progress = step.progress.into();
                self.count_done = !step.provisional;
                if count_started.elapsed() >= budget / 2 {
                    break;
                }
            }
            if self.rank_done && self.count_done && self.matched_pages == 0 {
                if let Some(request) = self.fallback.take() {
                    let indexer = self.indexer.upgrade().context("search owner closed")?;
                    *self =
                        Self::start_owned(&store, &indexer, request, self.cancel.clone(), true)?;
                    self.similar_spellings = true;
                    return self.step(budget);
                }
            }
        }
        let mut hits =
            self.regex.as_ref().map_or_else(|| self.collector.hits(), |r| r.page().to_vec());
        let has_next = self.rank_done && hits.len() > self.page_size;
        hits.truncate(self.page_size);
        if self.rank_done && self.token.is_none() && !hits.is_empty() {
            self.cursor = hits.last().copied();
            let mut bytes = [0u8; 16];
            getrandom::fill(&mut bytes)?;
            self.token = Some(hex::encode(bytes));
        }
        let scope = self.scope.clone();
        let (mut items, canonical_seq) = if let Some(regex) = &self.regex {
            (regex.hydrate(&store)?, store.read(Db::Archive, super::documents::watermark)?)
        } else {
            let text = eligibility::TextCheck {
                ast: self.ast.clone(),
                fuzzy: self.fuzzy.clone(),
                indexed_seq: self.reader.as_ref().map_or(0, |reader| reader.last_applied_seq()),
            };
            let first = self.order == SortOrder::Oldest;
            store.read(Db::Archive, move |s| {
                Ok((
                    eligibility::hydrate(s, &scope, &hits, &text, first)?,
                    super::documents::watermark(s)?,
                ))
            })?
        };
        items.truncate(self.page_size);
        if self.rank_done {
            self.page_ids = items.iter().map(|item| item.page_id as u64).collect();
        }
        if let Some(scores) = &self.scores {
            for item in &mut items {
                item.reason =
                    Some(MATCH_REASONS[scores.reasons[item.page_id as usize] as usize].to_owned());
            }
        }
        let indexer =
            self.indexer.upgrade().context("search owner closed")?.state_against(canonical_seq);
        let snapshot_seq =
            self.reader.as_ref().map_or(canonical_seq, |reader| reader.last_applied_seq());
        let coverage_complete = self.reader.as_ref().is_none_or(|reader| {
            !reader.initial_build_incomplete() && snapshot_seq >= canonical_seq
        });
        Ok(SearchStep {
            page: self.page,
            items,
            provisional: !self.rank_done,
            progress: self.rank_progress.clone(),
            count: SearchCount { value: self.matched_pages, exact: self.count_done },
            visits: SearchCount { value: self.matched_visits, exact: self.count_done },
            count_progress: self.count_progress.clone(),
            cursor: if has_next && self.count_done { self.token.clone() } else { None },
            indexer,
            snapshot_seq,
            coverage_complete,
            search_notes: self.notes.clone(),
            similar_spellings: self.similar_spellings,
        })
    }
    /// Debug builds only: a typo search that took over waits, reading nothing, while E2E holds
    /// it (`Indexer::hold_similar_spellings_for_tests`).
    #[cfg(any(test, debug_assertions, feature = "test-fixtures"))]
    fn held_for_tests(&self) -> bool {
        self.similar_spellings
            && self.indexer.upgrade().is_some_and(|indexer| indexer.similar_spellings_held())
    }
    #[cfg(not(any(test, debug_assertions, feature = "test-fixtures")))]
    fn held_for_tests(&self) -> bool {
        false
    }
    fn resolve(&mut self, store: &Store, hits: &[vault_search::Candidate]) -> Result<()> {
        self.membership.ensure(
            store,
            &self.scope,
            hits,
            &self.cancel,
            &self.ast,
            self.reader.as_ref().map_or(0, |reader| reader.last_applied_seq()),
            self.fuzzy.as_ref(),
        )?;
        Ok(())
    }
    fn collect_matches(&mut self) -> Result<Vec<Hit>> {
        let store = self.store.upgrade().context("search owner closed")?;
        let mut walker = self
            .reader
            .as_ref()
            .context("regex has no lexical rank stream")?
            .start_matches(true)?;
        let mut hits = Vec::new();
        loop {
            self.cancel.check()?;
            let step = walker.verifier_step(Duration::from_millis(8), CANDIDATE_BATCH)?;
            self.resolve(&store, &step.hits)?;
            hits.extend(step.hits.into_iter().filter_map(
                |vault_search::Candidate { mut hit, .. }| {
                    if !self.membership.contains(hit.page_id) {
                        return None;
                    }
                    hit.visit_ms = self.membership.newest(hit.page_id);
                    Some(hit)
                },
            ));
            if !step.provisional {
                break;
            }
        }
        if hits.is_empty()
            && let Some(request) = self.fallback.take()
        {
            let indexer = self.indexer.upgrade().context("search owner closed")?;
            *self = Self::start_owned(&store, &indexer, request, self.cancel.clone(), true)?;
            self.similar_spellings = true;
            return self.collect_matches();
        }
        hits.sort_unstable_by(|a, b| b.cmp(a));
        Ok(hits)
    }
    fn resolve_scope<T: Send + 'static>(
        &mut self,
        state: T,
        url: impl FnMut(&mut T, eligibility::ScopeUrl) + Send + 'static,
    ) -> Result<T> {
        let store = self.store.upgrade().context("search owner closed")?;
        let (membership, state) = eligibility::load_visits(
            &store,
            self.scope.clone(),
            self.order == SortOrder::Oldest,
            self.cancel.clone(),
            state,
            url,
        )?;
        self.membership = membership;
        self.ast = vault_search::Ast::And(Vec::new());
        self.fuzzy = None;
        Ok(state)
    }
    fn install_scores(&mut self, scores: Scores) -> Result<()> {
        let scores = Arc::new(scores);
        let filter = scores.clone();
        let scorer = scores.clone();
        let reader = self.reader.as_ref().context("search owner closed")?.requery(
            vault_search::Ast::And(Vec::new()),
            vault_search::Filters {
                eligibility: Some(Arc::new(move |id| filter.contains(id))),
                score: Some(Arc::new(move |id, _| scorer.values[id as usize])),
                ..Default::default()
            },
        )?;
        self.rank = Some(reader.start_matches(true)?);
        self.count = Some(reader.start_matches(false)?);
        self.reader = Some(reader);
        self.ast = vault_search::Ast::And(Vec::new());
        self.fuzzy = None;
        self.fallback = None;

        // Fused scores are the order now, whatever the request asked for: the next page's
        // collector must rank the same way this one does, or its cursor skips pages.
        self.order = SortOrder::Relevance;
        self.collector = RankCollector::new(self.page_size + 1, None, self.order);
        self.rank_done = false;
        self.count_done = false;
        self.matched_pages = 0;
        self.matched_visits = 0;
        self.cursor = None;
        self.token = None;
        self.page = 1;
        self.returned.clear();
        self.page_ids.clear();
        self.scores = Some(scores);
        Ok(())
    }
    pub fn next_page(&mut self, cursor: &str) -> Result<()> {
        if self.token.as_deref() != Some(cursor) {
            bail!("cursor does not belong to the current search page")
        }
        for id in &self.page_ids {
            let word = *id as usize / 64;
            if self.returned.len() <= word {
                self.returned.resize(word + 1, 0);
            }
            self.returned[word] |= 1 << (*id % 64);
        }
        self.page += 1;
        self.after = self.cursor;
        if let Some(regex) = &mut self.regex {
            regex.next_page(self.cursor, &self.returned);
        } else {
            self.rank =
                Some(self.reader.as_ref().context("search session closed")?.start_matches(true)?);
            self.collector = RankCollector::new(self.page_size + 1, self.cursor, self.order);
        }
        self.rank_done = false;
        self.cursor = None;
        self.token = None;
        Ok(())
    }
    pub fn cancel(&mut self) {
        self.cancel.cancel();
        self.reader = None;
        self.rank = None;
        self.count = None;
        self.cursor = None;
        self.regex = None;
    }
}

/// The order a search lists pages in. The wire value is free text: anything it does not name
/// ranks by relevance, as it always has.
fn sort_order(sort: Option<&str>) -> SortOrder {
    match sort {
        Some("newest") => SortOrder::Newest,
        Some("oldest") => SortOrder::Oldest,
        Some("visits") => SortOrder::Visits,
        _ => SortOrder::Relevance,
    }
}

pub(super) fn already_returned(bits: &[u64], id: u64) -> bool {
    bits.get(id as usize / 64).is_some_and(|word| word & (1 << (id % 64)) != 0)
}

/// Caller-owned handle whose reader and working buffers are revoked on Vault close.
pub struct SearchSession {
    inner: Arc<Mutex<Option<RunningSession>>>,
}
#[cfg(test)]
thread_local! {
    /// Runs once between a session's two snapshots, so a test can land a backup there.
    static BETWEEN_SNAPSHOTS: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
pub(super) fn between_snapshots(hook: impl FnOnce() + 'static) {
    BETWEEN_SNAPSHOTS.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
}
#[cfg(test)]
fn run_between_snapshots() {
    if let Some(hook) = BETWEEN_SNAPSHOTS.with(|slot| slot.borrow_mut().take()) {
        hook();
    }
}

impl SearchSession {
    pub fn start(vault: &crate::Vault, request: SearchRequest) -> Result<Self> {
        Self::start_owned(vault.store(), vault.search(), request, CancelToken::new())
    }
    /// The same search, reading every candidate's visits and text from the archive: what the
    /// index's summaries, URL check and typo proof must agree with.
    #[cfg(test)]
    pub(crate) fn start_from_archive(vault: &crate::Vault, request: SearchRequest) -> Result<Self> {
        Self::start_with(vault.store(), vault.search(), request, CancelToken::new(), false)
    }
    pub(super) fn start_owned(
        store: &Arc<Store>,
        indexer: &Arc<Indexer>,
        request: SearchRequest,
        cancel: CancelToken,
    ) -> Result<Self> {
        Self::start_with(store, indexer, request, cancel, true)
    }
    fn start_with(
        store: &Arc<Store>,
        indexer: &Arc<Indexer>,
        request: SearchRequest,
        cancel: CancelToken,
        from_index: bool,
    ) -> Result<Self> {
        let running =
            RunningSession::start_owned(store, indexer, request, cancel.clone(), from_index)
                .inspect_err(|error| {
                    if error.downcast_ref::<vault_search::Error>().is_some_and(|error| {
                        matches!(error, vault_search::Error::RebuildNeeded { .. })
                    }) {
                        indexer.request_repair();
                    }
                })?;
        let inner = Arc::new(Mutex::new(Some(running)));
        indexer.track_session(Arc::downgrade(&inner), cancel)?;
        Ok(Self { inner })
    }
    pub fn step(&mut self, budget: Duration) -> Result<SearchStep> {
        let mut slot = self.inner.lock().unwrap();
        let running = slot.as_mut().context("search session closed")?;
        let result = running.step(budget);
        if result.as_ref().err().is_some_and(|error| {
            error
                .downcast_ref::<vault_search::Error>()
                .is_some_and(|error| matches!(error, vault_search::Error::RebuildNeeded { .. }))
        }) {
            if let Some(indexer) = running.indexer.upgrade() {
                indexer.request_repair();
            }
        }
        if slot.as_ref().is_some_and(|running| running.cancel.check().is_err()) {
            slot.take();
            bail!("search session closed or cancelled");
        }
        result
    }
    pub fn finish_page(&mut self) -> Result<SearchStep> {
        loop {
            let step = self.step(Duration::from_millis(8))?;
            if !step.provisional && step.count.exact {
                return Ok(step);
            }
        }
    }
    pub fn next_page(&mut self, cursor: &str) -> Result<()> {
        self.inner.lock().unwrap().as_mut().context("search session closed")?.next_page(cursor)
    }
    pub fn cancel(&mut self) {
        if let Some(mut running) = self.inner.lock().unwrap().take() {
            running.cancel();
        }
    }
    pub(crate) fn collect_matches(&mut self) -> Result<Vec<Hit>> {
        self.inner.lock().unwrap().as_mut().context("search session closed")?.collect_matches()
    }
    pub(crate) fn install_scores(&mut self, scores: Scores) -> Result<()> {
        self.inner.lock().unwrap().as_mut().context("search session closed")?.install_scores(scores)
    }
    /// Resolves the pinned same-visit scope once before semantic page selection, giving each
    /// url row with a visit in it once.
    pub(crate) fn resolve_scope<T: Send + 'static>(
        &mut self,
        state: T,
        url: impl FnMut(&mut T, eligibility::ScopeUrl) + Send + 'static,
    ) -> Result<T> {
        self.inner
            .lock()
            .unwrap()
            .as_mut()
            .context("search session closed")?
            .resolve_scope(state, url)
    }
    /// How many pages the regex scan has memory for between pages.
    #[cfg(test)]
    pub(crate) fn regex_room(&self) -> usize {
        let slot = self.inner.lock().unwrap();
        slot.as_ref().and_then(|running| running.regex.as_ref()).map_or(0, |regex| regex.room())
    }
    pub(crate) fn with_newest<T>(&self, read: impl FnOnce(&[i64]) -> T) -> Result<T> {
        let slot = self.inner.lock().unwrap();
        let running = slot.as_ref().context("search session closed")?;
        Ok(read(running.membership.newest_times()))
    }
    pub(crate) fn set_search_notes(&mut self, notes: Vec<crate::AiSearchNote>) -> Result<()> {
        self.inner.lock().unwrap().as_mut().context("search session closed")?.notes = notes;
        Ok(())
    }
    pub(crate) fn cancel_token(&self) -> Result<CancelToken> {
        Ok(self.inner.lock().unwrap().as_ref().context("search session closed")?.cancel.clone())
    }
}
pub(super) struct RetainedSession {
    pub slot: Weak<Mutex<Option<RunningSession>>>,
    pub cancel: CancelToken,
}

#[cfg(test)]
#[path = "typo_tests.rs"]
mod typo_tests;
