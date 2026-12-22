//! Regression tests for pre-cap queues. Observe transactions and service real
//! foreground requests between them. Timings belong in the separate measurements.
use super::*;
use crate::data_kinds::{Empty, backups};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, mpsc};
use vault_core::intelligence_runtime::next_queued_content_fetch_job;

const OLD: i64 = KEEP + 3400;
const KEEP: i64 = vault_core::PAGE_SUMMARY_LIMIT as i64;

fn old_pages(v: &Vault, n: i64) {
    v.store()
        .write(Db::Intelligence, Priority::Batch, move |s| {
            let mut insert = s.prepare(
                "INSERT INTO intelligence_jobs
             (job_type,plugin_id,state,priority,dedupe_key,canonical_url,payload_json,
              created_at,scheduled_at,updated_at)
             VALUES('content-fetch','content-fetch','queued',?1,?2,?3,?4,
                    '2026-10-17T00:00:00Z','2026-10-17T00:00:00Z','2026-10-17T00:00:00Z')",
            )?;
            for id in 1..=n {
                let url = format!("https://127.0.0.2/{id}");
                let payload = json!({"url":url}).to_string();
                insert.execute(params![-id, format!("content-fetch:{url}"), url, payload])?;
            }
            Ok(())
        })
        .unwrap();
}

fn physical(v: &Vault) -> i64 {
    v.store()
        .read(Db::Intelligence, |s| {
            s.query_one(
                "SELECT COUNT(*) FROM intelligence_jobs WHERE job_type='content-fetch'
         AND state IN ('queued','awaiting_archive')",
                (),
                |r| Ok(r.get(0)?),
            )
        })
        .unwrap()
}

fn group(session: &VaultSession, name: &str) -> Vec<Value> {
    let request = json!({"kind":"browsing","group":name,"limit":20});
    let page = backups::tasks(session, serde_json::from_value(request).unwrap()).unwrap();
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["operation"] == "content-fetch")
        .cloned()
        .collect()
}

fn invisible(session: &VaultSession, v: &Vault) {
    assert!(group(session, "running").is_empty());
    assert!(group(session, "waiting").is_empty());
    let rail = backups::task_summary(session, Empty {}).unwrap();
    assert!(rail["running"].as_array().unwrap().iter().all(|r| r["operation"] != "content-fetch"));
    assert_eq!(content_fetch_settings(v).unwrap().queued_jobs, 0);
    assert_eq!(next_queued_content_fetch_job(v).unwrap(), None);
}

fn disabled(v: &Vault) {
    let mut cfg = v.config().clone();
    cfg.ai.content_fetch_enabled = false;
    cfg.ai.job_queue_paused = false;
    save(&cfg);
}

#[test]
fn owner_open_does_not_trim_or_sort_the_queue() {
    let (_guard, _root, session, v) = setup();
    old_pages(&v, OLD);
    let paths = v.paths().clone();
    let config = v.config().clone();
    session.close_vault().unwrap();
    drop(v);
    drop(session);
    let reopened = Vault::open(paths, config, None).unwrap();
    assert_eq!(physical(&reopened), OLD + 1);
    assert_eq!(core_content_fetch_settings(&reopened).unwrap().queued_jobs, KEEP as usize);
    reopened.close().unwrap();
}

#[test]
fn switched_off_reopen_preserves_today_and_clears_pending() {
    let (_guard, _root, session, v) = setup();
    assert!(drain_one_content_fetch_job(&v).unwrap());
    offer(&v, "missing");
    assert!(drain_one_content_fetch_job(&v).unwrap());
    old_pages(&v, 51);
    disabled(&v);
    session.close_vault().unwrap();
    drop(v);
    drop(session);
    let new = VaultSession::default();
    let reopened = new.vault().unwrap();
    invisible(&new, &reopened);
    new.wait_for_open_work();
    assert_eq!(physical(&reopened), 0);
    assert_eq!(group(&new, "today")[0]["pages"]["unavailable"], 1);
    assert_eq!(content_fetch_settings(&reopened).unwrap().unavailable_pages, 1);
    new.close_vault().unwrap();
}

