//! Responsibilities: prove ranking, complete pagination, filtering, counting and progress.
//! Not responsible for: canonical visit SQL or the application's presentation.
//! Failure modes: score ties lose older pages; deep paging repeats/skips;
//! filters change scores or disagree with counts; tombstones leak; new commits/merges
//! change an existing session; progressive traversal loses its place within a segment;
//! the most-visited order lets scores leak in or loses pages that tie on count and time.
mod support;
use std::sync::Arc;
use std::time::Duration;
use support::*;
use tantivy::query::{BooleanQuery, BoostQuery, Query, TermQuery};
use tantivy::schema::IndexRecordOption;
use tantivy::{Term, collector::TopDocs};
use vault_search::*;

fn corpus() -> Vec<PageDocument> {
    (1..=1703)
        .map(|i| {
            let mut p = page(
                i,
                if i % 11 == 0 {
                    "different"
                } else if i % 5 == 0 {
                    "needle needle archive"
                } else {
                    "needle archive"
                },
            );
            if i % 13 == 0 {
                p.text[TextField::Notes as usize] = "needle".into();
            }
            p
        })
        .collect()
}

fn brute(
    path: &std::path::Path,
    docs: &[PageDocument],
    accept: impl Fn(&PageDocument) -> bool,
) -> Vec<Hit> {
    let index = raw(path);
    let reader = index.reader().unwrap();
    let searcher = reader.searcher();
    // The weights come from the index itself: the brute force checks ranking and paging, not
    // which weight each field has.
    let queries: Vec<Box<dyn Query>> = TextField::NAMES
        .into_iter()
        .zip(TextField::WEIGHTS)
        .map(|(name, boost)| {
            Box::new(BoostQuery::new(
                Box::new(TermQuery::new(
                    Term::from_field_text(index.schema().get_field(name).unwrap(), "=rneedle"),
                    IndexRecordOption::WithFreqsAndPositions,
                )),
                boost,
            )) as Box<dyn Query>
        })
        .collect();
    let query = BooleanQuery::union(queries);
    let mut out: Vec<_> = searcher
        .search(&query, &TopDocs::with_limit(docs.len()).order_by_score())
        .unwrap()
        .into_iter()
        .filter_map(|(score, address)| {
            let seg = searcher.segment_reader(address.segment_ord);
            let id = seg.fast_fields().u64("page_id").unwrap().first(address.doc_id).unwrap();
            let doc = docs.iter().find(|p| p.page_id == id).unwrap();
            accept(doc).then_some(Hit {
                page_id: id,
                visit_ms: doc.newest_visit_ms,
                score,
                visits: 0,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(b.visit_ms.cmp(&a.visit_ms))
            .then(b.page_id.cmp(&a.page_id))
    });
    out
}

#[test]
fn ranking_and_every_page_equal_a_brute_force_sort() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = corpus();
    let index = create(tmp.path(), docs.clone());
    let expected = brute(tmp.path(), &docs, |_| true);
    let search = session(&index, term("needle"));
    let mut cursor = None;
    let mut all = Vec::new();
    loop {
        let result = search.page(37, cursor.as_ref()).unwrap();
        if result.hits.is_empty() {
            break;
        }
        all.extend(result.hits);
        cursor = result.next;
    }
    assert_eq!(all, expected);
    assert_eq!(search.count().unwrap(), expected.len() as u64);
    assert!(search.page(0, None).is_err());
    let foreign = session(&index, term("archive"));
    assert!(foreign.page(10, cursor.as_ref()).is_err());
}

/// Ways the most-visited order can fail: pages with equal counts drop out or come in no fixed
/// order (ties go newest visit first, then page ID); a cursor that equals the next page's key
/// repeats or skips it; BM25 scores leak into the order; filters disagree with the count; a
/// step before the walk ends hands out a cursor.
#[test]
fn most_visited_ranks_caller_counts_with_time_and_page_ties_on_every_page() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = corpus();
    let index = create(tmp.path(), docs.clone());
    // Four counts and seven times (`newest_visit_ms` is id % 7), so most pages tie on both
    // and only the page ID separates them. The corpus's scores differ and must not matter.
    let visits = |id: u64| id % 4;
    for (domain, profile, eligible) in [(None, None, false), (Some("other.test"), Some(1), true)] {
        let filters = Filters {
            order: SortOrder::Visits,
            domain: domain.map(str::to_owned),
            profile_id: profile,
            visit_count: Some(Arc::new(visits)),
            eligibility: eligible
                .then(|| Arc::new(|id: u64| id % 5 != 1) as Arc<dyn Fn(u64) -> bool + Send + Sync>),
            ..Filters::default()
        };
        let mut expected: Vec<_> = brute(tmp.path(), &docs, |p| {
            domain.is_none_or(|d| p.domain == d)
                && profile.is_none_or(|id| p.profiles.iter().any(|q| q.profile_id == id))
                && (!eligible || p.page_id % 5 != 1)
        })
        .into_iter()
        .map(|hit| Hit { score: 0.0, visits: visits(hit.page_id), ..hit })
        .collect();
        expected.sort_by(|a, b| {
            b.visits
                .cmp(&a.visits)
                .then(b.visit_ms.cmp(&a.visit_ms))
                .then(b.page_id.cmp(&a.page_id))
        });
        assert!(expected.len() > 100, "the case must hold many ties");
        let search = index.search(term("needle"), filters).unwrap();
        for size in [1, 37, 4096] {
            let mut all = Vec::new();
            let mut cursor = None;
            loop {
                let page = search.page(size, cursor.as_ref()).unwrap();
                if page.hits.is_empty() {
                    break;
                }
                all.extend(page.hits);
                cursor = page.next;
            }
            assert_eq!(all, expected, "page size {size}");
        }
        assert_eq!(search.count().unwrap(), expected.len() as u64);
        let mut ranking = search.start_page(37, None).unwrap();
        loop {
            let step = ranking.step(Duration::ZERO).unwrap();
            if step.provisional {
                assert!(step.next.is_none(), "a partial walk has no cursor");
                continue;
            }
            assert_eq!(step.hits, expected[..37]);
            assert!(step.next.is_some());
            break;
        }
    }
}

