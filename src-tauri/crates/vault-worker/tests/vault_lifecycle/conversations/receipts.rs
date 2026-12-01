//! Place a real, dismissed partial attempt beside the native corpus. Archive
//! operations must preserve its selection and history, including on a device
//! where the copied descriptor grants no access.
use super::*;
use serde_json::{from_value, json};
use vault_worker::data_kinds::{self as kinds, backups, preview};

pub(super) fn seed(f: &Fixture) -> String {
    let folder = f.sandbox.path().join("empty-claude-profile");
    fs::create_dir(&folder).unwrap();
    seed_from(f, "claude-code", &folder);
    fingerprint(&f.vault())
}

fn seed_from(f: &Fixture, tool: &str, folder: &std::path::Path) {
    let task = enable_from(f, tool, folder);
    dismiss_task(f, &task);
}

fn enable_from(f: &Fixture, tool: &str, folder: &std::path::Path) -> serde_json::Value {
    let folder = folder.canonicalize().unwrap();
    let mut frames = preview::start(
        &f.session,
        from_value(json!({"purpose":"enable","pickedFolder":{"tool":tool,"path":folder}})).unwrap(),
    )
    .unwrap();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let p = rt.block_on(async {
        loop {
            let frame = frames.next_frame().await.unwrap();
            if frame["type"] == "finished" {
                break frame["payload"].clone();
            }
        }
    });
    let (tx, rx) = std::sync::mpsc::channel();
    let receipt=backups::enable(&f.session,from_value(json!({"previewId":p["previewId"],"selectedRootIds":[p["rows"][0]["rootId"]],
        "expectedPolicyToken":kinds::settings().unwrap().policy_token,"readGit":false,"requestId":uuid::Uuid::new_v4().to_string()})).unwrap(),
        Arc::new(move |name,_|{if name=="pathkeep://kind-backup-finished"{let _=tx.send(());}})).unwrap();
    rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
    let tasks =
        backups::tasks(&f.session, from_value(json!({"group":"attention","limit":1})).unwrap())
            .unwrap();
    let row = &tasks["items"][0];
    assert_eq!(row["taskId"], receipt["firstSave"]["taskId"]);
    row.clone()
}

fn dismiss_task(f: &Fixture, row: &serde_json::Value) {
    let mut command = json!({"action":"dismiss","taskId":row["taskId"],"expectedToken":row["snapshotToken"],"requestId":uuid::Uuid::new_v4().to_string()});
    if let Some(notice) = row["formatNotices"].get(0) {
        command["action"] = json!("dismiss-notice");
        command["notice"] = notice.clone();
    }
    let dismissed =
        backups::control(&f.session, from_value(command).unwrap(), Arc::new(|_, _| {})).unwrap();
    assert_eq!(dismissed["task"]["attention"], false);
}

pub(super) fn fingerprint(vault: &Vault) -> String {
    let values =
        vault
            .store()
            .read(vault_store::Db::AgentHistoryEvidence, |tx| {
                tx.query_one(
        "SELECT d.task_id,d.request_id,d.request_hash,d.scope_json,s.id,s.descriptor_json,
         r.public_id,r.status,a.request_id,a.request_hash,a.decision,d.acknowledged,s.first_task_id
         FROM ah_desktop_backups d JOIN ah_capture_selections s ON d.selection_id=s.id
         JOIN ah_backup_runs r ON r.id=d.run_id JOIN ah_backup_deliveries a ON a.task_id=d.task_id
         WHERE d.trigger='enable' AND a.decision='dismiss'",(),|r|{
            let mut values=Vec::new();for i in 0..11{values.push(r.get::<String>(i)?);}
            assert_eq!(r.get::<i64>(11)?,1);
            assert_eq!(r.get::<String>(12)?,values[0]);
            Ok(values)
         })
            })
            .unwrap();
    vault_core::utils::sha256_hex(&serde_json::to_vec(&values).unwrap())
}

