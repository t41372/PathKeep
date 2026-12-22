//! Verify the queue lifecycle and Tasks contract through real desktop dispatch.
//! No HTTP bridge or external transport. Fixture URLs use the private-address rejection path.
use super::*;
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use vault_core::{ControlGate, Vault};
use vault_store::{Db, Priority, params};

struct Fixture {
    state: DevIpcBridgeState,
    _root: tempfile::TempDir,
    _guard: crate::test_support::EnvGuard,
}

fn save(config: &AppConfig) {
    let paths = vault_core::project_paths().unwrap();
    vault_core::save_config(&ControlGate::acquire(&paths), config).unwrap();
}

fn execute(v: &Vault, sql: &'static str) {
    v.store().write(Db::Intelligence, Priority::Batch, move |s| s.execute(sql, ())).unwrap();
}

impl Fixture {
    fn new() -> Self {
        Self::with_session(SessionState::default())
    }
    fn with_session(session: SessionState) -> Self {
        let guard = lock_env();
        let root = tempdir().unwrap();
        for (key, path) in [
            (PROJECT_ROOT_OVERRIDE_ENV, ""),
            (TEST_KEYRING_OVERRIDE_ENV, "keyring"),
            (CHROME_USER_DATA_OVERRIDE_ENV, "chrome"),
            ("CHB_FIREFOX_PROFILES_DIR", "firefox"),
            ("CHB_SAFARI_ROOT", "safari"),
            ("PATHKEEP_PLATFORM_TEST_SANDBOX_DIR", "os"),
        ] {
            unsafe {
                std::env::set_var(key, root.path().join(path));
            }
        }
        let mut config = test_config();
        config.ai.content_fetch_enabled = true;
        config.ai.job_queue_paused = true;
        save(&config);
        let state = DevIpcBridgeState::without_app(session, DEFAULT_DEV_IPC_BRIDGE_PORT);
        let v = state.session.vault().unwrap();
        state.session.wait_for_open_work();
        execute(&v, "DELETE FROM intelligence_jobs");
        v.store()
            .write(Db::Archive, Priority::Batch, |s| {
                for n in 1..=4 {
                    let url = format!("https://127.0.0.1/{n}");
                    s.execute("INSERT INTO pages(url,canonical_url) VALUES(?1,?1)", [url.clone()])?;
                    s.execute(
                        "INSERT INTO star(entity_kind,entity_key,starred_at) VALUES('url',?1,'')",
                        [url],
                    )?;
                }
                Ok(())
            })
            .unwrap();
        Self { state, _root: root, _guard: guard }
    }
    fn v(&self) -> Vault {
        self.state.session.vault().unwrap()
    }
    fn call(&self, command: &str, body: Value) -> Value {
        ready_block_on(dispatch_command(&self.state, command, body))
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    }
    fn queue(&self) {
        self.call("enqueue_content_fetch_working_set", json!({"limit":2}));
    }
    fn pause(&self, paused: bool) {
        let mut config = self.v().config().clone();
        config.ai.job_queue_paused = paused;
        save(&config);
    }
    fn group(&self, group: &str) -> Vec<Value> {
        let mut cursor = Value::Null;
        let mut rows = Vec::new();
        loop {
            let page = self.call(
                "list_background_tasks",
                json!({"request":{
                "kind":"browsing","group":group,"cursor":cursor,"limit":1}}),
            );
            rows.extend_from_slice(page["items"].as_array().unwrap());
            assert!(rows.len() < 20);
            cursor = page["nextCursor"].clone();
            if cursor.is_null() {
                return rows;
            }
        }
    }
    fn summary(&self) -> Value {
        self.call("get_task_summary", json!({"request":{}}))
    }
    fn wait_for_results(&self, count: usize) {
        let v = self.v();
        let start = Instant::now();
        loop {
            let settings = vault_core::content_fetch_settings(&v).unwrap();
            if settings.queued_jobs + settings.running_jobs == 0 {
                let records = v
                    .store()
                    .read(Db::Intelligence, |s| {
                        s.query_one("SELECT COUNT(*) FROM page_content_enrichments", (), |r| {
                            Ok(r.get::<i64>(0)?)
                        })
                    })
                    .unwrap();
                assert_eq!(records, count as i64);
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(3), "stalled {settings:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.state.session.close_vault();
    }
}

const ID: &str = "browsing:page-summaries";

#[test]
fn paused_running_and_rail_are_one_task() {
    let f = Fixture::new();
    f.queue();
    let waiting = f.group("waiting");
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0]["taskId"], ID);
    assert_eq!(waiting[0]["state"], "paused");
    assert_eq!(waiting[0]["pages"], json!({"left":4,"summarized":0,"unavailable":0}));
    assert_eq!(waiting[0]["commands"], json!(["cancel_page_summaries"]));
    assert_eq!(waiting[0]["nextAttemptAt"], Value::Null);
    assert_eq!(f.summary()["queuedCount"], 1);
    assert!(f.group("running").is_empty());
    f.pause(false);
    let running = f.group("running");
    assert_eq!(running.len(), 1);
    assert_eq!(running[0]["taskId"], ID);
    assert_eq!(running[0]["state"], "running");
    assert_eq!(running[0]["operation"], "content-fetch");
    assert_eq!(running[0]["nextAttemptAt"], Value::Null);
    assert_eq!(running[0]["commands"], json!(["cancel_page_summaries"]));
    assert_eq!(f.summary()["running"], json!(running));
    assert_eq!(f.summary()["queuedCount"], 0);
    assert!(f.group("waiting").is_empty());
}

