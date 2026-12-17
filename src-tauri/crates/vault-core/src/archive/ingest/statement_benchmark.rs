//! Responsibilities: bound SQL work for production-sized URL and visit batches.
//! Not responsible for: capacity claims or browser parsing throughput.
//! Failure modes: per-page work grows with archive size, a page's document is rebuilt once
//! per batch instead of once per transaction, a visit looks up the URL its transaction just
//! wrote, an existing page is rewritten to read its id.
//! Counts cover archive facts, projections, the watermark, run progress and totals.
//! The import summary, transaction control and separate evidence writes are excluded.
use super::*;
use browser_history_parser::native_visits::chromium_key;

// Base cost for one URL and its unkeyed visit in a transaction.
// URL: read prior identity + find page + add page + upsert observation (4).
// Visit: insert + update bounds (2).
// Document: read page/title/terms/annotations + write (5), membership + newest time (2),
// and the original outbox allowance (1). The batched outbox and v24 stamp writes share it.
const RECORD_BUDGET: usize = 4 + 2 + 5 + 2 + 1;
// Both keyed formats look up the exact visit. Takeout also probes the 0.5 fingerprint.
const NATIVE_RECORD_BUDGET: usize = RECORD_BUDGET + 1;
const TAKEOUT_RECORD_BUDGET: usize = NATIVE_RECORD_BUDGET + 1;
// Watermark (1), run progress read/write (2), three cached totals (3), the sources a visit
// batch may share visits with (1, and one more per other source; `archive::same_visit`).
const BATCH_BUDGET: usize = 1 + 2 + 3 + 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Visits {
    Unkeyed,
    Chromium,
    Takeout,
}

#[test]
fn statements_follow_the_row_and_batch_budget() {
    measure(32, Visits::Unkeyed);
    measure(32, Visits::Chromium);
}

#[test]
fn takeout_statement_budget_and_empty_capture() {
    measure(32, Visits::Takeout);
}

#[test]
#[ignore = "scaled measurement; the same budgets run in the normal test suite"]
fn statements_per_ten_thousand_record_chunk() {
    measure(10_000, Visits::Unkeyed);
    measure(10_000, Visits::Chromium);
    measure(10_000, Visits::Takeout);
}

fn measure(size: i64, visits: Visits) {
    let vault = Vault::open_temp().unwrap();
    let (family, key, record_budget) = match visits {
        Visits::Unkeyed => ("chromium", "benchmark", RECORD_BUDGET),
        Visits::Chromium => ("chromium", "benchmark", NATIVE_RECORD_BUDGET),
        Visits::Takeout => ("takeout", "takeout::browser-history", TAKEOUT_RECORD_BUDGET),
    };
    let profile = super::super::test_context::profile(family, key);
    let count = vault
        .write(Db::Archive, Priority::Batch, move |s| {
            let source_profile_id = upsert_source_profile(s, &profile)?;
            let import = if visits == Visits::Takeout {
                let batch_id = s
                    .insert(
                        "INSERT INTO import_batches
                         (source_kind, source_path, profile_id, created_at,
                          status, summary_json)
                     VALUES ('takeout','fixture.json',?1,?2,'running','{}')",
                        params![key, now_rfc3339()],
                    )?
                    .expect("new import batch");
                Some(ImportOrigin {
                    batch_id,
                    source_kind: family.into(),
                    source_path: Some("fixture.json".into()),
                    continuing: false,
                })
            } else {
                None
            };
            let context = WriteContext {
                run_id: 0,
                source_profile_id,
                profile_id: profile.profile_id,
                browser_family: family.into(),
                import,
                captured_at_ms: 0,
            };
            let urls = (1..=size)
                .map(|id| {
                    (
                        ParsedUrl {
                            source_url_id: id,
                            url: format!("https://benchmark.test/{id}"),
                            title: Some(format!("Page {id}")),
                            visit_count: 1,
                            typed_count: 0,
                            last_visit_ms: id,
                            last_visit_iso: id.to_string(),
                            hidden: false,
                            source_last_visit_marker: Some(id),
                        },
                        id.to_string(),
                    )
                })
                .collect();
            let visit_rows = || {
                (1..=size)
                    .map(|id| {
                        (
                            ParsedVisit {
                                source_visit_time: match visits {
                                    Visits::Unkeyed => None,
                                    Visits::Chromium => Some(chromium_key(id)),
                                    Visits::Takeout => Some(format!("takeout-us:{}", id * 1_000)),
                                },
                                source_visit_id: id,
                                source_url_id: id,
                                url: format!("https://benchmark.test/{id}"),
                                title: Some(format!("Page {id}")),
                                visit_time_ms: id,
                                visit_time_iso: id.to_string(),
                                from_visit: None,
                                opener_visit: None,
                                transition: None,
                                visit_duration_ms: None,
                                is_known_to_sync: false,
                                visited_link_id: None,
                                external_referrer_url: None,
                                app_id: None,
                            },
                            id.to_string(),
                        )
                    })
                    .collect()
            };
            let before = s.statement_count();
            let mut progress = ArchiveStreamProgress::default();
            let mut watermark = Watermark::default();
            let mut written = Written::default();
            let mut capture = Capture::default();
            for batch in [Batch::Urls(urls), Batch::Visits(visit_rows())] {
                apply_batch(
                    s,
                    &context,
                    batch,
                    &mut progress,
                    &mut watermark,
                    &mut written,
                    &mut capture,
                )?;
            }
            write_documents(s, &context, &written)?;
            save_watermark(s, &context.profile_id, &watermark)?;
            crate::archive::write_runs::record_progress(
                s,
                context.run_id,
                &[("newVisits", progress.new_visits), ("newUrls", progress.new_urls)],
            )?;
            crate::archive::totals::add_batch(
                s,
                context.source_profile_id,
                progress.new_urls,
                progress.new_visits,
                0,
            )?;
            let statements = s.statement_count() - before;
            if visits == Visits::Takeout {
                assert_eq!(progress.new_visits, size as usize);
                assert!(capture.is_empty(), "new Takeout visits retained capture state");
                let mut replay = ArchiveStreamProgress::default();
                apply_batch(
                    s,
                    &context,
                    Batch::Visits(visit_rows()),
                    &mut replay,
                    &mut watermark,
                    &mut written,
                    &mut capture,
                )?;
                assert_eq!((replay.visit_count, replay.new_visits), (size as usize, 0));
                assert!(capture.is_empty(), "matched Takeout visits retained capture state");
            }
            Ok(statements)
        })
        .unwrap();
    eprintln!("{size} {visits:?} URLs and visits in one transaction: {count} statements");
    assert!(
        count <= size as usize * record_budget + BATCH_BUDGET,
        "a chunk's statements grew past its budget: {count}"
    );
}