#[test]
fn retained_notes_and_dismissed_format_version_survive_archive_installation() {
    let f = Fixture::new(false);
    let root = f.sandbox.path().join("future-pi");
    fs::create_dir_all(root.join("sessions")).unwrap();
    fs::write(
        root.join("sessions/one.jsonl"),
        br#"{"type":"session","id":"future","version":999,"cwd":"/project"}
"#,
    )
    .unwrap();
    seed_from(&f, "pi", &root);
    let check = |v: &Vault| {
        let fact = v
            .store()
            .read(vault_store::Db::AgentHistoryEvidence, |s| {
                s.query_one(
                    "SELECT n.subject,n.code,c.seen,c.fresh,f.version,f.dismissed
             FROM ah_format_notices f JOIN ah_run_notes o ON o.run_id=f.run_id
             JOIN ah_capture_notes n ON n.id=o.note_id
             JOIN ah_run_note_counts c ON c.run_id=o.run_id AND c.code=n.code
             WHERE c.version=f.version AND c.tool=f.tool",
                    (),
                    |r| {
                        Ok((
                            r.get::<String>(0)?,
                            r.get::<String>(1)?,
                            r.get::<i64>(2)?,
                            r.get::<i64>(3)?,
                            r.get::<String>(4)?,
                            r.get::<i64>(5)?,
                        ))
                    },
                )
            })
            .unwrap();
        assert_eq!(
            fact,
            ("sessions/one.jsonl".into(), "pi-unsupported-version".into(), 1, 1, "999".into(), 1)
        );
    };
    check(&f.vault());
    f.rekey(ArchiveMode::Encrypted, None, Some(PASSWORD));
    check(&f.vault());
    let current = f.vault();
    let bundle = f.sandbox.path().join("notes.pathkeep");
    vault_worker::export_app_data(&current, bundle.clone(), EXPORT_PASSWORD).unwrap();
    let maintenance = f.session.begin_maintenance().unwrap();
    let (_, installed) = vault_worker::apply_import(
        current.paths(),
        Some(&current),
        f.session.owner(),
        bundle,
        vault_core::ApplyImportOptions {
            confirm_overwrite: true,
            source_archive_key: Some(EXPORT_PASSWORD.into()),
        },
    )
    .unwrap();
    f.session
        .install_archive(
            installed,
            Some(EXPORT_PASSWORD.into()),
            vault_worker::KeychainAfterInstall::AsSaved,
        )
        .unwrap();
    drop(maintenance);
    check(&f.vault());
}

