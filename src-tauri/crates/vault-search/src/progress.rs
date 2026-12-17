//! Responsibilities: Own a snapshot and resumable scoring/count traversal.
//! Not responsible for: Scheduling threads or presenting provisional results.
//! Failure modes: Steps skip/de-duplicate incorrectly; segment-local scores disagree;
//! deletes leak; counts use different filters; a cursor is reused in another session;
//! ongoing writes change pagination. Tested in contracts.

use crate::{
    Error, FilterPlan, Filters, Hit, Result, collector::RankCollector, error::checked,
    filter::SegmentFilter, statistics::Statistics,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tantivy::columnar::Column;
use tantivy::query::{EnableScoring, Query, Scorer, Weight};
use tantivy::{DocId, Searcher, TERMINATED};
use vault_crypto::EncryptedDirectory;

pub(crate) struct Snapshot {
    pub searcher: Searcher,
    pub _lease: Arc<()>,
    pub last_seq: u64,
    pub initial_build: bool,
    pub query: Box<dyn Query>,
    pub filters: Filters,
    pub plan: FilterPlan,
    pub directory: Option<EncryptedDirectory>,
}
/// Owns the index snapshot, query and immutable eligibility used by every page and count.
/// Drop sessions when finished (and on vault lock) to release old segments and plaintext.
#[derive(Clone)]
pub struct SearchSession {
    pub(crate) verifier_filter: Option<Arc<dyn Weight>>,
    pub(crate) proof_filter: Option<Arc<dyn Weight>>,
    pub(crate) evidence_filters: Option<Arc<[Box<dyn Weight>]>>,
    pub(crate) snapshot: Arc<Snapshot>,
}

/// A continuation belongs to one session. It is deliberately not serializable or
/// constructible: using it with another query, filters or generation returns an error.
#[derive(Clone)]
pub struct Cursor {
    snapshot: Arc<Snapshot>,
    after: Hit,
}
impl std::fmt::Debug for Cursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cursor").field("after", &self.after).finish_non_exhaustive()
    }
}

/// Documents processed are visited posting candidates, including rejected/tombstoned
/// pages. Segment completion is exact; it is not a guessed percentage or match count.
#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub documents_processed: u64,
    pub segments_completed: usize,
    pub segments_total: usize,
    /// Exact completed field/segment metadata reads, before global BM25 is available.
    pub statistics_fields_processed: usize,
    pub statistics_fields_total: usize,
}
/// Only final steps have a continuation cursor. Provisional hits may change order.
#[derive(Clone, Debug)]
pub struct PageStep {
    pub hits: Vec<Hit>,
    pub next: Option<Cursor>,
    pub provisional: bool,
    pub progress: Progress,
}
/// A page's visible visits in the walk's profile scope, as this snapshot stored them.
/// `visits == 0`: the page has visits, none of them in those profiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Summary {
    pub visits: u64,
    pub newest_visit_ms: i64,
    /// The first of them when the walk ranks oldest first; otherwise the newest.
    pub oldest_visit_ms: i64,
}

/// A posting the owner still has to resolve against its own scope.
#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    pub hit: Hit,
    /// False when the pinned verifier filter proves the page does not match.
    pub possible: bool,
    /// True when the pinned proof filter ([`SearchSession::with_proof_filter`]) holds the
    /// page: as of this snapshot it matches what the owner would otherwise check page by page.
    pub proven: bool,
    /// `None` when the walk reads no summaries ([`Filters::summary`]) or the page stored none.
    pub summary: Option<Summary>,
    /// Bit `i` set when evidence filter `i` ([`SearchSession::with_evidence_filters`]) holds
    /// the page in this snapshot. `None` when the walk has no evidence filters.
    pub evidence: Option<u64>,
}
impl Candidate {
    /// How many evidence filters one walk can answer: one bit each in [`Candidate::evidence`].
    pub const EVIDENCE_LIMIT: usize = u64::BITS as usize;
}

/// Counts are monotone lower bounds until provisional becomes false.
#[derive(Clone, Copy, Debug)]
pub struct CountStep {
    pub count: u64,
    pub provisional: bool,
    pub progress: Progress,
}

