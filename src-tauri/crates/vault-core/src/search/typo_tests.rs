//! Compare against the original scored posting walk on the same pinned generation.
//!
//! The index also answers each exact part of a typo search for a page unchanged since it was
//! pinned (`FuzzyQuery::evidence`), so the page's own text is read only for the misspelled
//! words, from the fields a misspelling is looked for in. Failure modes this guards: an exact
//! word found only in a field the typo check doesn't read (tags, notes, the raw URL) stops
//! counting; one part's answer is taken for another's (the numbering of the parts differs
//! between the index and the check); a page changed after the pin is answered from the pin;
//! a query with more exact parts than the index can answer at once loses some of them; a
//! reader without the answers (a requery) is taken to have answered every part with no.
use super::*;
use crate::search::fixture::{Archive, CHROME};

fn corpus() -> Archive {
    let a = Archive::new();
    for (n, title) in [
        "xxgithubyy",
        "git hûb",
        "zzgíthub",
        "b123",
        "abcd abcde abcdef",
        "abcdefghi abcdefghij abcdefghijklmnop abcdefghijklmnopq",
        "axcd axcde abxdxf abxdxfghi abxdxfghxj",
        "gíthub webassembly",
        "déjàvu",
        "pull request",
        "搜尋 设计",
        "before shelf",
    ]
    .into_iter()
    .chain(std::iter::repeat_n("unrelated", 40))
    .enumerate()
    {
        let id = n as i64 + 1;
        a.url(id, CHROME, &format!("https://zz.test/p/{id}"), title, &[id, 100 + id % 3]);
    }
    a.index();
    a
}

fn start(a: &Archive, q: &str, full_walk: bool, sort: &str) -> SearchSession {
    let s = SearchSession::start(
        &a.vault,
        SearchRequest {
            fuzzy: true,
            query: q.into(),
            page_size: 2,
            sort: Some(sort.into()),
            ..Default::default()
        },
    )
    .unwrap();
    if full_walk {
        let mut state = s.inner.lock().unwrap();
        let r = state.as_mut().unwrap();
        // Requery the same snapshot with the legacy scoring AST alone. Membership,
        // hydration, both walkers and every subsequent page use their normal entry points.
        let reader = r
            .reader
            .as_ref()
            .unwrap()
            .requery(r.ast.clone(), vault_search::Filters { order: r.order, ..Default::default() })
            .unwrap();
        r.rank = Some(reader.start_matches(true).unwrap());
        r.count = Some(reader.start_matches(false).unwrap());
        r.reader = Some(reader);
    }
    s
}

#[derive(Debug, PartialEq)]
struct Page {
    count: u64,
    visits: u64,
    hits: Vec<(i64, i64, u32)>,
}
fn finish(mut s: SearchSession) -> Vec<Page> {
    let mut pages = vec![];
    loop {
        let page = s.finish_page().unwrap();
        assert!(page.count.exact && page.visits.exact);
        pages.push(Page {
            count: page.count.value,
            visits: page.visits.value,
            hits: page
                .items
                .into_iter()
                .map(|r| (r.page_id, r.visit.id, r.score.to_bits()))
                .collect(),
        });
        let Some(cursor) = page.cursor else { break };
        s.next_page(&cursor).unwrap();
    }
    pages
}
#[test]
fn ordered_typo_pages_equal_the_scored_walk() {
    let a = corpus();
    for q in [
        "githb",
        "dejxvu",
        "abx",
        "abxd",
        "abxde",
        "abxdxf",
        "abxdxfghi",
        "abxdxfghxj",
        "abxdxfghijklmnxp",
        "abxdxfghxjklmnxpq",
        "githb webassembxy",
        "githb OR \"pull request\"",
        "a123",
        "搜尋",
        "qzxv",
    ] {
        for sort in ["relevance", "newest", "oldest", "visits"] {
            assert_eq!(
                finish(start(&a, q, false, sort)),
                finish(start(&a, q, true, sort)),
                "{q} {sort}"
            );
        }
    }
}

#[test]
fn a_write_after_pinning_can_change_an_old_walk_candidate() {
    let a = corpus();
    let filtered = start(&a, "githb", false, "relevance");
    let walk = start(&a, "githb", true, "relevance");
    a.vault
        .store()
        .write(Db::Archive, vault_store::Priority::Interactive, |s| {
            for (id, title) in [(1, "withdrawn"), (12, "xxgíthubyy")] {
                s.execute("UPDATE urls SET title=?2 WHERE id=?1", vault_store::params![id, title])?;
                crate::archive::search_documents::text_changed(s, id)?;
            }
            Ok(())
        })
        .unwrap();
    a.vault.search().cycle().unwrap(); // Prune the events before either reader advances.
    let actual = finish(filtered);
    assert!(actual.iter().flat_map(|p| &p.hits).any(|r| r.0 == 12));
    assert!(actual.iter().flat_map(|p| &p.hits).all(|r| r.0 != 1));
    assert_eq!(actual, finish(walk));
}

