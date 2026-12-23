//! Cover the owner's visibility transitions, including a real local capture grant.
//! Only fixture setup touches the index. All searches go through the command paths.
use super::*;
use std::fs;
use vault_core::{AiCapability, ai::conversations};
use vault_layout::ArtifactId;

fn approved(f: &Fixture, padding: usize) {
    let root = f.temp.path().join("pi");
    fixtures::pi(&root, "/project", "old", &format!("savedneedle {}", "padding ".repeat(padding)));
    let request = enable_request(&review(f, &root, "pi"));
    let (_, run) = finished(f, |events| backups::enable(&f.session, request, events));
    assert_eq!(run["result"], "success");
    assert_eq!(
        to_value(kinds::list(&f.session).unwrap()).unwrap()["kinds"][1]["hasBackupSource"],
        true
    );
}

fn directory(f: &Fixture) -> std::path::PathBuf {
    f.paths().artifact_path(ArtifactId::AgentHistorySearch)
}

// The old commit has a valid watermark but no documents. Simply accepting
// its version would miss the saved conversation.
fn previous_build(f: &Fixture) {
    f.session.close_vault().unwrap();
    let index = tantivy::Index::open_in_dir(directory(f)).unwrap();
    let mut payload: Value =
        serde_json::from_str(&index.load_metas().unwrap().payload.unwrap()).unwrap();
    payload["version"] = json!(4);
    let mut writer =
        index.writer_with_num_threads::<tantivy::TantivyDocument>(1, 32 << 20).unwrap();
    writer.delete_all_documents().unwrap();
    let mut commit = writer.prepare_commit().unwrap();
    commit.set_payload(&payload.to_string());
    commit.commit().unwrap();
    writer.wait_merging_threads().unwrap();
}

fn records(f: &Fixture, query: &str) -> (bool, Value) {
    let mut stream =
        kinds::chats::search(&f.session, from_value(json!({"query":query})).unwrap()).unwrap();
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let mut preparing = false;
        while let Some(frame) = stream.next_frame().await {
            let p = &frame["payload"];
            match frame["type"].as_str().unwrap() {
                "progress" => preparing |= p["phase"] == "preparingIndex",
                "error" | "cancelled" => panic!("{query}: {frame}"),
                "finished" => return (preparing, p.clone()),
                _ => {}
            }
        }
        panic!("no terminal frame for {query}")
    })
}

fn found(f: &Fixture, query: &str) -> bool {
    let (waited, end) = records(f, query);
    assert_eq!(end["conversations"], 1, "{query}: {end}");
    assert_eq!(end["indexLag"], 0, "{query}: {end}");
    assert_eq!(end["complete"], true, "{query}: {end}");
    waited
}

#[test]
fn startup_with_approved_folders_waits_for_v4_without_another_backup() {
    let f = Fixture::new(true);
    approved(&f, 65536);
    previous_build(&f);
    fs::remove_dir_all(f.temp.path().join("pi")).unwrap();
    f.session.begin_startup();
    f.session.finish_startup().unwrap();
    assert!(found(&f, "savedneedle"));
}

#[test]
fn a_current_index_has_no_preparation_or_new_commit() {
    let f = Fixture::new(true);
    approved(&f, 0);
    f.session.close_vault().unwrap();
    let meta = directory(&f).join("meta.json");
    let before = fs::read(&meta).unwrap();
    f.session.background_vault().unwrap();
    assert!(!found(&f, "savedneedle"));
    assert_eq!(fs::read(meta).unwrap(), before);
}

#[test]
fn unlock_prepares_a_missing_index_with_approved_folders() {
    let f = Fixture::encrypted();
    approved(&f, 0);
    f.session.close_vault().unwrap();
    fs::remove_dir_all(directory(&f)).unwrap();
    f.session
        .open_password(f.paths(), load_config(&f.paths()).unwrap(), support::PASSWORD.into())
        .unwrap();
    found(&f, "savedneedle");
}

#[test]
fn restored_snapshot_is_searchable_with_the_existing_grant() {
    let f = Fixture::new(true);
    approved(&f, 0);
    let snapshot = f.root.join("raw-snapshots/maintenance/approved");
    vault_core::maintenance::snapshot(f.vault(), &snapshot).unwrap();
    vault_worker::run_full_archive_restore(
        &f.session,
        None,
        &vault_core::SnapshotRestoreRequest { snapshot_path: snapshot.display().to_string() },
    )
    .unwrap();
    assert_eq!(
        to_value(kinds::list(&f.session).unwrap()).unwrap()["kinds"][1]["hasBackupSource"],
        true
    );
    found(&f, "savedneedle");
}

