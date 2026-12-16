//! Responsibilities: keep the plans of the statements the browsing read paths run (search with
//! every filter and sort, the timeline, regex, Insights, the day page) the same after the archive
//! is closed and opened again, which is what the app does at every launch.
//! Not responsible for: whether a plan is fast, or the results of the reads it drives.
//! Failure modes: Turso 0.8.4 breaks a tie between two indexes by the order it loaded them, and a
//! reopened database loads them in another order than the session that created them. A new index
//! that ties with an old one changes a plan only after reopening, where the plan tests in this
//! crate (which plan in the creating session) do not see it. The agent read model met this:
//! `agent-history`'s `read_model::pinned`.
//!
//! The control is the smallest statement known to flip. If it stops flipping, Turso has fixed the
//! tie: the pins in `read_model::pinned` and this control can go.
use std::collections::{BTreeMap, BTreeSet};
use vault_core::{
    AppConfig, ArchiveMode, CoreIntelligenceRebuildRequest, DateRange, DayInsightsRequest,
    HistoryQuery, ScopedDateRangeRequest, TakeoutRequest, Vault, config::encode_config,
    project_paths_with_root,
};
use vault_store::{Db, Priority, Value};

const DAY_MS: i64 = 86_400_000;
const START_MS: i64 = 1_777_680_000_000;

fn export(folder: &std::path::Path, offset_days: i64, records: i64) {
    let rows = (0..records)
        .map(|n| {
            let page = n % 400;
            let url = if page % 40 == 3 {
                format!("https://www.google.com/search?q=topic+{page}")
            } else {
                format!("https://site-{}.example/page-{page}", page % 23)
            };
            let at = START_MS + offset_days * DAY_MS + n * 600_000;
            serde_json::json!({"url": url, "title": format!("Page {page} about rust and turso"), "time_usec": at * 1000})
        })
        .collect::<Vec<_>>();
    std::fs::create_dir_all(folder.join("Chrome")).unwrap();
    std::fs::write(
        folder.join("Chrome/BrowserHistory.json"),
        serde_json::json!({ "Browser History": rows }).to_string(),
    )
    .unwrap();
}

fn import(vault: &Vault, offset_days: i64, records: i64) {
    let folder = tempfile::tempdir().unwrap();
    export(folder.path(), offset_days, records);
    let request =
        TakeoutRequest { source_path: folder.path().display().to_string(), dry_run: false };
    vault_core::import_takeout(vault, &request).unwrap();
}

fn day(offset_days: i64) -> String {
    chrono::DateTime::from_timestamp_millis(START_MS + offset_days * DAY_MS)
        .unwrap()
        .format("%Y-%m-%d")
        .to_string()
}

const TIE: &str = "SELECT d FROM zz_tie WHERE a=?1 AND b=?2 AND c<?3 ORDER BY c DESC LIMIT 1";

fn tie_plan(vault: &Vault) -> String {
    vault
        .store()
        .write(Db::Archive, Priority::Batch, |s| {
            s.query(&format!("EXPLAIN QUERY PLAN {TIE}"), vec![Value::Null; 3], |r| {
                Ok(r.get::<String>(3)?)
            })
        })
        .unwrap()
        .join(" / ")
}