#[test]
fn pushed_and_collector_filters_and_same_visit_eligibility_match_brute_force() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = corpus();
    let index = create(tmp.path(), docs.clone());
    for (domain, profile) in [
        (None, None),
        (Some("other.test"), None),
        (Some("docs.test"), Some(9)),
        (None, Some(1)),
        (None, Some(999)),
        (Some("absent"), None),
    ] {
        let filters = Filters {
            domain: domain.map(str::to_owned),
            profile_id: profile,
            eligibility: Some(Arc::new(|id| id % 50 == 0)),
            ..Filters::default()
        };
        let expected = brute(tmp.path(), &docs, |p| {
            domain.is_none_or(|d| p.domain == d)
                && profile.is_none_or(|id| p.profiles.iter().any(|q| q.profile_id == id))
                && p.page_id % 50 == 0
        });
        let search = index.search(term("needle"), filters).unwrap();
        assert_eq!(search.page(100, None).unwrap().hits, expected);
        assert_eq!(search.count().unwrap(), expected.len() as u64);
    }
    assert!(
        index
            .search(
                term("needle"),
                Filters { domain: Some("other.test".into()), ..Filters::default() }
            )
            .unwrap()
            .plan()
            .domain_pushed
    );
    assert!(
        !index
            .search(
                term("needle"),
                Filters { domain: Some("docs.test".into()), ..Filters::default() }
            )
            .unwrap()
            .plan()
            .domain_pushed
    );
}

