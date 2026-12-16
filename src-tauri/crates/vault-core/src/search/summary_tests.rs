//! Responsibilities: prove that ranking and counting from the index's per-page summaries give
//! the same pages, order, rows and totals as reading every candidate's visits.
//! Not responsible for: the engine's read-back of summaries (vault-search contracts).
//! Failure modes, written down before the code:
//! - a page changed after the pinned index (new visit, revoked visit) is answered from its
//!   old summary: a revoked page stays, counts and order are stale;
//! - a visit written after the search began counts, although the search pins its visits;
//! - a profile or browser filter adds up the page's visits in other profiles, or keeps a
//!   page that has none in the selected ones;
//! - a search whose scope no summary holds (a site, a tag) takes the summary anyway;
//! - a date range counts a profile whose visits straddle an end, or leaves out a page
//!   because the index's newest visit is older than the archive's;
//! - oldest first ranks by a page's newest visit, by another profile's first visit, or by a
//!   first visit the index kept after it was revoked or after an older one was added;
//! - a page whose numbers did not fit in the index is guessed instead of read;
//! - a rebuild copies an archive summary that is not what the page's visits say, so the
//!   page ranks wrong or cannot be found, and the wrong summary stays in the archive.
use super::{
    SearchRequest, SearchSession,
    fixture::{Archive, CHROME, FIREFOX},
};
use vault_store::{Db, Priority, params};

const WORK: i64 = 3;

/// Every page of a search: page by page the rows (page, shown visit, its time, its visit
/// count), then the exact page and visit totals.
type Walk = (Vec<Vec<(i64, i64, i64, Option<u64>)>>, u64, u64);

fn walk(archive: &Archive, request: &SearchRequest, from_archive: bool) -> Walk {
    walk_session(
        if from_archive {
            SearchSession::start_from_archive(&archive.vault, request.clone())
        } else {
            SearchSession::start(&archive.vault, request.clone())
        }
        .unwrap(),
    )
}

fn walk_session(mut session: SearchSession) -> Walk {
    let mut pages = Vec::new();
    loop {
        let step = session.finish_page().unwrap();
        pages.push(
            step.items
                .iter()
                .map(|item| {
                    (item.page_id, item.visit.id, item.visit.visit_time, item.visit.visit_count)
                })
                .collect(),
        );
        let Some(cursor) = step.cursor else { return (pages, step.count.value, step.visits.value) };
        session.next_page(&cursor).unwrap();
    }
}

fn requests() -> Vec<SearchRequest> {
    let mut requests = Vec::new();
    for query in ["alpha", "beta1", "gamma3 alpha", "nothing"] {
        for sort in [None, Some("newest"), Some("visits"), Some("oldest")] {
            for (profile, kind) in [
                (None, None),
                (Some("chrome:Work"), None),
                (None, Some("chrome")),
                (None, Some("firefox")),
            ] {
                requests.push(SearchRequest {
                    query: query.into(),
                    sort: sort.map(str::to_owned),
                    page_size: 7,
                    profile_id: profile.map(str::to_owned),
                    browser_kind: kind.map(str::to_owned),
                    ..SearchRequest::default()
                });
            }
        }
    }
    // Date ranges: pages whose visits all fall inside or outside, and pages with visits on
    // both sides of an end, which read their visits.
    for (start, end) in [
        (Some(2_000), Some(9_000)),
        (None, Some(3_000)),
        (Some(4_000), None),
        (Some(2_130), Some(2_170)),
    ] {
        for sort in [None, Some("newest"), Some("oldest"), Some("visits")] {
            for profile in [None, Some("chrome:Work")] {
                requests.push(SearchRequest {
                    query: "alpha".into(),
                    start_time_ms: start,
                    end_time_ms: end,
                    sort: sort.map(str::to_owned),
                    page_size: 7,
                    profile_id: profile.map(str::to_owned),
                    ..SearchRequest::default()
                });
            }
        }
    }
    // Scopes no summary holds: the search reads visits either way.
    requests.push(SearchRequest {
        query: "alpha site:p5.test".into(),
        page_size: 7,
        ..SearchRequest::default()
    });
    requests.push(SearchRequest {
        query: "alpah".into(),
        fuzzy: true,
        page_size: 7,
        ..SearchRequest::default()
    });
    requests
}

fn assert_same(archive: &Archive, state: &str) {
    for request in requests() {
        let expected = walk(archive, &request, true);
        let actual = walk(archive, &request, false);
        assert_eq!(actual, expected, "{state}: {request:?}");
    }
}