impl SearchSession {
    /// Watermark of this reader, not a later writer commit.
    pub fn last_applied_seq(&self) -> u64 {
        self.snapshot.last_seq
    }
    /// Partial first-build readers never become complete just because indexing advanced.
    pub fn initial_build_incomplete(&self) -> bool {
        self.snapshot.initial_build
    }

    /// Changes the expression while retaining the same reader generation. Optional AI
    /// can enumerate lexical ranks, then score their full union on this exact snapshot.
    pub fn requery(&self, ast: crate::Ast, filters: Filters) -> Result<Self> {
        let (_, fields) = crate::schema::schema();
        let query = ast.compile(&fields)?;
        let (query, plan) = checked(
            crate::filter::plan(&self.snapshot.searcher, &fields, &filters, query),
            self.snapshot.directory.as_ref(),
        )?;
        Ok(Self {
            verifier_filter: None,
            proof_filter: None,
            evidence_filters: None,
            snapshot: Arc::new(Snapshot {
                searcher: self.snapshot.searcher.clone(),
                _lease: self.snapshot._lease.clone(),
                last_seq: self.snapshot.last_seq,
                initial_build: self.snapshot.initial_build,
                query,
                filters,
                plan,
                directory: self.snapshot.directory.clone(),
            }),
        })
    }
    /// Attach necessary evidence from this pinned generation to the match stream. The
    /// owner can still verify a page whose canonical text changed since the snapshot.
    pub fn with_verifier_filter(mut self, filter: crate::Ast) -> Result<Self> {
        let (_, fields) = crate::schema::schema();
        let query = filter.compile(&fields)?;
        let weight = checked(
            query.weight(EnableScoring::disabled_from_searcher(&self.snapshot.searcher)),
            self.snapshot.directory.as_ref(),
        )?;
        self.verifier_filter = Some(Arc::from(weight));
        Ok(self)
    }
    /// Attach a condition from this pinned generation that, where it holds, settles what the
    /// owner would check page by page (`Candidate::proven`). Scores nothing.
    pub fn with_proof_filter(mut self, filter: crate::Ast) -> Result<Self> {
        let (_, fields) = crate::schema::schema();
        let query = filter.compile(&fields)?;
        let weight = checked(
            query.weight(EnableScoring::disabled_from_searcher(&self.snapshot.searcher)),
            self.snapshot.directory.as_ref(),
        )?;
        self.proof_filter = Some(Arc::from(weight));
        Ok(self)
    }
    /// Attach conditions from this pinned generation whose answer, page by page, the owner
    /// would otherwise work out from the page's text: each candidate carries one bit per
    /// condition ([`Candidate::evidence`]). Like the proof, they describe this snapshot only.
    /// Scores nothing. At most [`Candidate::EVIDENCE_LIMIT`].
    pub fn with_evidence_filters(mut self, filters: Vec<crate::Ast>) -> Result<Self> {
        if filters.len() > Candidate::EVIDENCE_LIMIT {
            return Err(Error::Input(format!(
                "{} evidence filters, at most {} fit a candidate",
                filters.len(),
                Candidate::EVIDENCE_LIMIT
            )));
        }
        let (_, fields) = crate::schema::schema();
        let searcher = EnableScoring::disabled_from_searcher(&self.snapshot.searcher);
        let weights = filters
            .into_iter()
            .map(|filter| {
                let query = filter.compile(&fields)?;
                checked(query.weight(searcher), self.snapshot.directory.as_ref())
            })
            .collect::<Result<Vec<_>>>()?;
        self.evidence_filters = Some(Arc::from(weights));
        Ok(self)
    }
    /// Candidate batches let the owner join canonical eligibility before collecting top-k.
    /// The batch size bounds memory, never the total number of reachable matches.
    pub fn start_matches(&self, scoring: bool) -> Result<MatchHandle> {
        let mut walker = Walker::new(self.snapshot.clone(), scoring)?;
        walker.verifier_filter = self.verifier_filter.clone();
        walker.proof_filter = self.proof_filter.clone();
        walker.evidence_filters = self.evidence_filters.clone();
        let next_probe_segment = walker.verifier_filter.as_ref().map(|_| 0);
        Ok(MatchHandle { walker, next_probe_segment })
    }
    /// Makes the selected execution plan available for profiling.
    pub fn plan(&self) -> FilterPlan {
        self.snapshot.plan
    }
    /// Completes a page without a time slice; memory is O(limit), independent of depth.
    pub fn page(&self, limit: usize, after: Option<&Cursor>) -> Result<PageStep> {
        self.start_page(limit, after)?.step(Duration::MAX)
    }
    /// Counts independently, without allocating a ranking heap or calculating scores.
    pub fn count(&self) -> Result<u64> {
        Ok(self.start_count()?.step(Duration::MAX)?.count)
    }
    /// Starts a page that a blocking worker can advance between UI progress updates.
    pub fn start_page(&self, limit: usize, after: Option<&Cursor>) -> Result<PageHandle> {
        if limit == 0 {
            return Err(Error::Input("page size must be positive".into()));
        }
        if after.is_some_and(|c| !Arc::ptr_eq(&c.snapshot, &self.snapshot)) {
            return Err(Error::Input("cursor belongs to a different search session".into()));
        }
        Ok(PageHandle {
            walker: Walker::new(self.snapshot.clone(), true)?,
            collector: RankCollector::new(
                limit,
                after.map(|c| c.after),
                self.snapshot.filters.order,
            ),
        })
    }
    /// Starts independent counting so ranking never waits for a total.
    pub fn start_count(&self) -> Result<CountHandle> {
        Ok(CountHandle { walker: Walker::new(self.snapshot.clone(), false)?, count: 0 })
    }
}
/// A bounded, resumable posting walk with the same scores as a ranked page.
pub struct MatchHandle {
    walker: Walker,
    next_probe_segment: Option<usize>,
}
pub struct MatchStep<T = Hit> {
    pub hits: Vec<T>,
    pub provisional: bool,
    pub progress: Progress,
}
impl MatchHandle {
    pub fn step(&mut self, budget: Duration, batch_size: usize) -> Result<MatchStep> {
        self.collect_step(budget, batch_size, |candidate| candidate.hit)
    }