/// What a walk reads back as a page's visits must be what the owner stored for the profiles it
/// asked about. Ways it goes wrong: visits of other profiles are added in; the page's newest
/// visit stands in for a profile's older one; another profile's first visit, or the newest,
/// stands in for the scope's first; a page with visits elsewhere reads as unknown instead of
/// none; a page whose numbers did not fit reads as a guess instead of unknown.
#[test]
fn summaries_read_back_what_each_profile_stored() {
    let tmp = tempfile::tempdir().unwrap();
    let mut docs = corpus();
    // Newest visits 40 years apart do not fit; neither does a first visit 40 years before the
    // newest, nor a profile ID past 2^24.
    let decades = 40 * 365 * 86_400_000;
    docs[0].profiles[0].newest_visit_ms -= decades;
    docs[0].profiles[0].oldest_visit_ms -= decades;
    let newest = docs[0].newest_visit_ms;
    let visit = |profile_id, at| ProfileVisits {
        profile_id,
        visits: 1,
        newest_visit_ms: at,
        oldest_visit_ms: at,
    };
    docs[0].profiles.push(visit(7, newest));
    docs[2].profiles.push(visit(1 << 24, 0));
    docs[4].profiles[0].oldest_visit_ms -= decades;
    let unfit = [docs[0].page_id, docs[2].page_id, docs[4].page_id];
    let index = create(tmp.path(), docs.clone());
    let scopes = [
        ProfileScope::All,
        ProfileScope::Only(Arc::from([1u64])),
        ProfileScope::Only(Arc::from([9u64])),
        ProfileScope::Only(Arc::from([1u64, 9])),
        ProfileScope::Only(Arc::from([4u64])),
    ];
    let orders = [SortOrder::Relevance, SortOrder::Oldest];
    for (scope, order) in scopes.iter().flat_map(|scope| orders.map(|order| (scope.clone(), order)))
    {
        let filters = Filters { summary: Some(scope.clone()), order, ..Filters::default() };
        let mut walk = index.search(term("needle"), filters).unwrap().start_matches(false).unwrap();
        let step = walk.verifier_step(Duration::MAX, usize::MAX).unwrap();
        assert!(!step.provisional);
        assert!(!step.hits.is_empty());
        for candidate in step.hits {
            let page = docs.iter().find(|p| p.page_id == candidate.hit.page_id).unwrap();
            let expected = (!unfit.contains(&page.page_id)).then(|| {
                let mine = page.profiles.iter().filter(|p| match &scope {
                    ProfileScope::All => true,
                    ProfileScope::Only(ids) => ids.contains(&p.profile_id),
                });
                let visits = mine.clone().map(|p| p.visits).sum();
                let (newest, oldest) = if visits == 0 {
                    (0, 0)
                } else {
                    (
                        mine.clone().map(|p| p.newest_visit_ms).max().unwrap(),
                        mine.map(|p| p.oldest_visit_ms).min().unwrap(),
                    )
                };
                // Only oldest first reads the first visits.
                let oldest = if order == SortOrder::Oldest { oldest } else { newest };
                Summary { visits, newest_visit_ms: newest, oldest_visit_ms: oldest }
            });
            assert_eq!(candidate.summary, expected, "page {} in {scope:?} {order:?}", page.page_id);
        }
    }
    let plain = index.search(term("needle"), Filters::default()).unwrap();
    let step =
        plain.start_matches(false).unwrap().verifier_step(Duration::MAX, usize::MAX).unwrap();
    assert!(step.hits.iter().all(|candidate| candidate.summary.is_none()));
}

#[test]
fn progressive_steps_equal_one_shot_across_segments_and_tombstones() {
    let tmp = tempfile::tempdir().unwrap();
    let index = create(tmp.path(), corpus());
    index
        .apply(Batch {
            last_seq: 2,
            upserts: (2000..2300).map(|i| page(i, "needle")).collect(),
            deletes: (1..40).collect(),
        })
        .unwrap();
    let search = session(&index, term("needle"));
    let expected = search.page(73, None).unwrap();
    let count = search.count().unwrap();
    let mut ranking = search.start_page(73, None).unwrap();
    let mut counting = search.start_count().unwrap();
    let mut previous = 0;
    let mut steps = 0;
    loop {
        let step = ranking.step(Duration::ZERO).unwrap();
        steps += 1;
        assert!(step.progress.documents_processed >= previous);
        previous = step.progress.documents_processed;
        if !step.provisional {
            assert_eq!(step.hits, expected.hits);
            break;
        }
    }
    assert!(steps > 2);
    let mut previous = 0;
    loop {
        let step = counting.step(Duration::ZERO).unwrap();
        assert!(step.count >= previous);
        previous = step.count;
        if !step.provisional {
            assert_eq!(step.count, count);
            break;
        }
    }
    assert_eq!(ranking.step(Duration::ZERO).unwrap().hits, expected.hits);
    let next = search.page(73, expected.next.as_ref()).unwrap();
    let mut progressive_next = search.start_page(73, expected.next.as_ref()).unwrap();
    assert_eq!(progressive_next.step(Duration::MAX).unwrap().hits, next.hits);
}