#[test]
fn deferred_pages_still_run_and_report_earliest_deadline() {
    let f = Fixture::new();
    f.queue();
    let due = chrono::Utc::now() + chrono::Duration::seconds(600);
    f.v()
        .store()
        .write(Db::Intelligence, Priority::Batch, move |s| {
            s.execute("UPDATE intelligence_jobs SET scheduled_at=?1", [due.to_rfc3339()])
        })
        .unwrap();
    f.pause(false);
    let summary = f.summary();
    assert_eq!(summary["runningCount"], 1);
    let row = &summary["running"][0];
    assert_eq!(row["taskId"], ID);
    assert_eq!(row["waitingFor"], "site");
    assert!((row["nextAttemptAt"].as_i64().unwrap() - due.timestamp_millis()).abs() < 1500);
    assert_eq!(summary["queuedCount"], 0);
    assert!(f.group("today").is_empty());
}

#[test]
fn today_counts_outcomes_and_paginates_once() {
    let f = Fixture::new();
    f.queue();
    let v = f.v();
    for _ in 0..3 {
        assert!(vault_core::drain_one_content_fetch_job(&v).unwrap());
    }
    let midnight = chrono::Local::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_local_timezone(chrono::Local)
        .earliest()
        .unwrap()
        .to_utc();
    let first = midnight + chrono::Duration::seconds(1);
    let last = midnight + chrono::Duration::seconds(2);
    v.store()
        .write(Db::Intelligence, Priority::Batch, move |s| {
            s.execute(
                "UPDATE intelligence_jobs SET finished_at=?1,updated_at=?1 WHERE state='succeeded'",
                [(midnight - chrono::Duration::seconds(1)).to_rfc3339()],
            )?;
            for (n, at) in [(1, first), (2, last)] {
                let artifact = json!({"contentStored":true,"hasSummary":n==1}).to_string();
                s.execute(
                    "UPDATE intelligence_jobs SET finished_at=?1,updated_at=?1,artifact_json=?2
                 WHERE canonical_url=?3",
                    params![at.to_rfc3339(), artifact, format!("https://127.0.0.1/{n}")],
                )?;
            }
            s.execute(
                "UPDATE page_content_enrichments SET enrichment_summary='local text'
             WHERE canonical_url='https://127.0.0.1/1'",
                (),
            )?;
            Ok(())
        })
        .unwrap();
    assert!(f.group("today").is_empty());
    assert_eq!(f.group("waiting")[0]["pages"], json!({"left":1,"summarized":1,"unavailable":1}));
    f.call("cancel_page_summaries", json!({}));
    v.store().write(Db::Intelligence, Priority::Batch, move |s| {
        for offset in [-1,1] {
            let time = (last + chrono::Duration::seconds(offset)).to_rfc3339();
            s.execute(
                "INSERT INTO intelligence_jobs
                 (job_type,state,dedupe_key,payload_json,created_at,updated_at,scheduled_at,finished_at)
                 VALUES('full-rebuild','succeeded',?1,'{}',?2,?2,?2,?2)",
                params![offset.to_string(),time],
            )?;
        }
        Ok(())
    }).unwrap();
    let rows = f.group("today");
    assert_eq!(rows.len(), 3);
    let row = &rows[1];
    assert_eq!(row["taskId"], ID);
    assert_eq!(row.get("waitingFor"), Some(&Value::Null));
    assert_eq!(row["pages"], json!({"left":0,"summarized":1,"unavailable":1}));
    assert_eq!(row["at"], last.timestamp_millis());
    assert_eq!(row["endedAt"], row["at"]);
    assert_eq!(row["state"], "succeeded");
    assert_eq!(row["commands"], json!([]));
    assert_eq!(row["nextAttemptAt"], Value::Null);
    assert_eq!(row["attention"], false);
}