fn checked(a: &Archive, q: &str, walk: bool) -> (Vec<Page>, usize) {
    let store = a.vault.store();
    store.capture_query_plans(Db::Archive, true).unwrap();
    let rows = finish(start(a, q, walk, "relevance"));
    store.capture_query_plans(Db::Archive, false).unwrap();
    // Each bound ID in this fixture resolves to exactly one visible document. Observe the
    // real verifier reads, including repeat hydrations, without a global test counter. The
    // columns they read depend on the query; the index batches of the same shape are paused.
    let count = store
        .take_query_plans(Db::Archive)
        .unwrap()
        .iter()
        .filter(|plan| {
            plan.sql.starts_with("SELECT d.page_id,")
                && plan.sql.contains(" FROM search_documents d WHERE d.page_id IN (")
        })
        .map(|p| p.sql.matches('?').count())
        .sum();
    (rows, count)
}

#[test]
fn a_short_typo_and_a_miss_only_reconstruct_nominated_documents() {
    let a = corpus();
    let _pause = a.vault.search().pause();
    let [typo, miss] = ["githb", "qzxv"].map(|q| {
        let (expected, baseline) = checked(&a, q, true);
        let (actual, filtered) = checked(&a, q, false);
        assert_eq!(actual, expected);
        assert_eq!(baseline, 52);
        filtered
    });
    eprintln!("documents reconstructed: githb={typo}, qzxv={miss}, walk=52");
    assert!(typo < 8 && miss == 0, "documents reconstructed: githb={typo}, qzxv={miss}, walk=52");
}

#[test]
fn numeric_pairs_cannot_certify_a123() {
    let a = corpus();
    let _pause = a.vault.search().pause();
    let (expected, baseline) = checked(&a, "a123", true);
    let (actual, count) = checked(&a, "a123", false);
    assert_eq!(actual, expected);
    assert!(actual.iter().flat_map(|p| &p.hits).any(|r| r.0 == 4));
    assert_eq!(baseline, 52);
    // Numeric pairs rule nothing out: every page is still read, except page 4, whose word
    // `b123` is one edit away and so is proven by the index without reading it.
    assert_eq!(count, baseline - 1);
}

#[test]
fn empty_postings_can_settle_only_while_the_reader_covers_the_archive() {
    let a = corpus();
    let _pause = a.vault.search().pause();
    let empty = start(&a, "qzxv", false, "relevance").step(Duration::from_secs(2)).unwrap();
    assert!(empty.count.exact && !empty.provisional);
    assert_eq!(empty.count.value, 0);
    assert_eq!(empty.progress.documents_processed, 0, "empty evidence should avoid the old walk");

    let filtered = start(&a, "qzxv", false, "relevance");
    let walk = start(&a, "qzxv", true, "relevance");
    a.vault
        .store()
        .write(Db::Archive, vault_store::Priority::Interactive, |s| {
            s.execute("UPDATE urls SET title='qzxy' WHERE id=12", ())?;
            crate::archive::search_documents::text_changed(s, 12)
        })
        .unwrap();
    let actual = finish(filtered);
    assert_eq!(actual[0].count, 1);
    assert_eq!(actual, finish(walk));
}

/// Exact words where the typo check doesn't look (tags, notes, search terms, the raw URL,
/// two letters too short for the compact text), beside misspelled words in titles.
fn annotated() -> Archive {
    let a = Archive::new();
    for (n, (url, title)) in [
        ("https://zz.test/a/release", "githubby release notes"),
        ("https://zz.test/b/Kubernetes-Guide", "webassembly runtime"),
        ("https://zz.test/c/actions", "github actions"),
        ("https://zz.test/d/plain", "pull request review"),
        ("https://zz.test/e/other", "gitlab pipelines"),
    ]
    .into_iter()
    .chain((0..20).map(|n| ("https://zz.test/f/x", ["unrelated", "nothing here"][n % 2])))
    .enumerate()
    {
        let id = n as i64 + 1;
        let url = if url.ends_with("/x") { format!("{url}{id}") } else { url.to_owned() };
        a.url(id, CHROME, &url, title, &[id, 100 + id % 3]);
    }
    a.tag("https://zz.test/a/release", "kubernetes");
    a.tag("https://zz.test/c/actions", "go");
    crate::set_notes(
        &a.vault,
        crate::SetNotesRequest {
            url: "https://zz.test/d/plain".into(),
            notes: "terraform modules".into(),
            source_profile: None,
        },
    )
    .unwrap();
    a.index();
    a
}