    /// Keep each hit's pinned verifier evidence and stored summary with its score. Both
    /// describe the snapshot: the owner still checks a page that changed after it.
    pub fn verifier_step(
        &mut self,
        budget: Duration,
        batch_size: usize,
    ) -> Result<MatchStep<Candidate>> {
        self.collect_step(budget, batch_size, |candidate| candidate)
    }

    fn collect_step<T>(
        &mut self,
        budget: Duration,
        batch_size: usize,
        mut entry: impl FnMut(Candidate) -> T,
    ) -> Result<MatchStep<T>> {
        if batch_size == 0 {
            return Err(Error::Input("match batch size must be positive".into()));
        }
        let mut hits = Vec::with_capacity(batch_size.min(1024));
        self.walker.walk(budget, batch_size, |candidate| hits.push(entry(candidate)))?;
        Ok(MatchStep { hits, provisional: !self.walker.done(), progress: self.walker.progress() })
    }

    /// Returns the segment count once if the pinned verifier filter has no postings.
    /// Any posting ends the probe conservatively. A budget yield resumes it on the next step.
    pub fn prove_empty_filter(&mut self, budget: Duration) -> Result<Option<usize>> {
        let Some(mut next) = self.next_probe_segment.take() else { return Ok(None) };
        let snapshot = &self.walker.snapshot;
        let weight = self.walker.verifier_filter.as_ref().expect("probe requires a filter");
        let segments = snapshot.searcher.segment_readers();
        let started = Instant::now();
        while next < segments.len() {
            let scorer = checked(weight.scorer(&segments[next], 1.0), snapshot.directory.as_ref())?;
            if scorer.doc() != TERMINATED {
                return Ok(None);
            }
            next += 1;
            if next < segments.len() && started.elapsed() >= budget {
                self.next_probe_segment = Some(next);
                return Ok(None);
            }
        }
        Ok(Some(segments.len()))
    }
}
/// Resumable global top-k; no index-sized match list and no increasing offset heap.
pub struct PageHandle {
    walker: Walker,
    collector: RankCollector,
}
impl PageHandle {
    /// Cooperative budget checked every 256 candidates and at segment boundaries.
    /// Segment/scorer initialization and a caller predicate cannot be preempted.
    pub fn step(&mut self, budget: Duration) -> Result<PageStep> {
        self.walker.step(budget, |hit| self.collector.collect(hit))?;
        let hits = self.collector.hits();
        let provisional = !self.walker.done();
        let next = if provisional {
            None
        } else {
            hits.last().map(|&after| Cursor { snapshot: self.walker.snapshot.clone(), after })
        };
        Ok(PageStep { hits, next, provisional, progress: self.walker.progress() })
    }
}
/// Resumable exact counting under the same snapshot and filters as ranking.
pub struct CountHandle {
    walker: Walker,
    count: u64,
}
impl CountHandle {
    /// Advances a monotone count under the same cooperative budget as ranking.
    pub fn step(&mut self, budget: Duration) -> Result<CountStep> {
        self.step_with(budget, |_| {})
    }
    /// Visit each newly counted page once, so callers can aggregate canonical measures
    /// without a second match walk or retaining a complete result set.
    pub fn step_with(&mut self, budget: Duration, mut visit: impl FnMut(u64)) -> Result<CountStep> {
        self.walker.step(budget, |hit| {
            self.count += 1;
            visit(hit.page_id);
        })?;
        Ok(CountStep {
            count: self.count,
            provisional: !self.walker.done(),
            progress: self.walker.progress(),
        })
    }
}