/// Sixty pages over three profiles. Visit counts, times and profiles vary so that ranking
/// ties on score and on visits, and one page's newest visits are 40 years apart, more than
/// the index can store.
fn archive() -> Archive {
    let archive = Archive::with_key(Some([77; 32]));
    let mut url = 1;
    for page in 0..60i64 {
        let address = format!("https://p{page}.test/");
        let title = format!("alpha beta{} gamma{}", page % 4, page % 7);
        let times = |base: i64, count: i64| (0..count).map(|n| base + n * 37).collect::<Vec<_>>();
        archive.url(url, CHROME, &address, &title, &times(1_000 + page * 113, 1 + page % 4));
        url += 1;
        if page % 3 == 0 {
            archive.url(url, WORK, &address, &title, &times(5_000 + page * 7, 1 + page % 3));
            url += 1;
        }
        if page % 4 == 1 {
            archive.url(url, FIREFOX, &address, &title, &times(3_000 + page * 29, 2));
            url += 1;
        }
    }
    let decades = 40 * 365 * 86_400_000;
    archive.url(url, FIREFOX, "https://p0.test/", "alpha beta0 gamma0", &[decades]);
    archive.index();
    archive
}

fn page_of(archive: &Archive, address: &str) -> i64 {
    let address = address.to_owned();
    archive
        .vault
        .store()
        .read(Db::Archive, move |s| {
            s.query_one("SELECT id FROM pages WHERE url=?1", [address], |r| Ok(r.get::<i64>(0)?))
        })
        .unwrap()
}

/// Hides every visit of a page in one profile, the way an undone import does.
fn revoke(archive: &Archive, page: i64, profile: i64) {
    archive
        .vault
        .store()
        .write(Db::Archive, Priority::Batch, move |s| {
            s.execute(
                "UPDATE visits SET reverted_at='then' WHERE source_profile_id=?2
                 AND url_id IN (SELECT id FROM urls WHERE page_id=?1)",
                params![page, profile],
            )?;
            crate::archive::search_documents::refresh(s, page)
        })
        .unwrap();
}

#[test]
fn summaries_rank_and_count_like_the_visits_they_summarize() {
    let archive = archive();
    assert_same(&archive, "indexed");

    // Changes the index has not seen yet: the changed pages read their visits. Held
    // so that both searches of a request read the same index; one that caught up
    // between them would score differently.
    let behind = archive.vault.search().pause();
    revoke(&archive, page_of(&archive, "https://p3.test/"), WORK);
    revoke(&archive, page_of(&archive, "https://p8.test/"), CHROME);
    archive.url(900, WORK, "https://p5.test/", "alpha beta1 gamma5", &[99_000, 99_100]);
    archive.url(901, FIREFOX, "https://p2.test/", "alpha beta2 gamma2", &[50]);
    assert_same(&archive, "index behind");
    drop(behind);
    archive.index();
    assert_same(&archive, "indexed again");
}

#[test]
fn visits_written_after_the_search_began_do_not_count() {
    let archive = archive();
    let request = SearchRequest {
        query: "alpha".into(),
        sort: Some("visits".into()),
        page_size: 7,
        ..SearchRequest::default()
    };
    let expected = walk(&archive, &request, true);
    let mut sessions = [
        SearchSession::start(&archive.vault, request.clone()).unwrap(),
        SearchSession::start_from_archive(&archive.vault, request).unwrap(),
    ];
    archive.url(902, WORK, "https://p7.test/", "alpha beta3 gamma0", &[1, 2, 3, 4, 5, 6, 7, 8, 9]);
    archive.index();
    for session in &mut sessions {
        let step = session.finish_page().unwrap();
        assert_eq!((step.count.value, step.visits.value), (expected.1, expected.2));
        let first: Vec<_> =
            step.items.iter().map(|item| (item.page_id, item.visit.visit_count)).collect();
        let want: Vec<_> = expected.0[0].iter().map(|row| (row.0, row.3)).collect();
        assert_eq!(first, want);
    }
}

/// A search takes two snapshots, the index's reader and the archive's visits. A backup landing
/// between them must not leave the reader newer than the visits the search pins: its summaries
/// would rank and count visits the search never shows.
#[test]
fn a_backup_between_the_search_s_two_snapshots_is_counted_as_the_search_shows_it() {
    let archive = archive();
    let request = SearchRequest {
        query: "alpha".into(),
        sort: Some("visits".into()),
        page_size: 7,
        ..SearchRequest::default()
    };
    let backup = Archive { vault: archive.vault.clone() };
    super::session::between_snapshots(move || {
        backup.url(
            902,
            WORK,
            "https://p7.test/",
            "alpha beta3 gamma0",
            &[1, 2, 3, 4, 5, 6, 7, 8, 9],
        );
        backup.index();
    });
    let found = walk_session(SearchSession::start(&archive.vault, request.clone()).unwrap());
    assert_eq!(found, walk(&archive, &request, true));
}