#[test]
fn unversioned_notice_and_its_originating_task_survive_move_import_and_safety_copy() {
    use vault_store::{Config, Db, Session, Store};
    let f = Fixture::new(false);
    let folder = f.sandbox.path().join("codex");
    fs::create_dir_all(folder.join("sessions")).unwrap();
    let path = "sessions/rollout-future.jsonl";
    fs::write(folder.join(path), b"{\"kind\":\"thread.opened\",\"body\":{}}\n").unwrap();
    let task = enable_from(&f, "codex", &folder);
    let notice = json!([{"tool":"codex","version":null}]);
    assert_eq!(task["formatNotices"], notice);
    let donor = f.vault();
    let bundle = f.sandbox.path().join("pending-notice.pathkeep");
    vault_worker::export_app_data(&donor, bundle.clone(), EXPORT_PASSWORD).unwrap();

    fn receipt(s: &Session<'_>) -> vault_store::Result<(i64, String, String, i64)> {
        s.query_one(
            "SELECT f.run_id,d.task_id,n.subject,f.dismissed FROM ah_unversioned_format_notices f
            JOIN ah_desktop_backups d ON d.run_id=f.run_id JOIN ah_run_notes o ON o.run_id=f.run_id
            JOIN ah_capture_notes n ON n.id=o.note_id AND n.first_notice_run=f.run_id
            WHERE n.code='unsupported-format' AND n.tool=f.tool",
            (),
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
    }
    let (old_run, task_id, subject, dismissed) =
        donor.store().read(Db::AgentHistoryEvidence, receipt).unwrap();
    assert_eq!(task["taskId"], task_id);
    assert_eq!(subject, path);
    assert_eq!(dismissed, 0);
    dismiss_task(&f, &task);
    let copy = f.sandbox.path().join("dismissed-copy");
    vault_core::maintenance::snapshot(&donor, &copy).unwrap();
    assert_eq!(
        Store::inspect_existing(&Config::new(&copy), Db::AgentHistoryEvidence, receipt).unwrap(),
        (old_run, task_id.clone(), subject.clone(), 1)
    );

    // A CLI backup at the destination observes the same file without claiming its desktop notice.
    let dest = f.sandbox.path().join("destination");
    fs::create_dir(&dest).unwrap();
    unsafe {
        std::env::set_var("CHB_PROJECT_ROOT", &dest);
    }
    let session = vault_worker::VaultSession::default();
    vault_worker::initialize_archive_database_with_progress(
        &session,
        &vault_core::AppConfig {
            initialized: true,
            archive_mode: ArchiveMode::Plaintext,
            ..Default::default()
        },
        None,
        |_| {},
    )
    .unwrap();
    let local = session.vault().unwrap();
    let other = f.sandbox.path().join("local-pi");
    fixtures::pi(&other, "/synthetic", "local", "destination");
    local
        .agent_history()
        .unwrap()
        .backup(
            &[
                SourceRoot { harness: agent_history::Harness::Pi, root: other },
                SourceRoot { harness: agent_history::Harness::Codex, root: folder },
            ],
            &Default::default(),
        )
        .unwrap();
    let lease = session.begin_maintenance().unwrap();
    let (_, installed) = vault_worker::apply_import(
        local.paths(),
        Some(&local),
        session.owner(),
        bundle,
        vault_core::ApplyImportOptions {
            confirm_overwrite: true,
            source_archive_key: Some(EXPORT_PASSWORD.into()),
        },
    )
    .unwrap();
    session
        .install_archive(
            installed,
            Some(EXPORT_PASSWORD.into()),
            vault_worker::KeychainAfterInstall::AsSaved,
        )
        .unwrap();
    drop(lease);
    let (new_run, imported_task, imported_subject, dismissed) =
        session.vault().unwrap().store().read(Db::AgentHistoryEvidence, receipt).unwrap();
    assert_ne!(new_run, old_run);
    assert_eq!((imported_task, imported_subject, dismissed), (task_id, subject, 0));
    let detail =
        backups::get_run(&session, from_value(json!({"runRef":task["runRef"]})).unwrap()).unwrap();
    assert_eq!(detail["formatNotices"], notice);
    session.close_vault().unwrap();
}

#[test]
fn replaced_devin_store_retries_then_reports_retained_members_in_run_details() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    for (replacements, new_member) in [(1, false), (2, false), (2, true)] {
        let fixture = Fixture::new(false);
        let vault = fixture.vault();
        let archive = vault.agent_history().unwrap();
        let root = SourceRoot {
            harness: agent_history::Harness::Devin,
            root: fixture.sandbox.path().join("cli"),
        };
        fs::create_dir(&root.root).unwrap();
        let directory = fixture.sandbox.path().to_owned();
        let live = root.root.join("sessions.db");
        let make_store = |path: &std::path::Path, ids: &[&str], title: &str| {
            let db = rusqlite::Connection::open(path).unwrap();
            db.execute_batch(include_str!(
                "../../../../agent-history/tests/fixtures/devin/store.sql"
            ))
            .unwrap();
            db.execute_batch("PRAGMA journal_mode=WAL").unwrap();
            for id in ids {
                db.execute("INSERT INTO sessions(id,working_directory,backend_type,model,agent_mode,created_at,last_activity_at,title,main_chain_id)
                    VALUES(?1,'/fixture','test','test','test',1700000000,1700000000,?2,0)", [*id, title]).unwrap();
                db.execute("INSERT INTO message_nodes(session_id,node_id,chat_message,created_at) VALUES(?1,0,?2,1700000000)",
                    [*id, r#"{"role":"assistant","content":"Synthetic reply","message_id":"m","metadata":{"telemetry":{"source":"assistant"}}}"#]).unwrap();
            }
        };
        make_store(&live, &["keep", "old"], "Original");
        let roots = std::slice::from_ref(&root);
        archive.backup(roots, &BackupOptions::default()).unwrap();
        let ids = if new_member { &["keep", "new"][..] } else { &["keep"][..] };
        for generation in 0..=replacements {
            make_store(&directory.join(format!("generation-{generation}")), ids, "Replacement");
        }
        fs::rename(directory.join("generation-0"), &live).unwrap();
        let attempts = Arc::new(AtomicUsize::new(0));
        let count = attempts.clone();
        // The Windows SQLite VFS denies replacement until it closes the database.
        // Both hooks precede acceptance of the census under its file witness.
        let replace_at = if cfg!(windows) { "store_transaction_released" } else { "member_found" };
        let options = BackupOptions {
            progress: Some(Arc::new(move |p| {
                if p.phase == "store_opened" {
                    count.fetch_add(1, Ordering::Relaxed);
                } else if p.phase == replace_at {
                    let next =
                        directory.join(format!("generation-{}", count.load(Ordering::Relaxed)));
                    if next.exists() {
                        fs::rename(next, &live).unwrap();
                    }
                }
            })),
            ..Default::default()
        };
        let report = archive.backup(roots, &options).unwrap();
        assert_eq!(attempts.load(Ordering::Relaxed), 2);
        assert_eq!(report.status, "complete");
        let run = report.run_id;
        let public: String = vault
            .store()
            .read(vault_store::Db::AgentHistoryEvidence, move |tx| {
                tx.query_one("SELECT public_id FROM ah_backup_runs WHERE id=?1", [run], |r| {
                    Ok(r.get(0)?)
                })
            })
            .unwrap();
        let row = backups::get_run(
            &fixture.session,
            from_value(json!({"runRef":format!("agent-history:{public}")})).unwrap(),
        )
        .unwrap();
        let deferred = row["deferred"].as_array().unwrap();
        let old = archive
            .list_sources(&Default::default())
            .unwrap()
            .items
            .into_iter()
            .find(|s| s.relative_path == "sessions.db#old")
            .unwrap();
        if replacements == 1 {
            assert!(deferred.is_empty());
            assert_eq!(report.captured, 1);
            assert!(old.missing_since.is_some());
        } else {
            assert_eq!(row["deferredCount"], "1");
            assert_eq!(deferred.len(), 1);
            assert_eq!(deferred[0]["subject"], "file");
            assert_eq!(deferred[0]["path"], "sessions.db");
            assert_eq!(deferred[0]["earlierCopyKept"], !new_member);
            assert_eq!(row["warningCount"], "0");
            assert_eq!(report.captured, 0);
            assert!(old.missing_since.is_none());
        }
    }
}