#[test]
fn a_cut_off_replacement_resumes_with_the_grant() {
    let f = Fixture::new(true);
    approved(&f, 0);
    f.vault()
        .store()
        .write(vault_store::Db::AgentHistoryReadModel, vault_store::Priority::Interactive, |s| {
            s.execute("INSERT INTO ah_meta(key,value) VALUES('initial_search_pending','1')", ())?;
            Ok(())
        })
        .unwrap();
    f.session.close_vault().unwrap();
    fs::remove_dir_all(directory(&f)).unwrap();
    fs::create_dir(directory(&f)).unwrap();
    // Reopening alone must finish the replacement, even before the first query.
    let owner = f.session.background_vault().unwrap();
    let started = std::time::Instant::now();
    while owner
        .store()
        .read(vault_store::Db::AgentHistoryReadModel, |s| {
            s.query_one(
                "SELECT EXISTS(SELECT 1 FROM ah_meta WHERE key='initial_search_pending')",
                (),
                |r| Ok(r.get::<i64>(0)? != 0),
            )
        })
        .unwrap()
    {
        assert!(started.elapsed() < Duration::from_secs(10), "rebuild never finished");
        std::thread::sleep(Duration::from_millis(10));
    }
    found(&f, "savedneedle");
}

#[test]
fn a_reader_without_a_local_grant_still_upgrades() {
    let f = Fixture::new(true);
    approved(&f, 0);
    previous_build(&f);
    let mut config = load_config(&f.paths()).unwrap();
    config.capture_policy = Default::default();
    save_config(&ControlGate::acquire(&f.paths()), &config).unwrap();
    found(&f, "savedneedle");
}

#[test]
fn ask_can_be_the_first_reader() {
    first_page(AiCapability::Assistant);
}

#[test]
fn mcp_can_be_the_first_reader() {
    first_page(AiCapability::Mcp);
}

fn first_page(cap: AiCapability) {
    let f = Fixture::new(true);
    approved(&f, 0);
    let mut config = load_config(&f.paths()).unwrap();
    config.ai.enabled = true;
    config.ai.assistant_enabled = true;
    config.ai.mcp_enabled = true;
    config.agent_viewer.assistant_may_read = true;
    config.agent_viewer.mcp_may_read = true;
    save_config(&ControlGate::acquire(&f.paths()), &config).unwrap();

    previous_build(&f);
    let owner = f.session.background_vault().unwrap();
    let answer = conversations::search(
        &owner,
        cap,
        conversations::PassageSearch { query: "savedneedle".into(), limit: None, offset: None },
    )
    .unwrap();
    assert_eq!(answer.total, 1);
    assert!(answer.items[0].passage.contains("savedneedle"));
}

#[test]
fn backup_and_upgrade_publish_both_conversations() {
    let f = Fixture::new(true);
    approved(&f, 131072);
    previous_build(&f);
    fixtures::pi(&f.temp.path().join("pi"), "/project", "new", "freshneedle");
    f.session.background_vault().unwrap();
    // Start a backup while the owner is replacing the incompatible index.
    let (tx, rx) = mpsc::channel();
    backups::start(
        &f.session,
        from_value(json!({
            "scope":{"type":"kind","kind":"agent-history"},"requestId":uuid::Uuid::new_v4()
        }))
        .unwrap(),
        Arc::new(move |name, event| {
            if name == "pathkeep://kind-backup-finished" {
                let _ = tx.send(event);
            }
        }),
    )
    .unwrap();
    let (waiting, early) = records(&f, "savedneedle");
    assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap()["result"], "success");
    assert!(waiting);
    assert_eq!(early["conversations"], 1);
    found(&f, "savedneedle");
    found(&f, "freshneedle");
}

#[test]
fn a_pause_defers_catch_up_only_while_the_index_is_usable() {
    let f = Fixture::new(true);
    approved(&f, 0);
    fixtures::pi(&f.temp.path().join("pi"), "/project", "new", "freshneedle");
    let (tx, rx) = mpsc::channel();
    let session = f.session.clone();
    backups::start(
        &f.session,
        from_value(json!({
            "scope":{"type":"kind","kind":"agent-history"},"requestId":uuid::Uuid::new_v4()
        }))
        .unwrap(),
        Arc::new(move |name, event| {
            if name == "pathkeep://background-task-changed" && event["phase"] == "index" {
                let paused =
                    backups::control(&session, control(&event, "pause"), Arc::new(|_, _| {}))
                        .unwrap();
                tx.send(paused).unwrap();
            }
        }),
    )
    .unwrap();
    let paused = rx.recv_timeout(Duration::from_secs(15)).unwrap();
    assert_eq!(paused["task"]["actions"], json!(["cancel", "resume"]));
    let unchanged = || {
        let (waited, end) = records(&f, "freshneedle");
        assert!(!waited, "a usable paused index must serve immediately");
        assert_eq!(end["conversations"], 0, "{end}");
        assert!(end["indexLag"].as_u64().unwrap() > 0);
        assert_eq!(records(&f, "savedneedle").1["conversations"], 1);
        // A hit in the original title alone cannot prove the posts survived.
        assert_eq!(records(&f, "pianswerneedle").1["hits"], 1);
    };
    unchanged();
    // Switching to Agent-only also revisits visibility on this same owner.
    kinds::set_state(
        &f.session,
        kinds::SetState {
            kind: DataKind::Browsing,
            state: KindState::Paused,
            expected_policy_token: kinds::settings().unwrap().policy_token,
        },
        |_| {},
    )
    .unwrap();
    unchanged();
    f.session.close_vault().unwrap();
    f.session.background_vault().unwrap();
    unchanged();
    // An unusable index must be replaced from everything already saved.
    let rebuilt = || {
        found(&f, "freshneedle");
        found(&f, "savedneedle");
        assert_eq!(records(&f, "pianswerneedle").1["hits"], 2);
    };
    previous_build(&f);
    rebuilt();
    f.session.close_vault().unwrap();
    fs::remove_dir_all(directory(&f)).unwrap();
    rebuilt();
}