struct ActiveSegment {
    verifier: Option<Box<dyn Scorer>>,
    prover: Option<Box<dyn Scorer>>,
    witnesses: Option<Vec<Box<dyn Scorer>>>,
    scorer: Box<dyn Scorer>,
    ids: Column<u64>,
    newest: Option<Column<i64>>,
    /// Per-profile visits and newest-visit distances, when the walk reads summaries, and the
    /// oldest-visit distances when it ranks oldest first or counts a date range: reading them
    /// for every candidate of another search cost a common word at 14.4M visits a fifth of its
    /// time.
    summary: Option<(Column<u64>, Column<u64>, Option<Column<u64>>)>,
    filter: SegmentFilter,
}
impl ActiveSegment {
    fn summary(
        &self,
        doc: DocId,
        scope: &crate::ProfileScope,
        range: Option<(i64, i64)>,
    ) -> Option<Summary> {
        let (visits_column, newest_column, oldest_column) = self.summary.as_ref()?;
        let page_newest = self.newest.as_ref()?.first(doc)?;
        let mut stored = false;
        let mut visits = 0;
        for (profile, count) in visits_column.values_for_doc(doc).map(crate::schema::unpack) {
            stored = true;
            if scope.contains(profile) {
                visits += count;
            }
        }
        if !stored {
            return None;
        }
        if visits == 0 {
            return Some(Summary { visits, newest_visit_ms: 0, oldest_visit_ms: 0 });
        }
        let lags = |column: &Column<u64>| -> Vec<u64> {
            column
                .values_for_doc(doc)
                .map(crate::schema::unpack)
                .filter(|(profile, _)| scope.contains(*profile))
                .map(|(_, lag)| lag)
                .collect()
        };
        if let Some((start, end)) = range {
            return self.in_range(doc, scope, page_newest, (start, end));
        }
        let newest = page_newest - lags(newest_column).into_iter().min()? as i64;
        let oldest = match oldest_column {
            Some(column) => page_newest - lags(column).into_iter().max()? as i64,
            None => newest,
        };
        Some(Summary { visits, newest_visit_ms: newest, oldest_visit_ms: oldest })
    }
    /// The scope's visits inside `range`, from each profile's count, newest and first visit.
    /// None when some profile has visits on both sides of an end.
    fn in_range(
        &self,
        doc: DocId,
        scope: &crate::ProfileScope,
        page_newest: i64,
        (start, end): (i64, i64),
    ) -> Option<Summary> {
        let (visits_column, newest_column, oldest_column) = self.summary.as_ref()?;
        let oldest_column = oldest_column.as_ref()?;
        let by_profile = |column: &Column<u64>| -> Vec<(u64, u64)> {
            let mut values: Vec<_> = column
                .values_for_doc(doc)
                .map(crate::schema::unpack)
                .filter(|(profile, _)| scope.contains(*profile))
                .collect();
            values.sort_unstable();
            values
        };
        let (counts, newest, first) =
            (by_profile(visits_column), by_profile(newest_column), by_profile(oldest_column));
        if counts.len() != newest.len() || counts.len() != first.len() {
            return None;
        }
        let mut summary = Summary { visits: 0, newest_visit_ms: 0, oldest_visit_ms: 0 };
        for ((profile, count), ((p2, newest_lag), (p3, first_lag))) in
            counts.into_iter().zip(newest.into_iter().zip(first))
        {
            if profile != p2 || profile != p3 {
                return None;
            }
            let (newest, first) = (page_newest - newest_lag as i64, page_newest - first_lag as i64);
            if newest < start || first > end {
                continue;
            }
            if first < start || newest > end {
                return None;
            }
            summary.newest_visit_ms =
                if summary.visits == 0 { newest } else { summary.newest_visit_ms.max(newest) };
            summary.oldest_visit_ms =
                if summary.visits == 0 { first } else { summary.oldest_visit_ms.min(first) };
            summary.visits += count;
        }
        Some(summary)
    }
}
struct Walker {
    verifier_filter: Option<Arc<dyn Weight>>,
    proof_filter: Option<Arc<dyn Weight>>,
    evidence_filters: Option<Arc<[Box<dyn Weight>]>>,
    snapshot: Arc<Snapshot>,
    weight: Option<Box<dyn Weight>>,
    statistics: Statistics,
    scoring: bool,
    segment: usize,
    active: Option<ActiveSegment>,
    processed: u64,
}
impl Walker {
    fn new(snapshot: Arc<Snapshot>, scoring: bool) -> Result<Self> {
        let statistics = Statistics::new(
            &*snapshot.query,
            &snapshot.searcher,
            scoring && snapshot.filters.order == crate::SortOrder::Relevance,
        );
        Ok(Self {
            snapshot,
            weight: None,
            verifier_filter: None,
            proof_filter: None,
            evidence_filters: None,
            statistics,
            scoring,
            segment: 0,
            active: None,
            processed: 0,
        })
    }
    fn done(&self) -> bool {
        self.segment == self.snapshot.searcher.segment_readers().len()
    }
    fn progress(&self) -> Progress {
        Progress {
            documents_processed: self.processed,
            segments_completed: self.segment,
            segments_total: self.snapshot.searcher.segment_readers().len(),
            statistics_fields_processed: self.statistics.processed,
            statistics_fields_total: self.statistics.total,
        }
    }
    fn step(&mut self, budget: Duration, mut collect: impl FnMut(Hit)) -> Result<()> {
        self.walk(budget, usize::MAX, |candidate| collect(candidate.hit))
    }
    fn walk(
        &mut self,
        budget: Duration,
        batch_size: usize,
        mut collect: impl FnMut(Candidate),
    ) -> Result<()> {
        let mut collected = 0usize;
        let started = Instant::now();
        let mut chunk = 0;
        while !self.statistics.complete() {
            checked(
                self.statistics.advance(&self.snapshot.searcher),
                self.snapshot.directory.as_ref(),
            )?;
            if started.elapsed() >= budget {
                return Ok(());
            }
        }
        if self.weight.is_none() {
            let enabled =
                if self.scoring && self.snapshot.filters.order == crate::SortOrder::Relevance {
                    EnableScoring::enabled_from_statistics_provider(
                        &self.statistics,
                        &self.snapshot.searcher,
                    )
                } else {
                    EnableScoring::disabled_from_searcher(&self.snapshot.searcher)
                };
            self.weight = Some(checked(
                self.snapshot.query.weight(enabled),
                self.snapshot.directory.as_ref(),
            )?);
        }
        while !self.done() {
            let segment = &self.snapshot.searcher.segment_readers()[self.segment];
            if self.active.is_none() {
                let active = (|| -> tantivy::Result<_> {
                    Ok(ActiveSegment {
                        prover: self
                            .proof_filter
                            .as_ref()
                            .map(|weight| weight.scorer(segment, 1.0))
                            .transpose()?,
                        verifier: self
                            .verifier_filter
                            .as_ref()
                            .map(|weight| weight.scorer(segment, 1.0))
                            .transpose()?,
                        witnesses: self
                            .evidence_filters
                            .as_ref()
                            .map(|weights| {
                                weights.iter().map(|weight| weight.scorer(segment, 1.0)).collect()
                            })
                            .transpose()?,
                        scorer: self
                            .weight
                            .as_ref()
                            .expect("statistics prepared the weight")
                            .scorer(segment, 1.0)?,
                        ids: segment.fast_fields().u64("page_id")?,
                        newest: if self.scoring
                            || self.snapshot.filters.summary.is_some()
                            || self.snapshot.filters.newer_than.is_some()
                        {
                            Some(segment.fast_fields().i64("newest_visit_ms")?)
                        } else {
                            None
                        },
                        summary: if self.snapshot.filters.summary.is_some() {
                            Some((
                                segment.fast_fields().u64("profile_visits")?,
                                segment.fast_fields().u64("profile_newest")?,
                                (self.snapshot.filters.order == crate::SortOrder::Oldest
                                    || self.snapshot.filters.range.is_some())
                                .then(|| segment.fast_fields().u64("profile_oldest"))
                                .transpose()?,
                            ))
                        } else {
                            None
                        },
                        filter: SegmentFilter::open(
                            segment,
                            &self.snapshot.filters,
                            self.snapshot.plan,
                        )?,
                    })
                })();
                self.active = Some(checked(active, self.snapshot.directory.as_ref())?);
            }
            let active = self.active.as_mut().unwrap();
            while active.scorer.doc() != TERMINATED {
                let doc = active.scorer.doc();
                self.processed += 1;
                chunk += 1;
                if segment.alive_bitset().is_none_or(|alive| alive.is_alive(doc))
                    && active.filter.accepts(doc)
                    && self.snapshot.filters.newer_than.is_none_or(|time| {
                        active.newest.as_ref().and_then(|c| c.first(doc)).is_none_or(|n| n >= time)
                    })
                {
                    let page_id =
                        active.ids.first(doc).expect("page_id is required by the schema writer");
                    if self
                        .snapshot
                        .filters
                        .eligibility
                        .as_ref()
                        .is_none_or(|accept| accept(page_id))
                    {
                        collected += 1;
                        let possible = active.verifier.as_mut().is_none_or(|filter| {
                            if filter.doc() < doc {
                                filter.seek(doc);
                            }
                            filter.doc() == doc
                        });
                        let hit = Hit {
                            page_id,
                            visit_ms: self.snapshot.filters.newest_visit.as_ref().map_or_else(
                                || active.newest.as_ref().and_then(|c| c.first(doc)).unwrap_or(0),
                                |newest| newest(page_id),
                            ),
                            score: if self.scoring
                                && self.snapshot.filters.order == crate::SortOrder::Relevance
                            {
                                let score = active.scorer.score();
                                self.snapshot
                                    .filters
                                    .score
                                    .as_ref()
                                    .map_or(score, |adjust| adjust(page_id, score))
                            } else {
                                0.0
                            },
                            visits: self
                                .snapshot
                                .filters
                                .visit_count
                                .as_ref()
                                .map_or(0, |count| count(page_id)),
                        };
                        let summary = self.snapshot.filters.summary.as_ref().and_then(|scope| {
                            active.summary(doc, scope, self.snapshot.filters.range)
                        });
                        let proven = active.prover.as_mut().is_some_and(|filter| {
                            if filter.doc() < doc {
                                filter.seek(doc);
                            }
                            filter.doc() == doc
                        });
                        let evidence = active.witnesses.as_mut().map(|witnesses| {
                            witnesses.iter_mut().enumerate().fold(0u64, |bits, (at, filter)| {
                                if filter.doc() < doc {
                                    filter.seek(doc);
                                }
                                if filter.doc() == doc { bits | 1 << at } else { bits }
                            })
                        });
                        collect(Candidate { hit, possible, proven, summary, evidence });
                    }
                }
                active.scorer.advance();
                if collected == batch_size {
                    return Ok(());
                }
                if chunk == 256 {
                    chunk = 0;
                    if started.elapsed() >= budget {
                        return Ok(());
                    }
                }
            }
            self.active = None;
            self.segment += 1;
            if started.elapsed() >= budget {
                return Ok(());
            }
        }
        Ok(())
    }
}