#[test]
fn restore_uses_the_saved_switch_and_cleans_an_off_snapshot() {
    for incoming in [true, false] {
        let (_guard, _root, session, v) = setup();
        let files = tempfile::tempdir().unwrap();
        unsafe {
            std::env::set_var("CHB_TEST_KEYRING_DIR", files.path().join("keys"));
        }
        old_pages(&v, 51);
        let mut source = v.config().clone();
        source.ai.content_fetch_enabled = incoming;
        save(&source);
        let v = v.with_config(source.clone());
        let mut destination = source;
        destination.ai.content_fetch_enabled = !incoming;
        let path = files.path().join("snapshot");
        vault_core::maintenance::snapshot(&v, &path).unwrap();
        save(&destination);
        let restored =
            vault_core::maintenance::restore_snapshot(&v, &path, None, Default::default()).unwrap();
        session.install_archive(restored, None, crate::KeychainAfterInstall::AsSaved).unwrap();
        let installed = session.vault().unwrap();
        assert_eq!(installed.config().ai.content_fetch_enabled, incoming);
        if !incoming {
            invisible(&session, &installed);
        }
        session.wait_for_open_work();
        if !incoming {
            assert_eq!(physical(&installed), 0);
        }
        session.close_vault().unwrap();
    }
}

#[test]
fn move_import_uses_the_incoming_switch() {
    for incoming in [true, false] {
        let (_guard, _root, session, v) = setup();
        let files = tempfile::tempdir().unwrap();
        unsafe {
            std::env::set_var("CHB_TEST_KEYRING_DIR", files.path().join("keys"));
        }
        let mut source = v.config().clone();
        source.ai.content_fetch_enabled = incoming;
        save(&source);
        let v = v.with_config(source.clone());
        let mut destination = source;
        destination.ai.content_fetch_enabled = !incoming;
        let path = files.path().join("incoming.pathkeep");
        let password = "fixture password";
        vault_core::migration::native::export(&v, &path, password, Default::default(), |_| {})
            .unwrap();
        save(&destination);
        let options = vault_core::ApplyImportOptions {
            confirm_overwrite: true,
            source_archive_key: Some(password.into()),
        };
        let (_, installed) = vault_core::migration::native::import(
            v.paths(),
            Some(&v),
            None,
            &path,
            &options,
            Default::default(),
        )
        .unwrap();
        session
            .install_archive(installed, Some(password.into()), crate::KeychainAfterInstall::AsSaved)
            .unwrap();
        let opened = session.vault().unwrap();
        assert_eq!(opened.config().ai.content_fetch_enabled, incoming);
        session.wait_for_open_work();
        invisible(&session, &opened);
        session.close_vault().unwrap();
    }
}

// Count physical deletions after commits. Block the first cleanup batch at the
// notification, outside the writer, to exercise the reads before cleanup ends.
struct Batches {
    first: mpsc::Receiver<i64>,
    counts: mpsc::Receiver<i64>,
    resume: mpsc::Sender<()>,
    sizes: Arc<Mutex<Vec<i64>>>,
}

fn observe(session: &Arc<VaultSession>, original: i64) -> Batches {
    let weak = Arc::downgrade(session);
    let (send, first) = mpsc::channel();
    let (count, counts) = mpsc::channel();
    let (resume, receive) = mpsc::channel();
    let gate = Mutex::new(Some(receive));
    let sizes = Arc::new(Mutex::new(Vec::new()));
    let captured = sizes.clone();
    let previous = Mutex::new(original);
    let caller = std::thread::current().id();
    backups::register_recovery_events(
        session,
        Arc::new(move |event, _| {
            if event != "pathkeep://background-tasks-changed" {
                return;
            }
            let Some(v) = weak.upgrade().and_then(|s| s.current_vault()) else {
                return;
            };
            let now = physical(&v);
            let removed = std::mem::replace(&mut *previous.lock().unwrap(), now) - now;
            if removed <= 0 {
                return;
            }
            captured.lock().unwrap().push(removed);
            let _ = count.send(now);
            if std::thread::current().id() != caller
                && let Some(release) = gate.lock().unwrap().take()
            {
                let _ = send.send(now);
                let _ = release.recv_timeout(Duration::from_secs(30));
            }
        }),
    );
    Batches { first, resume, sizes, counts }
}

