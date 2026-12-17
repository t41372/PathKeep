//! Responsibilities: measure the encrypted owner path with a complete 14.4M-visit corpus.
//! Not responsible for: substituting engine-only timings or claiming target hardware parity.
//! Failure modes: warm caches called cold, sampled counts, unbounded fixture allocation,
//! disk exceeding 40 GB, missing cleanup, or process high-water called steady RSS.
//! This ignored test uses independent query processes, known counts, and RAII cleanup.
mod backup;
mod fixture;
mod measure;
mod walk;
use super::{SearchRequest, SearchSession};
use serde_json::json;
use std::{process::Command, time::Instant};
const PAGES: i64 = 2_900_000;
const VISITS: i64 = 14_400_000;
const KEY: [u8; 32] = [91; 32];

#[test]
#[ignore = "encrypted 14.4M visits / 2.9M pages; removes its generated data on exit"]
fn encrypted_archive_search() {
    if let Some(root) = std::env::var_os("PATHKEEP_SEARCH_BENCH_ROOT") {
        let root = std::path::Path::new(&root);
        let opened = Instant::now();
        let vault = fixture::open(root);
        let case = std::env::var("PATHKEEP_SEARCH_BENCH_CASE").unwrap();
        if case == "seed" {
            // A fixture kept on disk, for comparing builds on the same archive.
            fixture::seed(&vault);
            vault.search().cycle().unwrap();
            println!("{}", json!({"case":"seed","bytes":measure::disk(root)}));
        } else if case == "ready" {
            // From opening until the index has every page: after an upgrade that changes
            // the index, this is the whole rebuild.
            loop {
                let state = vault.search().state();
                if state.phase == super::IndexerPhase::Ready
                    && state.applied_seq >= state.target_seq
                {
                    break;
                }
                assert!(!matches!(state.phase, super::IndexerPhase::Failed), "{state:?}");
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            println!(
                "{}",
                json!({"case":"ready","seconds":opened.elapsed().as_secs_f64(),"peakRssMiB":measure::peak(),"steadyRssMiB":measure::rss()})
            );
        } else if case == "recompact" {
            // Archives seeded before the fixture wrote compact text like the app does.
            let started = Instant::now();
            for first in (1..=PAGES).step_by(100_000) {
                vault
                    .store()
                    .write(vault_store::Db::Archive, vault_store::Priority::Batch, move |s| {
                        s.execute(
                            &format!(
                                "UPDATE search_documents SET compact_text={} WHERE page_id>=?1 AND page_id<?2",
                                fixture::compact("page_id")
                            ),
                            vault_store::params![first, first + 100_000],
                        )?;
                        Ok(())
                    })
                    .unwrap();
            }
            println!("{}", json!({"case":"recompact","seconds":started.elapsed().as_secs_f64()}));
        } else if case == "backup" {
            backup::run(&vault);
        } else if case == "walk-cancel" {
            walk::cancel(&vault);
        } else if case == "walk-writes" {
            walk::writes(&vault);
        } else if case == "rebuild" {
            let started = Instant::now();
            vault.search().rebuild().unwrap();
            println!(
                "{}",
                json!({"case":"rebuild","seconds":started.elapsed().as_secs_f64(),"peakRssMiB":measure::peak(),"steadyRssMiB":measure::rss(),"uptime":measure::uptime()})
            );
        } else {
            let (request, expected) = match case.as_str() {
                "common" => {
                    (SearchRequest { query: "archive".into(), ..Default::default() }, PAGES)
                }
                "medium" => (
                    SearchRequest { query: "webassembly".into(), ..Default::default() },
                    PAGES / 317,
                ),
                "rare" => (SearchRequest { query: "raresentinel".into(), ..Default::default() }, 1),
                // These three find nothing as typed, so each retries with typos allowed and
                // walks every page. The last is spelled right: a search that simply has no
                // match pays the same walk.
                "typo-word" => {
                    (SearchRequest { query: "raresentinl".into(), ..Default::default() }, 1)
                }
                "typo-words" => {
                    (SearchRequest { query: "archive raresentinl".into(), ..Default::default() }, 1)
                }
                "no-match-words" => {
                    (SearchRequest { query: "quartz lantern".into(), ..Default::default() }, 0)
                }
                "date" => (
                    SearchRequest {
                        query: "archive".into(),
                        start_time_ms: Some(fixture::BASE + (VISITS - VISITS / 50) * 1000 + 1),
                        ..Default::default()
                    },
                    VISITS / 50 / 5,
                ),
                "profile" => (
                    SearchRequest {
                        query: "archive".into(),
                        profile_id: Some("bench:1".into()),
                        ..Default::default()
                    },
                    PAGES / 3,
                ),
                // The newer half of the archive: every page after page 1,500,000 (its last
                // visit is the 7,400,000th).
                "date-wide" => (
                    SearchRequest {
                        query: "archive".into(),
                        start_time_ms: Some(fixture::BASE + 7_400_000 * 1000 + 1),
                        ..Default::default()
                    },
                    PAGES - 1_500_000,
                ),
                "oldest" => (
                    SearchRequest {
                        query: "archive".into(),
                        sort: Some("oldest".into()),
                        ..Default::default()
                    },
                    PAGES,
                ),
                // Page ids that leave 7 by 20,000: 145 pages, among every page's word.
                "site" => (
                    SearchRequest {
                        query: "archive site:site7.example".into(),
                        ..Default::default()
                    },
                    PAGES / 20_000,
                ),
                // Matches nothing as typed, so it retries allowing one typo: every page.
                "typo-common" => {
                    (SearchRequest { query: "archve".into(), ..Default::default() }, PAGES)
                }
                _ => panic!("unknown case"),
            };
            // A walk is long, so two runs tell a fresh process from a warm one.
            let walks = matches!(
                case.as_str(),
                "typo-word"
                    | "typo-words"
                    | "no-match-words"
                    | "typo-common"
                    | "date-wide"
                    | "oldest"
            );
            for run in 0..if walks { 2 } else { 4 } {
                let (cpu, read) = (measure::cpu_seconds(), measure::read_mib());
                let start = Instant::now();
                let mut session = SearchSession::start(&vault, request.clone()).unwrap();
                let mut first = None;
                let mut count_time = None;
                let mut final_page = None;
                let mut max_step = 0f64;
                let mut steps = 0;
                let result = loop {
                    let tick = Instant::now();
                    let step = session.step(std::time::Duration::from_millis(8)).unwrap();
                    max_step = max_step.max(tick.elapsed().as_secs_f64() * 1000.);
                    steps += 1;
                    if first.is_none() && !step.items.is_empty() {
                        first = Some(start.elapsed().as_secs_f64() * 1000.);
                    }
                    if final_page.is_none() && !step.provisional {
                        final_page = Some(start.elapsed().as_secs_f64() * 1000.);
                    }
                    if count_time.is_none() && step.count.exact {
                        count_time = Some(start.elapsed().as_secs_f64() * 1000.);
                    }
                    if !step.provisional && step.count.exact {
                        break step;
                    }
                };
                assert_eq!(result.count.value, expected as u64, "{case}");
                let next_ms = if let Some(cursor) = result.cursor.as_deref() {
                    let next = Instant::now();
                    session.next_page(cursor).unwrap();
                    let next_result = session.finish_page().unwrap();
                    assert!(
                        result
                            .items
                            .iter()
                            .all(|a| next_result.items.iter().all(|b| a.page_id != b.page_id))
                    );
                    Some(next.elapsed().as_secs_f64() * 1000.)
                } else {
                    None
                };
                println!(
                    "{}",
                    json!({"case":case,"run":run,"cache":if run==0{"fresh-process"}else{"warm"},"firstProvisionalMs":first,"firstPageMs":final_page,"nextPageMs":next_ms,"countMs":count_time,"count":result.count.value,"documents":result.progress.documents_processed,"countDocuments":result.count_progress.documents_processed,"cpuSeconds":measure::cpu_seconds()-cpu,"readMiB":measure::read_mib().zip(read).map(|(now,before)|now-before),"steps":steps,"maxStepMs":max_step,"steadyRssMiB":measure::rss(),"peakRssMiB":measure::peak(),"uptime":measure::uptime()})
                );
            }
        }
        vault.close().unwrap();
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let path = root.path().to_owned();
    let vault = fixture::open(&path);
    fixture::seed(&vault);
    vault.search().cycle().unwrap();
    println!(
        "{}",
        json!({"case":"seed","bytes":measure::disk(&path),"peakRssMiB":measure::peak(),"uptime":measure::uptime()})
    );
    vault.close().unwrap();
    drop(vault);
    for case in [
        "common",
        "medium",
        "rare",
        "typo-word",
        "typo-words",
        "no-match-words",
        "walk-cancel",
        "walk-writes",
        "date",
        "profile",
        "rebuild",
        "backup",
    ] {
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "search::benchmark::encrypted_archive_search",
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("PATHKEEP_SEARCH_BENCH_ROOT", &path)
            .env("PATHKEEP_SEARCH_BENCH_CASE", case)
            .status()
            .unwrap();
        assert!(status.success());
        assert!(measure::disk(&path) < 40_000_000_000);
    }
    root.close().unwrap();
    assert!(!path.exists());
    println!("{}", json!({"case":"cleanup","exists":path.exists()}));
}

/// The fixture's compact text is what the app writes for the same page; URL conditions and
/// typo checks read it.
#[test]
fn fixture_compact_text_is_what_the_app_writes() {
    let vault = crate::Vault::open_temp().unwrap();
    for id in [1i64, 7, 11, 13, 317, 1_200_001, 20_007, 9_009] {
        let sql = format!("SELECT {}", fixture::compact("?1"));
        let got = vault
            .store()
            .read(vault_store::Db::Archive, move |s| {
                s.query_one(&sql, [id], |r| Ok(r.get::<String>(0)?))
            })
            .unwrap();
        let url = format!("https://site{}.example/articles/{id}", id % 20_000);
        let title = format!(
            "archive guide topic {}{}{}",
            id % 16,
            if id % 317 == 0 { " webassembly" } else { "" },
            if id == 1_200_001 { " raresentinel" } else { "" }
        );
        let notes = if id % 13 == 0 { "read again compare project design" } else { "" };
        let tags = if id % 11 == 0 { "reference reading" } else { "" };
        let mut document =
            crate::archive::search_lexical::analyze_document(&url, &title, "", notes, tags);
        let enrichment =
            if id % 7 == 0 { "reference documentation examples community tutorials" } else { "" };
        crate::archive::search_lexical::append_enrichment(&mut document, enrichment);
        assert_eq!(got, document.compact_text, "page {id}");
    }
}