#[test]
fn insights_and_attention_exclude_all_fetch_states() {
    let f = Fixture::new();
    f.queue();
    let v = f.v();
    execute(
        &v,
        "UPDATE intelligence_jobs SET state='failed' WHERE canonical_url='https://127.0.0.1/1'",
    );
    execute(
        &v,
        "INSERT INTO intelligence_jobs
         (job_type,state,dedupe_key,payload_json,created_at,updated_at,scheduled_at)
         VALUES('full-rebuild','queued','keep','{}','2026-10-01T00:00:00Z','','')",
    );
    let runtime = vault_core::load_intelligence_runtime(&v).unwrap();
    assert_eq!(runtime.queue.queued, 1);
    assert_eq!(runtime.queue.failed, 0);
    assert_eq!(runtime.recent_jobs.len(), 1);
    let page = vault_core::list_intelligence_jobs(&v, None, 1).unwrap();
    assert_eq!(page.items[0].job_type, "full-rebuild");
    assert_eq!(page.next_cursor, None);
    assert_eq!(f.group("waiting").len(), 2);
    assert!(f.group("attention").is_empty());
    assert_eq!(f.summary()["attentionCount"], "0");
}

#[test]
fn disable_removes_waiting_only_and_enable_starts() {
    let f = Fixture::new();
    f.queue();
    let v = f.v();
    vault_core::drain_one_content_fetch_job(&v).unwrap();
    let mut settings = f.call("get_content_fetch_settings", json!({}));
    settings["enabled"] = json!(false);
    f.call("set_content_fetch_settings", json!({"settings":settings}));
    let off = f.call("get_content_fetch_settings", json!({}));
    assert_eq!(off["queuedJobs"], 0);
    assert_eq!(off["unavailablePages"], 1);
    f.pause(false);
    settings["enabled"] = json!(true);
    f.call("set_content_fetch_settings", json!({"settings":settings}));
    f.wait_for_results(4);
}

#[test]
fn cancel_while_claimed_then_queue_again() {
    let session = SessionState::default();
    let (claimed, ready) = mpsc::channel();
    let (go, release) = mpsc::channel();
    let release = Mutex::new(Some(release));
    vault_worker::data_kinds::backups::register_recovery_events(
        &session,
        Arc::new(move |_, _| {
            if std::thread::current().name() == Some("pathkeep-content-fetch-1")
                && let Some(wait) = release.lock().unwrap().take()
            {
                claimed.send(()).unwrap();
                let _ = wait.recv_timeout(Duration::from_secs(5));
            }
        }),
    );
    let f = Fixture::with_session(session);
    f.pause(false);
    f.queue();
    ready.recv_timeout(Duration::from_secs(4)).unwrap();
    let answer = ready_block_on(dispatch_command(&f.state, "cancel_page_summaries", json!({})));
    go.send(()).unwrap();
    assert!(answer.is_ok(), "{answer:?}");
    f.wait_for_results(0);
    assert!(f.v().config().ai.content_fetch_enabled);
    assert!(f.group("waiting").is_empty());
    f.queue();
    f.wait_for_results(4);
}

#[test]
fn resume_runs_past_an_internal_failure() {
    let f = Fixture::new();
    f.queue();
    execute(
        &f.v(),
        "UPDATE intelligence_jobs SET payload_json='{' WHERE canonical_url='https://127.0.0.1/1'",
    );
    let mut cfg = f.v().config().clone();
    cfg.ai.job_queue_paused = false;
    f.call("save_config", json!({"config":cfg}));
    f.wait_for_results(3);
}

#[test]
fn unlock_restarts_without_a_status_read() {
    let f = Fixture::new();
    f.queue();
    let v = f.v();
    let mut config = v.config().clone();
    config.ai.job_queue_paused = false;
    config.app_lock.enabled = true;
    vault_core::set_app_lock_passcode(
        &ControlGate::acquire(v.paths()),
        &mut config,
        &vault_core::SetAppLockPasscodeRequest { passcode: "123456".into(), recovery_hint: None },
    )
    .unwrap();
    vault_core::lock_app_session(v.paths(), &config, None).unwrap();
    f.call("unlock_app_session", json!({"request":{"passcode":"123456","useBiometric":false}}));
    f.wait_for_results(4);
}