#[test]
fn cleanup_yields_preserves_reselected_pages_and_resumes_after_close() {
    let (_guard, _root, old, v) = setup();
    old_pages(&v, OLD);
    // Only this old URL is in the working set. Its dead row is at the far end.
    v.store()
        .write(Db::Archive, Priority::Interactive, |s| {
            let url = format!("https://127.0.0.2/{OLD}");
            s.execute("INSERT INTO pages(url,canonical_url) VALUES(?1,?1)", [url.clone()])?;
            s.execute(
                "INSERT INTO star(entity_kind,entity_key,starred_at) VALUES('url',?1,'')",
                [url],
            )?;
            Ok(())
        })
        .unwrap();
    old.close_vault().unwrap();
    drop(v);
    drop(old);
    let session = Arc::new(VaultSession::default());
    let batches = observe(&session, OLD + 1);
    let opened = session.vault().unwrap();
    let left = batches.first.recv_timeout(Duration::from_secs(5)).expect("no background deletion");
    assert!(left > KEEP);
    assert_eq!(group(&session, "waiting")[0]["pages"]["left"], 1);
    assert_eq!(content_fetch_settings(&opened).unwrap().queued_jobs, 1);
    assert!(next_queued_content_fetch_job(&opened).unwrap().unwrap() > OLD + 1);
    // Foreground writes and fetches can proceed between cleanup commits.
    opened
        .store()
        .write(Db::Archive, Priority::Interactive, |s| {
            s.execute("INSERT INTO archive_meta(name,value) VALUES('fixture','done')", ())
        })
        .unwrap();
    assert!(drain_one_content_fetch_job(&opened).unwrap());
    assert_eq!(content_fetch_settings(&opened).unwrap().queued_jobs, 0);
    session.close_vault().unwrap();
    batches.resume.send(()).unwrap();
    session.wait_for_open_work();
    drop(opened);
    drop(session);
    let session = Arc::new(VaultSession::default());
    let resumed = observe(&session, left - 1);
    drop(resumed.resume);
    let v = session.vault().unwrap();
    session.wait_for_open_work();
    assert_eq!(physical(&v), 0);
    assert_eq!(content_fetch_settings(&v).unwrap().unavailable_pages, 1);
    for sizes in [&batches.sizes, &resumed.sizes] {
        let sizes = sizes.lock().unwrap();
        assert!(!sizes.is_empty() && sizes.iter().all(|n| *n <= 512), "{sizes:?}");
    }
    session.close_vault().unwrap();
}

#[test]
fn off_and_cancel_hide_the_tail_before_returning() {
    for off in [true, false] {
        let (_guard, _root, session, v) = setup();
        old_pages(&v, OLD);
        let session = Arc::new(session);
        let batches = observe(&session, OLD + 1);
        if off {
            let mut settings = content_fetch_settings(&v).unwrap();
            settings.enabled = false;
            set_content_fetch_settings(&v, &settings).unwrap();
        } else {
            cancel_page_summaries(&v).unwrap();
        }
        assert!(batches.sizes.lock().unwrap().iter().all(|n| *n <= 512));
        let left = batches.first.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(left > 0);
        let current = session.vault().unwrap();
        invisible(&session, &current);
        if !off {
            offer(&current, "fresh");
            assert_eq!(content_fetch_settings(&current).unwrap().queued_jobs, 1);
        }
        batches.resume.send(()).unwrap();
        let expected = i64::from(!off);
        while physical(&current) > expected {
            batches.counts.recv_timeout(Duration::from_secs(10)).expect("cleanup stopped");
        }
        assert_eq!(physical(&current), expected);
        session.close_vault().unwrap();
    }
}