/// The read paths of the History, search, home and Insights screens, with the filters the search
/// bar and its menus can set.
fn workload(vault: &Vault) -> Vec<String> {
    let mut errors = Vec::new();
    let mut run = |label: &str, q: HistoryQuery| {
        let mut q = q;
        match vault_core::list_history(vault, q.clone()) {
            Ok(page) => {
                if let Some(cursor) = page.next_cursor {
                    q.cursor = Some(cursor);
                    if let Err(e) = vault_core::list_history(vault, q) {
                        errors.push(format!("{label} page 2: {e}"));
                    }
                }
            }
            Err(e) => errors.push(format!("{label}: {e}")),
        }
    };
    let (start, end) = (START_MS + 3 * DAY_MS, START_MS + 20 * DAY_MS);
    for sort in [None, Some("newest"), Some("oldest")] {
        let base =
            HistoryQuery { limit: Some(50), sort: sort.map(Into::into), ..Default::default() };
        run("timeline", base.clone());
        run(
            "timeline-range",
            HistoryQuery { start_time_ms: Some(start), end_time_ms: Some(end), ..base.clone() },
        );
        run(
            "timeline-domain",
            HistoryQuery { domain: Some("site-3.example".into()), ..base.clone() },
        );
        run("timeline-profile", HistoryQuery { profile_id: Some("1".into()), ..base.clone() });
        run(
            "timeline-browser",
            HistoryQuery { browser_kind: Some("chrome".into()), ..base.clone() },
        );
    }
    for q in [
        "page",
        "rust turso",
        "topic",
        "pgae",
        "trso",
        "page-17",
        "site:site-3.example page",
        "zzzzunfound",
    ] {
        for sort in [None, Some("newest"), Some("oldest"), Some("visits")] {
            let base = HistoryQuery {
                q: Some(q.into()),
                limit: Some(50),
                sort: sort.map(Into::into),
                group_by_url: Some(true),
                include_total: Some(true),
                continuation: Some(true),
                ..Default::default()
            };
            run("search", base.clone());
            run(
                "search-range",
                HistoryQuery { start_time_ms: Some(start), end_time_ms: Some(end), ..base.clone() },
            );
            run(
                "search-wide-range",
                HistoryQuery {
                    start_time_ms: Some(START_MS - 400 * DAY_MS),
                    end_time_ms: Some(START_MS + 400 * DAY_MS),
                    ..base.clone()
                },
            );
            run(
                "search-domain",
                HistoryQuery { domain: Some("site-3.example".into()), ..base.clone() },
            );
            run("search-profile", HistoryQuery { profile_id: Some("1".into()), ..base.clone() });
            run(
                "search-browser",
                HistoryQuery { browser_kind: Some("chrome".into()), ..base.clone() },
            );
            run("search-visits", HistoryQuery { group_by_url: Some(false), ..base.clone() });
            run("search-no-total", HistoryQuery { include_total: Some(false), ..base.clone() });
        }
    }
    for q in ["pa.e-1[0-9]", "rust.*turso"] {
        run(
            "regex",
            HistoryQuery {
                q: Some(q.into()),
                regex_mode: Some(true),
                group_by_url: Some(true),
                continuation: Some(true),
                limit: Some(50),
                ..Default::default()
            },
        );
        run(
            "regex-range",
            HistoryQuery {
                q: Some(q.into()),
                regex_mode: Some(true),
                start_time_ms: Some(start),
                end_time_ms: Some(end),
                group_by_url: Some(true),
                continuation: Some(true),
                limit: Some(50),
                ..Default::default()
            },
        );
    }
    for (start, end) in [(day(20), day(35)), (day(-300), day(35)), ("1900-01-01".into(), day(400))]
    {
        for profile_id in [None, Some("1".to_owned())] {
            let scope = ScopedDateRangeRequest {
                date_range: DateRange { start: start.clone(), end: end.clone() },
                profile_id,
            };
            if let Err(e) =
                vault_core::intelligence::get_intelligence_primary_overview(vault, &scope)
            {
                errors.push(format!("primary: {e}"));
            }
            if let Err(e) =
                vault_core::intelligence::get_intelligence_secondary_overview(vault, &scope)
            {
                errors.push(format!("secondary: {e}"));
            }
        }
    }
    for d in [10, 30] {
        if let Err(e) = vault_core::get_day_insights(
            vault,
            &DayInsightsRequest { date: day(d), profile_id: None },
        ) {
            errors.push(format!("day: {e}"));
        }
    }
    errors
}

