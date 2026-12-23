//! Check open, wake and status side effects on the real worker pool.
//! Private IP fixture pages are rejected before transport. No network is involved.
use super::*;
use crate::{VaultSession, tests::lock_env};
use std::time::{Duration, Instant};
use vault_core::{ControlGate, Vault};
use vault_store::{Db, Priority, params};

fn save(config: &AppConfig) {
    vault_core::save_config(&ControlGate::acquire(&vault_core::project_paths().unwrap()), config)
        .unwrap();
}

fn setup() -> (crate::tests::EnvGuard, tempfile::TempDir, VaultSession, Vault) {
    let guard = lock_env();
    let root = tempfile::tempdir().unwrap();
    unsafe {
        std::env::set_var("CHB_PROJECT_ROOT", root.path());
    }
    let mut cfg = crate::tests::initialized_config();
    cfg.ai.content_fetch_enabled = true;
    cfg.ai.job_queue_paused = true;
    save(&cfg);
    let session = VaultSession::default();
    let v = session.vault().unwrap();
    session.wait_for_open_work();
    v.store()
        .write(Db::Archive, Priority::Batch, |s| {
            s.execute(
                "INSERT INTO pages(url,canonical_url) VALUES(?1,?1)",
                ["https://127.0.0.1/one"],
            )
        })
        .unwrap();
    offer(&v, "one");
    (guard, root, session, v)
}

fn offer(v: &Vault, path: &str) {
    content_fetch_now(
        v,
        &ContentFetchNowRequest {
            url: format!("https://127.0.0.1/{path}"),
            history_id: None,
            profile_id: None,
            title: None,
        },
    )
    .unwrap();
}

fn wait_for_exit() {
    let start = Instant::now();
    while CONTENT_FETCH_WORKERS.active() > 0 {
        assert!(start.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn status_only_observes() {
    let (_guard, _root, session, v) = setup();
    let mut cfg = v.config().clone();
    cfg.ai.job_queue_paused = false;
    save(&cfg);
    assert_eq!(content_fetch_settings(&v).unwrap().queued_jobs, 1);
    wait_for_exit();
    assert_eq!(core_content_fetch_settings(&v).unwrap().queued_jobs, 1);
    session.close_vault().unwrap();
}

#[test]
fn open_drains_without_status() {
    let (_guard, _root, session, v) = setup();
    let mut cfg = v.config().clone();
    session.close_vault().unwrap();
    drop(v);
    drop(session);
    cfg.ai.job_queue_paused = false;
    save(&cfg);
    let session = VaultSession::default();
    session.begin_startup();
    let v = session.finish_startup().unwrap();
    session.wait_for_open_work();
    wait_for_exit();
    assert_eq!(core_content_fetch_settings(&v).unwrap().queued_jobs, 0);
    session.close_vault().unwrap();
}

#[test]
fn new_work_interrupts_a_deferred_wait() {
    let (_guard, _root, session, v) = setup();
    let due = (chrono::Utc::now() + chrono::Duration::seconds(120)).to_rfc3339();
    v.store()
        .write(Db::Intelligence, Priority::Batch, move |s| {
            s.execute(
                "UPDATE intelligence_jobs SET scheduled_at=?1 WHERE job_type='content-fetch'",
                [due],
            )
        })
        .unwrap();
    let mut cfg = v.config().clone();
    cfg.ai.job_queue_paused = false;
    save(&cfg);
    maybe_spawn_content_fetch_drain(&v, &cfg);
    std::thread::sleep(Duration::from_millis(150));
    offer(&v, "missing");
    let start = Instant::now();
    while core_content_fetch_settings(&v).unwrap().queued_jobs == 2
        && start.elapsed() < Duration::from_secs(2)
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    let queued = core_content_fetch_settings(&v).unwrap().queued_jobs;
    crate::job_runtime::stop_all_background_work();
    wait_for_exit();
    assert_eq!(queued, 1);
    session.close_vault().unwrap();
}

#[test]
fn paused_archive_replaces_legacy_fetches_from_the_archive() {
    let (_guard, _root, session, v) = setup();
    assert!(drain_one_content_fetch_job(&v).unwrap());
    v.store()
        .write(Db::Intelligence, Priority::Batch, |s| {
            for id in 1..=2020_i64 {
                let url = format!("http://old.example/{id}");
                let payload = serde_json::json!({"url":url}).to_string();
                s.execute(
                    "INSERT INTO intelligence_jobs
                 (job_type,plugin_id,state,priority,dedupe_key,canonical_url,
                  payload_json,created_at,updated_at,scheduled_at)
                 VALUES('content-fetch','content-fetch','queued',?1,?2,?3,?4,
                        '2026-10-18T06:15:00Z','','')",
                    params![-id, format!("fetch-{id}"), url, payload],
                )?;
            }
            s.execute(
                "INSERT INTO intelligence_jobs
             (job_type,state,dedupe_key,payload_json,created_at,updated_at,scheduled_at)
             VALUES('full-rebuild','queued','untouched','{}','','','')",
                (),
            )?;
            Ok(())
        })
        .unwrap();
    session.close_vault().unwrap();
    drop(v);
    drop(session);
    let session = VaultSession::default();
    let v = session.vault().unwrap();
    session.wait_for_open_work();
    let actual = v
        .store()
        .read(Db::Intelligence, |s| {
            s.query_one(
                "SELECT COUNT(*),COALESCE(MAX(priority),0),(SELECT COUNT(*) FROM page_content_enrichments),
        (SELECT COUNT(*) FROM intelligence_jobs WHERE dedupe_key='untouched' AND state='queued')
        FROM intelligence_jobs WHERE job_type='content-fetch' AND state='queued'",
                (),
                |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?, r.get::<i64>(2)?, r.get::<i64>(3)?)),
            )
        })
        .unwrap();
    assert_eq!(actual, (0, 0, 1, 1));
    session.close_vault().unwrap();
}

mod backlog;