// A first save owns the producer before hidden conversations become readable.
// Hold it at the last step so waiting for that backup cannot make this test pass.
#[test]
fn granting_backup_access_makes_hidden_v4_history_searchable_during_capture() {
    let f = Fixture::new(true);
    approved(&f, 0);
    previous_build(&f);
    let mut config = load_config(&f.paths()).unwrap();
    config.capture_policy.agent_history = KindState::Off;
    config.capture_policy.explicitly_off = true;
    save_config(&ControlGate::acquire(&f.paths()), &config).unwrap();

    let next = f.temp.path().join("another");
    fixtures::pi(&next, "/project", "new", "freshneedle");
    let request = enable_request(&review(&f, &next, "pi"));
    let (tx, rx) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let wait = std::sync::Mutex::new(wait);
    backups::enable(
        &f.session,
        request,
        Arc::new(move |name, row| {
            if name == "pathkeep://background-task-changed"
                && row["phase"] == "index"
                && row["progress"]["unit"] == "files"
            {
                let _ = tx.send(row);
                let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(15));
            } else if name == "pathkeep://kind-backup-finished" {
                let _ = tx.send(row);
            }
        }),
    )
    .unwrap();
    assert_eq!(rx.recv_timeout(Duration::from_secs(15)).unwrap()["phase"], "index");
    assert_eq!(records(&f, "savedneedle").1["conversations"], 1);
    release.send(()).unwrap();
    assert_eq!(rx.recv_timeout(Duration::from_secs(15)).unwrap()["result"], "success");
    found(&f, "savedneedle");
    found(&f, "freshneedle");
}

#[test]
fn stopping_a_waiting_backup_leaves_the_upgrade_running() {
    let f = Fixture::new(true);
    approved(&f, 262144);
    previous_build(&f);
    fixtures::pi(&f.temp.path().join("pi"), "/project", "new", "freshneedle");
    let owner = f.session.background_vault().unwrap();
    // Wait for the index writer to record its intent under the publication lock.
    let building = || {
        owner
            .store()
            .read(vault_store::Db::AgentHistoryReadModel, |s| {
                s.query_one(
                    "SELECT EXISTS(SELECT 1 FROM ah_meta WHERE key='initial_search_pending')",
                    (),
                    |r| Ok(r.get::<i64>(0)? != 0),
                )
            })
            .unwrap()
    };
    let started = std::time::Instant::now();
    while !building() {
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    let (tx, rx) = mpsc::channel();
    backups::start(
        &f.session,
        from_value(json!({
            "scope":{"type":"kind","kind":"agent-history"},"requestId":uuid::Uuid::new_v4()
        }))
        .unwrap(),
        Arc::new(move |name, event| {
            if name == "pathkeep://kind-backup-finished" {
                let _ = tx.send(event);
            }
        }),
    )
    .unwrap();
    let tasks =
        backups::tasks(&f.session, from_value(json!({"group":"running","limit":10})).unwrap())
            .unwrap();
    let stop = std::time::Instant::now();
    backups::control(&f.session, control(&tasks["items"][0], "cancel"), Arc::new(|_, _| {}))
        .unwrap();
    let acknowledged = stop.elapsed();
    let done = rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let elapsed = stop.elapsed();
    let still_building = building();
    eprintln!(
        "Stop returned after {acknowledged:?}, backup ended after {elapsed:?}, rebuild pending: {still_building}"
    );
    assert_eq!(done["result"], "interrupted");
    assert_eq!(done["reasonCodes"], json!(["cancelled"]));
    assert!(still_building, "Stop waited for the rebuild");
    found(&f, "savedneedle");
    assert_eq!(records(&f, "freshneedle").1["conversations"], 0);
}