fn captured(vault: &Vault) -> (BTreeMap<String, BTreeSet<String>>, Vec<String>) {
    for db in [Db::Archive, Db::Intelligence] {
        vault.store().capture_query_plans(db, true).unwrap();
    }
    let errors = workload(vault);
    let mut plans = BTreeMap::<String, BTreeSet<String>>::new();
    for db in [Db::Archive, Db::Intelligence] {
        vault.store().capture_query_plans(db, false).unwrap();
        for p in vault.store().take_query_plans(db).unwrap() {
            let sql = p.sql.split_whitespace().collect::<Vec<_>>().join(" ");
            plans.entry(format!("{db:?} {sql}")).or_default().insert(p.steps.join(" / "));
        }
    }
    (plans, errors)
}

/// What a plan costs as far as its steps say: sorts, full scans (a constant row aside), and index
/// columns its searches constrain. The primary key and another index on the same leading columns
/// serve a statement equally well, and Turso may pick either; that is not a change.
fn cost(plans: &BTreeSet<String>) -> BTreeSet<(usize, usize, usize)> {
    plans
        .iter()
        .map(|plan| {
            let sorts = plan.matches("USE SORTER").count() + plan.matches("TEMP B-TREE").count();
            let scans = plan
                .split(" / ")
                .filter(|step| step.starts_with("SCAN ") && !step.starts_with("SCAN CONSTANT"))
                .count();
            (sorts, scans, plan.matches('?').count())
        })
        .collect()
}

#[test]
fn every_browsing_read_keeps_its_plan_after_reopening() {
    let root = tempfile::tempdir().unwrap();
    let config = AppConfig {
        initialized: true,
        git_enabled: false,
        archive_mode: ArchiveMode::Plaintext,
        insights_time_zone: Some("UTC".into()),
        ..AppConfig::default()
    };
    let paths = project_paths_with_root(root.path());
    std::fs::write(&paths.config_path, encode_config(&config, None).unwrap()).unwrap();
    let vault = Vault::open(project_paths_with_root(root.path()), config.clone(), None).unwrap();
    vault
        .store()
        .write(Db::Archive, Priority::Batch, |s| {
            s.execute("CREATE TABLE zz_tie(a,b,c,d,PRIMARY KEY(a,b,c))", ())?;
            s.execute("CREATE INDEX zz_tie_d ON zz_tie(a,b,d)", ())?;
            Ok(())
        })
        .unwrap();
    import(&vault, 0, 3_000);
    vault_core::run_core_intelligence(&vault, &CoreIntelligenceRebuildRequest::default()).unwrap();
    import(&vault, 25, 1_500);
    vault_core::run_core_intelligence(&vault, &CoreIntelligenceRebuildRequest::default()).unwrap();
    vault.search().cycle().unwrap();
    let tie_fresh = tie_plan(&vault);
    let (fresh, fresh_errors) = captured(&vault);
    drop(vault);
    let vault = Vault::open(project_paths_with_root(root.path()), config, None).unwrap();
    vault.search().cycle().unwrap();
    let tie_reopen = tie_plan(&vault);
    let (reopen, reopen_errors) = captured(&vault);
    assert_ne!(
        tie_fresh, tie_reopen,
        "the control no longer changes plan after reopening: Turso picks between tied indexes the \
         same way now, so the pins in agent-history's read_model::pinned can go"
    );
    assert!(
        fresh_errors.is_empty() && reopen_errors.is_empty(),
        "{fresh_errors:?} {reopen_errors:?}"
    );
    // A regex search reads in chunks sized by time, so its `IN (…)` lists differ run to run: only
    // the statements both sessions ran are compared.
    let both = reopen.keys().filter(|sql| fresh.contains_key(*sql)).count();
    let changed = reopen
        .iter()
        .filter(|(sql, after)| fresh.get(*sql).is_some_and(|before| cost(before) != cost(after)))
        .map(|(sql, after)| {
            format!("{sql}\n  new archive: {:?}\n  reopened:    {after:?}", fresh[sql])
        })
        .collect::<Vec<_>>();
    assert!(
        changed.is_empty(),
        "plans that cost more or less after reopening:\n{}",
        changed.join("\n")
    );
    assert!(both > 80, "the two sessions ran only {both} statements in common");
}