#[test]
fn a_rebuild_counts_visits_and_repairs_the_summaries_it_found_wrong() {
    let archive = archive();
    let lost = page_of(&archive, "https://p9.test/");
    let miscounted = page_of(&archive, "https://p6.test/");
    // An older version's summaries: one page lost its summary and its newest visit, so the
    // index left it out; another counts one visit too many.
    archive
        .vault
        .store()
        .write(Db::Archive, Priority::Batch, move |s| {
            s.execute("DELETE FROM search_document_profiles WHERE page_id=?1", [lost])?;
            s.execute("UPDATE search_documents SET newest_visit_ms=NULL WHERE page_id=?1", [lost])?;
            s.execute(
                "UPDATE search_document_profiles SET visible_visit_count=visible_visit_count+1 WHERE page_id=?1",
                [miscounted],
            )?;
            Ok(())
        })
        .unwrap();
    // What the rebuild reads: the counted visits, and both pages to repair.
    let (documents, _, drifted) = archive
        .vault
        .store()
        .read(Db::Archive, |s| super::documents::range(s, 0, i64::MAX))
        .unwrap();
    assert_eq!(drifted, [miscounted.min(lost), miscounted.max(lost)]);
    let counted = documents.iter().find(|d| d.page_id == miscounted as u64).unwrap();
    let visits: u64 = counted.profiles.iter().map(|p| p.visits).sum();
    assert_eq!(visits, 4, "p6: three visits in Chrome, one in Work");
    archive.vault.search().rebuild().unwrap();
    assert_same(&archive, "rebuilt");
    let found = walk(
        &archive,
        &SearchRequest { query: "alpha".into(), page_size: 100, ..SearchRequest::default() },
        false,
    );
    assert!(found.0.concat().iter().any(|row| row.0 == lost), "the lost page is found again");
    let wrong = archive
        .vault
        .store()
        .read(Db::Archive, |s| {
            s.query_one(
                &format!("SELECT COUNT(*) FROM pages WHERE {}", crate::archive::DAMAGED_PAGES),
                (),
                |r| Ok(r.get::<i64>(0)?),
            )
        })
        .unwrap();
    assert_eq!(wrong, 0, "the rebuild repaired the archive's summaries");
}

/// A typo search settles a page from the index when a word of its URL, title or search terms,
/// or an ASCII prefix of four letters or more of one, is within the edits; every other page the
/// index nominates is read and checked. Ways that goes wrong: a page that only matches through
/// its compact text (a tag, words run together) is dropped because no word proves it; a page
/// whose text or visits changed after the index is answered by its old proof; a proven page in
/// another profile counts; a word or prefix the edits do not reach proves a page.
#[test]
fn a_typo_search_proves_from_the_index_what_reading_every_page_finds() {
    let archive = Archive::with_key(Some([78; 32]));
    for (id, profile, url, title) in [
        (1, CHROME, "https://a.test/", "archive notes"),
        (2, CHROME, "https://b.test/", "archivelog daily"),
        (3, WORK, "https://c.test/", "architecture"),
        (4, CHROME, "https://d.test/", "arch linux"),
        (5, CHROME, "https://e.test/", "arc hve"),
        (6, WORK, "https://f.test/", "unrelated chv words"),
        (7, CHROME, "https://g.test/", "Archivé"),
        (8, CHROME, "https://h.test/", "nothing here"),
        (9, WORK, "https://i.test/", "archive gone"),
        (10, CHROME, "https://j.test/", "archive renamed"),
        (11, FIREFOX, "https://k.test/", "arc"),
    ] {
        archive.url(id, profile, url, title, &[1_000 * id, 1_500 * id + 7]);
    }
    archive.tag("https://h.test/", "archive");
    let mut requests = Vec::new();
    for query in ["archve", "archve linux", "archve OR nothing"] {
        for fuzzy in [true, false] {
            for sort in [None, Some("newest"), Some("oldest"), Some("visits")] {
                for profile in [None, Some("chrome:Work")] {
                    requests.push(SearchRequest {
                        query: query.into(),
                        fuzzy,
                        sort: sort.map(str::to_owned),
                        profile_id: profile.map(str::to_owned),
                        page_size: 3,
                        ..SearchRequest::default()
                    });
                }
            }
        }
    }
    let check = |state: &str| {
        for request in &requests {
            let expected = walk(&archive, request, true);
            assert_eq!(walk(&archive, request, false), expected, "{state}: {request:?}");
        }
    };
    check("indexed");
    // Pages no word proves are still found: words run together, and a tag.
    let found = walk(
        &archive,
        &SearchRequest {
            query: "archve".into(),
            fuzzy: true,
            page_size: 100,
            ..Default::default()
        },
        false,
    );
    for address in ["https://e.test/", "https://h.test/", "https://b.test/"] {
        let page = page_of(&archive, address);
        assert!(found.0.concat().iter().any(|row| row.0 == page), "{address}");
    }

    let behind = archive.vault.search().pause();
    revoke(&archive, page_of(&archive, "https://i.test/"), WORK);
    let renamed = page_of(&archive, "https://j.test/");
    archive
        .vault
        .store()
        .write(Db::Archive, Priority::Batch, move |s| {
            s.execute("UPDATE urls SET title='unrelated now' WHERE page_id=?1", [renamed])?;
            crate::archive::search_documents::text_changed(s, renamed)
        })
        .unwrap();
    archive.url(12, CHROME, "https://l.test/", "archives", &[90_000]);
    check("index behind");
    drop(behind);
    archive.index();
    check("indexed again");
}