#[test]
fn task_reads_skip_the_unranked_tail() {
    let (_guard, _root, session, v) = setup();
    old_pages(&v, OLD);
    v.store().capture_query_plans(Db::Intelligence, true).unwrap();
    let waiting = group(&session, "waiting");
    for name in ["running", "today", "attention"] {
        group(&session, name);
    }
    backups::task_summary(&session, Empty {}).unwrap();
    let settings = content_fetch_settings(&v).unwrap();
    let _ = next_queued_content_fetch_job(&v).unwrap();
    let plans = v.store().take_query_plans(Db::Intelligence).unwrap();
    assert!(!plans.is_empty());
    for plan in plans {
        for step in &plan.steps {
            assert!(!step.starts_with("SCAN intelligence_jobs"), "{step}: {}", plan.sql);
        }
    }
    assert_eq!(waiting[0]["pages"]["left"], KEEP);
    assert_eq!(settings.queued_jobs, KEEP as usize);
    session.close_vault().unwrap();
}

fn takeout(v: &Vault, offset: i64, paths: &[&str]) {
    let folder = tempfile::tempdir().unwrap();
    let rows = paths
        .iter()
        .enumerate()
        .map(|(i, path)| {
            json!({
                "url":format!("https://127.0.0.3/{path}"),"title":"Fixture",
                "time_usec":1_777_680_000_000_000_i64+offset+i as i64*1_000_000
            })
        })
        .collect::<Vec<_>>();
    std::fs::create_dir(folder.path().join("Chrome")).unwrap();
    std::fs::write(
        folder.path().join("Chrome/BrowserHistory.json"),
        json!({"Browser History":rows}).to_string(),
    )
    .unwrap();
    let request = vault_core::TakeoutRequest {
        source_path: folder.path().display().to_string(),
        dry_run: false,
    };
    let result = crate::archive_flows::import_takeout_source(v, None, &request).unwrap();
    assert!(result.imported_items > 0);
}

#[test]
fn cancellation_survives_restart_but_revisited_pages_come_back() {
    let (_guard, _root, session, v) = setup();
    takeout(&v, 0, &["stay-out", "return"]);
    enqueue_content_fetch_working_set(&v, 10).unwrap();
    cancel_page_summaries(&v).unwrap();
    vault_core::finish_page_summary_backlog(&v).unwrap();
    session.close_vault().unwrap();
    drop(v);
    drop(session);
    let session = VaultSession::default();
    let v = session.vault().unwrap();
    session.wait_for_open_work();
    invisible(&session, &v);
    takeout(&v, 30_000_000, &["return", "new", "return"]);
    assert_eq!(
        group(&session, "waiting").first().map(|row| row["pages"]["left"].clone()),
        Some(json!(2))
    );
    assert_eq!(content_fetch_settings(&v).unwrap().queued_jobs, 2);
    assert!(drain_one_content_fetch_job(&v).unwrap());
    let first = v
        .store()
        .read(Db::Intelligence, |s| {
            s.query_one(
                "SELECT canonical_url FROM intelligence_jobs WHERE state='succeeded'",
                (),
                |r| Ok(r.get::<String>(0)?),
            )
        })
        .unwrap();
    assert_eq!(first, "https://127.0.0.3/return");
    assert!(drain_one_content_fetch_job(&v).unwrap());
    assert!(!drain_one_content_fetch_job(&v).unwrap());
    enqueue_content_fetch_working_set(&v, 10).unwrap();
    assert_eq!(group(&session, "waiting")[0]["pages"]["left"], 1);
    session.close_vault().unwrap();
}