#[test]
fn exact_words_outside_the_typo_fields_still_count() {
    let a = annotated();
    for q in [
        "kubernetes githb",
        "githb kubernetes",
        "kubernetez githubby",
        "go githb",
        "githb go",
        "terraform pull requezt",
        "terraform OR githb",
        "\"pull request\" terraform",
        "\"pull request\" terrafrom",
        "webassembxy kubernetes",
        "kubernetes webassembly",
        "gitlab kubernetes",
        "qzxv kubernetes",
    ] {
        for sort in ["relevance", "newest", "oldest", "visits"] {
            assert_eq!(
                finish(start(&a, q, false, sort)),
                finish(start(&a, q, true, sort)),
                "{q} {sort}"
            );
        }
    }
    let hits = |q: &str| {
        finish(start(&a, q, false, "relevance"))
            .iter()
            .flat_map(|p| p.hits.iter().map(|h| h.0))
            .collect::<Vec<_>>()
    };
    // The exact word is in a tag, the misspelled one in the title.
    assert_eq!(hits("kubernetes githb"), [1]);
    // Two letters, only in a tag: no compact text holds them, the index's word does.
    assert_eq!(hits("go githb"), [3]);
    // In a note, beside a misspelled phrase word.
    assert_eq!(hits("terraform pull requezt"), [4]);
}

#[test]
fn a_note_written_after_pinning_decides_the_exact_word() {
    let a = annotated();
    let filtered = start(&a, "terraform githb", false, "relevance");
    let walk = start(&a, "terraform githb", true, "relevance");
    for (url, notes) in
        [("https://zz.test/c/actions", "terraform state"), ("https://zz.test/d/plain", "")]
    {
        crate::set_notes(
            &a.vault,
            crate::SetNotesRequest { url: url.into(), notes: notes.into(), source_profile: None },
        )
        .unwrap();
    }
    a.vault.search().cycle().unwrap(); // Prune the events before either reader advances.
    let actual = finish(filtered);
    assert!(actual.iter().flat_map(|p| &p.hits).any(|r| r.0 == 3));
    assert_eq!(actual, finish(walk));
}

#[test]
fn a_tag_written_after_pinning_decides_a_word_too_short_to_misspell() {
    // Two letters have no misspelling to look for, so only the page's current tags can say
    // whether it holds the word: the pinned answer is wrong for both pages.
    let a = annotated();
    let filtered = start(&a, "go githb", false, "relevance");
    let walk = start(&a, "go githb", true, "relevance");
    for (url, tags) in [
        ("https://zz.test/a/release", vec!["go".to_owned()]),
        ("https://zz.test/c/actions", vec![]),
    ] {
        crate::replace_tags(
            &a.vault,
            crate::ReplaceTagsRequest { url: url.into(), tags, source_profile: None },
        )
        .unwrap();
    }
    a.vault.search().cycle().unwrap(); // Prune the events before either reader advances.
    let actual = finish(filtered);
    assert_eq!(actual.iter().flat_map(|p| p.hits.iter().map(|h| h.0)).collect::<Vec<_>>(), [1]);
    assert_eq!(actual, finish(walk));
}

#[test]
fn more_exact_parts_than_the_index_answers_at_once_still_match() {
    let a = Archive::new();
    let words = (0..70).map(|n| format!("word{n:02}")).collect::<Vec<_>>();
    a.url(1, CHROME, "https://zz.test/long", &words.join(" "), &[1]);
    a.url(2, CHROME, "https://zz.test/short", &words[..60].join(" "), &[2]);
    a.url(3, CHROME, "https://zz.test/none", "unrelated", &[3]);
    a.index();
    let mut query = words.clone();
    query[69] = "wrdo69".into();
    let q = query.join(" ");
    let actual = finish(start(&a, &q, false, "relevance"));
    assert_eq!(actual, finish(start(&a, &q, true, "relevance")));
    assert_eq!(actual.iter().flat_map(|p| p.hits.iter().map(|h| h.0)).collect::<Vec<_>>(), [1]);
}

#[test]
fn an_unchanged_page_is_checked_only_in_the_fields_a_typo_is_looked_for_in() {
    let a = annotated();
    let _pause = a.vault.search().pause();
    let store = a.vault.store();
    let mut checked = 0;
    // The exact words are in a tag and a note: the index answers them, so neither is read.
    for q in ["kubernetes githb", "terraform pull requezt", "webassembxy", "githubby relase"] {
        store.capture_query_plans(Db::Archive, true).unwrap();
        let actual = finish(start(&a, q, false, "relevance"));
        store.capture_query_plans(Db::Archive, false).unwrap();
        assert_eq!(actual, finish(start(&a, q, true, "relevance")), "{q}");
        for plan in store.take_query_plans(Db::Archive).unwrap().into_iter().filter(|plan| {
            plan.sql.starts_with("SELECT d.page_id,")
                && plan.sql.contains(" FROM search_documents d WHERE d.page_id IN (")
        }) {
            checked += plan.sql.matches('?').count();
            for column in ["d.url,", "d.title,", "d.search_terms,", "d.notes_text", "d.tags_text"] {
                assert!(!plan.sql.contains(column), "{q} read {column}: {}", plan.sql);
            }
        }
    }
    assert!(checked > 0, "no page was checked one by one");
}