/// A site or domain condition is checked against the index's compact text before any visit
/// is read. Ways that check could drop a page whose URL holds the value: the URL writes it
/// in capitals; a combining mark after its last letter folds into that letter (`m` + U+0301
/// is `ḿ`); it sits in the query string. A page that only looks alike in the compact text
/// (punctuation differs) must still be ruled out by its URL.
#[test]
fn a_site_checked_in_the_index_keeps_every_page_the_url_check_keeps() {
    let archive = Archive::with_key(None);
    for (url, address) in [
        (1, "https://Docs.Example.COM/upper"),
        (2, "https://docs.example.com\u{301}/mark"),
        (3, "https://other.test/?ref=docs.example.com"),
        (4, "https://docs-example.com/dash"),
        (5, "https://docs.example.org/org"),
    ] {
        archive.url(url, CHROME, address, "alpha", &[1_000 * url]);
    }
    archive.index();
    let request = |query: &str, domain: Option<&str>| SearchRequest {
        query: query.into(),
        domain: domain.map(str::to_owned),
        page_size: 7,
        ..SearchRequest::default()
    };
    for (request, pages) in [
        (request("alpha site:docs.example.com", None), 3),
        (request("alpha", Some("Docs.Example.com")), 3),
        (request("alpha site:docs.example.com site:other", None), 1),
        (request("alpha site:example", None), 5),
    ] {
        let expected = walk(&archive, &request, true);
        assert_eq!(expected.1, pages, "{request:?}");
        assert_eq!(walk(&archive, &request, false), expected, "{request:?}");
    }
}

/// An index batch finds each page's first visit by seeking each URL's visible visits from the
/// oldest end. Reading a busy page's whole history instead would make every batch of an
/// import as slow as that page is long.
#[test]
fn first_visits_seek_each_url_instead_of_reading_its_history() {
    let archive = Archive::with_key(None);
    let sql = format!(
        "EXPLAIN QUERY PLAN {} (1,2) GROUP BY p.id,u.source_profile_id",
        super::documents::FIRST_VISITS
    );
    let plan = archive
        .vault
        .store()
        .read(Db::Archive, move |s| s.query(&sql, (), |r| Ok(r.get::<String>(3)?)))
        .unwrap()
        .join("\n");
    assert!(plan.contains("idx_urls_page_id"), "{plan}");
    assert!(plan.contains("idx_visits_visible_url_time"), "{plan}");
    assert!(!plan.contains("SCAN") && !plan.contains("SORTER FOR ORDER BY"), "{plan}");
}

/// The plan names the index but not its direction. Oldest first against an index kept newest
/// first must still stop at the first row: one busy URL may not cost what its history costs.
#[test]
#[ignore = "timing probe: run on demand"]
fn first_visit_of_a_busy_url_costs_what_its_newest_costs() {
    let archive = Archive::with_key(None);
    let times = (0..200_000).map(|n| 1_000 + n).collect::<Vec<_>>();
    archive.url(1, super::fixture::CHROME, "https://busy.test/", "busy", &times);
    let page = page_of(&archive, "https://busy.test/");
    let time = |order: &'static str| {
        let sql = format!(
            "SELECT (SELECT v.visit_time_ms FROM visits v INDEXED BY idx_visits_visible_url_time
             WHERE v.url_id=u.id AND v.reverted_at IS NULL ORDER BY {order} LIMIT 1)
             FROM urls u WHERE u.page_id=?1"
        );
        let started = std::time::Instant::now();
        for _ in 0..200 {
            let sql = sql.clone();
            archive
                .vault
                .store()
                .read(Db::Archive, move |s| s.query_one(&sql, [page], |r| Ok(r.get::<i64>(0)?)))
                .unwrap();
        }
        started.elapsed()
    };
    let (newest, oldest) = (time("v.visit_time_ms DESC,v.id DESC"), time("v.visit_time_ms,v.id"));
    println!("newest {newest:?} oldest {oldest:?}");
    assert!(oldest < newest * 5, "newest {newest:?} oldest {oldest:?}");
}