#[test]
fn idle_open_skips_selection_but_a_legacy_archive_starts_it() {
    let (_guard, _root, session, v) = setup();
    // A version with a trimmed, empty queue has no continuation metadata.
    v.store()
        .write(Db::Intelligence, Priority::Batch, |s| {
            s.execute("DELETE FROM intelligence_jobs", ())
        })
        .unwrap();
    v.store().write(Db::Archive,Priority::Batch,|s|s.execute(
        "INSERT INTO star(entity_kind,entity_key,starred_at) VALUES('url','https://127.0.0.1/one','')",())).unwrap();
    open_page_summaries(&v);
    assert_eq!(content_fetch_settings(&v).unwrap().queued_jobs, 1);
    assert!(drain_one_content_fetch_job(&v).unwrap());
    assert!(!drain_one_content_fetch_job(&v).unwrap());
    for db in [Db::Archive, Db::Intelligence] {
        v.store().capture_query_plans(db, true).unwrap();
    }
    open_page_summaries(&v);
    for db in [Db::Archive, Db::Intelligence] {
        for plan in v.store().take_query_plans(db).unwrap() {
            assert!(!plan.sql.contains("search_document_profiles"), "{}", plan.sql);
        }
    }
    invisible(&session, &v);
    session.close_vault().unwrap();
}

#[test]
fn one_task_spans_the_empty_batch_boundary() {
    let (_guard, _root, session, v) = setup();
    v.store()
        .write(Db::Archive, Priority::Batch, |s| {
            for n in 0..KEEP + 5 {
                let url = format!("https://127.0.1.{}/{n}", 1 + n % 20);
                s.execute("INSERT INTO pages(url,canonical_url) VALUES(?1,?1)", [url.clone()])?;
                s.execute(
                    "INSERT INTO star(entity_kind,entity_key,starred_at) VALUES('url',?1,'')",
                    [url],
                )?;
            }
            Ok(())
        })
        .unwrap();
    // "Fetch now" and Settings say as many as the task does, not one batch.
    assert_eq!(enqueue_content_fetch_working_set(&v, 512).unwrap() as i64, KEEP + 5);
    assert_eq!(content_fetch_settings(&v).unwrap().queued_jobs as i64, KEEP + 5);
    assert_eq!(group(&session, "waiting")[0]["pages"]["left"], KEEP + 5);
    v.store().write(Db::Intelligence,Priority::Batch,|s|s.execute(
        "UPDATE intelligence_jobs SET state='failed',finished_at=?1,updated_at=?1 WHERE state='queued'",
        [chrono::Utc::now().to_rfc3339()])).unwrap();
    let mut cfg = v.config().clone();
    cfg.ai.job_queue_paused = false;
    save(&cfg);
    assert_eq!(group(&session, "running")[0]["pages"]["left"], 5);
    assert!(group(&session, "today").is_empty());
    session.close_vault().unwrap();
    drop(v);
    drop(session);
    let new = VaultSession::default();
    let v = new.vault().unwrap();
    new.wait_for_open_work();
    wait_for_exit();
    assert_eq!(content_fetch_settings(&v).unwrap().unavailable_pages, 5);
    assert_eq!(group(&new, "today")[0]["pages"]["left"], 0);
    new.close_vault().unwrap();
}

#[test]
fn connection_wait_is_visible_and_pause_hides_the_deadline() {
    let (_guard, _root, session, v) = setup();
    let when = (chrono::Utc::now() + chrono::Duration::seconds(60)).to_rfc3339();
    v.store().write(Db::Intelligence,Priority::Batch,move|s|s.execute(
        r#"UPDATE intelligence_jobs SET artifact_json='{"waitingFor":"connection"}',scheduled_at=?1 WHERE state='queued'"#,[when])).unwrap();
    let row = &group(&session, "waiting")[0];
    assert_eq!(row.get("waitingFor"), Some(&Value::Null));
    let mut cfg = v.config().clone();
    cfg.ai.job_queue_paused = false;
    save(&cfg);
    let row = &group(&session, "running")[0];
    assert_eq!(row["waitingFor"], "connection");
    assert!(row["nextAttemptAt"].is_number());
    session.close_vault().unwrap();
}