#[test]
fn pagination_and_count_keep_their_snapshot_during_writes_and_rebuild() {
    let tmp = tempfile::tempdir().unwrap();
    let index = create(tmp.path(), corpus());
    let search = session(&index, term("needle"));
    let all = search.page(5000, None).unwrap().hits;
    let first = search.page(30, None).unwrap();
    index
        .apply(Batch {
            last_seq: 2,
            upserts: vec![page(5000, "needle")],
            deletes: (1..1704).collect(),
        })
        .unwrap();
    index.rebuild((6000..6009).map(|i| Ok(page(i, "replacement"))), 3, |_| {}, || false).unwrap();
    let mut got = first.hits;
    let mut cursor = first.next;
    loop {
        let page = search.page(30, cursor.as_ref()).unwrap();
        if page.hits.is_empty() {
            break;
        }
        got.extend(page.hits);
        cursor = page.next;
    }
    assert_eq!(got, all);
    assert_eq!(search.count().unwrap(), all.len() as u64);
    assert_eq!(session(&index, term("replacement")).count().unwrap(), 9);
}

#[test]
fn pagination_crosses_the_old_25000_page_window_without_losing_ties() {
    let tmp = tempfile::tempdir().unwrap();
    let index = create(tmp.path(), (0..30_017).map(|id| page(id, "needle")).collect());
    let search = session(&index, term("needle"));
    let mut expected: Vec<_> = (0..30_017).collect();
    expected.sort_unstable_by(|a, b| (b % 7).cmp(&(a % 7)).then(b.cmp(a)));
    let mut actual = vec![];
    let mut cursor = None;
    loop {
        let step = search.page(4096, cursor.as_ref()).unwrap();
        if step.hits.is_empty() {
            break;
        }
        actual.extend(step.hits.into_iter().map(|hit| hit.page_id));
        cursor = step.next;
    }
    assert_eq!(actual, expected);
    assert_eq!(search.count().unwrap(), 30_017);
}

#[test]
fn cold_bm25_metadata_yields_before_ranking_and_handles_do_no_io() {
    let tmp = tempfile::tempdir().unwrap();
    drop(create(tmp.path(), corpus()));
    let index = SearchIndex::open(tmp.path(), Some(&key()), config()).unwrap();
    let search = session(&index, term("needle"));
    let before = index.cache_stats().unwrap().misses;
    let mut handle = search.start_page(37, None).unwrap();
    assert_eq!(
        index.cache_stats().unwrap().misses,
        before,
        "creating a handle must not read statistics"
    );
    let first = handle.step(Duration::ZERO).unwrap();
    assert!(first.provisional);
    assert_eq!(first.progress.statistics_fields_processed, 1);
    assert!(first.progress.statistics_fields_total >= 10);
    assert_eq!(first.progress.documents_processed, 0);
    let mut previous = 1;
    loop {
        let step = handle.step(Duration::ZERO).unwrap();
        assert!(step.progress.statistics_fields_processed >= previous);
        previous = step.progress.statistics_fields_processed;
        if !step.provisional {
            assert_eq!(
                step.progress.statistics_fields_processed,
                step.progress.statistics_fields_total
            );
            assert_eq!(step.hits, brute(tmp.path(), &corpus(), |_| true)[..37]);
            break;
        }
    }
}
