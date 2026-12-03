//! Exercises the conversation service through the same archive operations as the worker.
//! Expected bytes come from the synthetic native files. No installed tool is consulted.

use super::support::*;
use agent_history::{Archive, SourceRoot, capture::BackupOptions};
use std::{fs, io::Read, sync::Arc};
use vault_core::{ArchiveMode, Vault};

#[path = "conversations/corpus.rs"]
pub(super) mod corpus;
#[path = "conversations/file_facts.rs"]
mod file_facts;
#[path = "conversations/receipts.rs"]
mod receipts;
use corpus::{Corpus, fixtures, query, sessions};

fn stale(archive: &Archive) {
    assert!(archive.list_sessions(&Default::default()).is_err());
    assert!(archive.search(&query()).is_err());
    assert!(archive.rebuild_search().is_err());
    assert!(archive.start_backup_run().is_err());
}

#[test]
fn reopen_and_password_change() {
    for encrypted in [false, true] {
        let fixture = Fixture::new(encrypted);
        let vault = fixture.vault();
        let archive = vault.agent_history().unwrap();
        assert!(Arc::ptr_eq(
            &archive,
            &vault.with_config(vault.config().clone()).agent_history().unwrap()
        ));
        let corpus = Corpus::seed(&fixture);
        corpus.check(&vault, encrypted.then_some(PASSWORD));
        let mut reader = archive
            .raw_reader(archive.list_sessions(&Default::default()).unwrap().items[0].revision_id)
            .unwrap();
        reader.read_exact(&mut [0]).unwrap();
        let run = archive.start_backup_run().unwrap();
        fixture.session.close_vault().unwrap();
        stale(&archive);
        assert!(reader.read_exact(&mut [0]).is_err());
        assert!(vault.agent_history().is_err());
        let reopened = fixture.reopen(encrypted);
        assert_eq!(
            reopened.agent_history().unwrap().backup_run(run).unwrap().status,
            "interrupted"
        );
        corpus.check(&reopened, encrypted.then_some(PASSWORD));
        fixture.rekey(
            reopened.config().archive_mode.clone(),
            encrypted.then_some(PASSWORD),
            Some(NEW_PASSWORD),
        );
        corpus.check(&fixture.vault(), encrypted.then_some(NEW_PASSWORD));
        fixture.session.close_vault().unwrap();
        let paths = vault.paths().clone();
        let reopened = if encrypted {
            fixture
                .session
                .open_password(
                    paths.clone(),
                    vault_core::load_config(&paths).unwrap(),
                    NEW_PASSWORD.into(),
                )
                .unwrap()
        } else {
            fixture.reopen(false)
        };
        corpus.check(&reopened, encrypted.then_some(NEW_PASSWORD));
    }
}

#[test]
fn mode_switch_snapshot_and_restore() {
    for encrypted in [false, true] {
        let fixture = Fixture::new(!encrypted);
        fixture.create_browser();
        assert_eq!(fixture.backup().run.unwrap().new_visits, 1);
        let mut corpus = Corpus::seed(&fixture);
        let old = fixture.vault().agent_history().unwrap();
        fixture.rekey(
            if encrypted { ArchiveMode::Encrypted } else { ArchiveMode::Plaintext },
            (!encrypted).then_some(PASSWORD),
            encrypted.then_some(NEW_PASSWORD),
        );
        stale(&old);
        let password = encrypted.then_some(NEW_PASSWORD);
        corpus.check(&fixture.vault(), password);
        let snapshot = safety_snapshot();
        // Open a disposable copy. Opening and synchronizing the sealed snapshot itself would modify it.
        let copy = fixture.sandbox.path().join("snapshot-copy");
        for name in expected_root::files_under(&snapshot).unwrap() {
            if name != "snapshot.json" {
                let destination = copy.join(&name);
                fs::create_dir_all(destination.parent().unwrap()).unwrap();
                fs::copy(snapshot.join(name), destination).unwrap();
            }
        }
        let paths = vault_core::project_paths_with_root(&copy);
        let key = password.map(|p| Vault::unlock_data_key(&paths, p).unwrap());
        let saved = Vault::open_staged(
            paths.clone(),
            vault_core::load_config(&paths).unwrap(),
            key.as_ref(),
        )
        .unwrap();
        corpus.check(&saved, password);
        saved.close().unwrap();
        corpus.retitle(&fixture.vault());
        fixture
            .vault()
            .store()
            .write(vault_store::Db::Archive, vault_store::Priority::Interactive, |s| {
                assert_eq!(
                    s.execute(
                        "UPDATE urls SET title='After the snapshot' WHERE title='pksearchelm'",
                        ()
                    )?,
                    1
                );
                Ok(())
            })
            .unwrap();
        let old = fixture.vault().agent_history().unwrap();
        vault_worker::run_full_archive_restore(
            &fixture.session,
            password,
            &vault_core::SnapshotRestoreRequest { snapshot_path: snapshot.display().to_string() },
        )
        .unwrap();
        stale(&old);
        corpus.check(&fixture.vault(), password);
        let title: String = fixture
            .vault()
            .store()
            .read(vault_store::Db::Archive, |s| {
                s.query_one(
                    "SELECT title FROM urls WHERE url='https://lifecycle.example.test/page'",
                    (),
                    |r| Ok(r.get(0)?),
                )
            })
            .unwrap();
        assert_eq!(title, "pksearchelm");
    }
}

#[test]
fn move_to_empty_and_populated_destinations() {
    for encrypted in [false, true] {
        let fixture = Fixture::new(encrypted);
        fixture.create_browser();
        fixture.backup();
        let browsing_ref = |session: &vault_worker::VaultSession| {
            use serde_json::{from_value, json};
            vault_worker::data_kinds::backups::list_runs(
                session,
                from_value(json!({"space":"browsing","includeArchiveWide":false,"limit":10}))
                    .unwrap(),
            )
            .unwrap()["items"][0]["runRef"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let original = browsing_ref(&fixture.session);
        let corpus = Corpus::seed(&fixture);
        let vault = fixture.vault();
        let bundle = fixture.root.join("exports/pathkeep/format-3/real-conversations.pathkeep");
        vault_worker::export_app_data(&vault, bundle.clone(), EXPORT_PASSWORD).unwrap();
        corpus.check(&vault, encrypted.then_some(PASSWORD));
        for populated in [false, true] {
            let target = fixture.sandbox.path().join(format!("destination-{populated}"));
            fs::create_dir_all(&target).unwrap();
            unsafe {
                std::env::set_var("CHB_PROJECT_ROOT", &target);
            }
            let session = vault_worker::VaultSession::default();
            let paths = vault_core::project_paths_with_root(&target);
            if populated {
                vault_worker::initialize_archive_database_with_progress(
                    &session,
                    vault.config(),
                    encrypted.then_some(PASSWORD),
                    |_| {},
                )
                .unwrap();
                let other = fixture.sandbox.path().join("destination-pi");
                let file = fixtures::pi(
                    &other,
                    "/other-project",
                    "destination-session",
                    "destination only",
                );
                // A plaintext destination's safety copy legitimately retains its own messages.
                let text =
                    fs::read_to_string(&file).unwrap().replace(fixtures::PRIVATE_TEXT, "othertext");
                fs::write(file, text).unwrap();
                let history = session.vault().unwrap().agent_history().unwrap();
                history
                    .backup(
                        &[SourceRoot { harness: "pi".parse().unwrap(), root: other }],
                        &BackupOptions { read_git: false, ..Default::default() },
                    )
                    .unwrap();
                assert_eq!(sessions(&history)["pi"]["native_id"], "destination-session");
            }
            let current = session.current_vault();
            let old = current.as_ref().map(|v| v.agent_history().unwrap());
            let preview = vault_worker::preview_import(&paths, bundle.clone()).unwrap();
            assert_eq!(preview.will_overwrite_existing, populated);
            let lease = session.begin_maintenance().unwrap();
            let (_, installed) = vault_worker::apply_import(
                &paths,
                current.as_ref(),
                session.owner(),
                bundle.clone(),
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
            if let Some(old) = old {
                stale(&old);
            }
            let installed = browsing_ref(&session);
            assert_ne!(installed, original);
            assert_eq!(
                vault_worker::data_kinds::backups::get_run(
                    &session,
                    serde_json::from_value(serde_json::json!({"runRef":original})).unwrap()
                )
                .unwrap_err()
                .to_string(),
                "record-unavailable"
            );
            let vault = session.vault().unwrap();
            if populated {
                corpus.check_merged(&vault);
                let archive = vault.agent_history().unwrap();
                let rows = ["only", "exclude"]
                    .into_iter()
                    .flat_map(|trash| {
                        archive
                            .list_sessions(&agent_history::query::SessionQuery {
                                trash: trash.into(),
                                put_away: "include".into(),
                                ..Default::default()
                            })
                            .unwrap()
                            .items
                    })
                    .collect::<Vec<_>>();
                assert_eq!(rows.len(), 5);
                let local = rows.iter().find(|r| r.native_id == "destination-session").unwrap();
                let continued = rows
                    .iter()
                    .find(|r| r.harness == agent_history::Harness::Pi && r.id != local.id)
                    .unwrap();
                let root = fixture.sandbox.path().join("continued-pi");
                fixtures::pi(
                    &root,
                    continued.project_path.as_deref().unwrap(),
                    &continued.native_id,
                    "new content backed up here",
                );
                archive
                    .backup(
                        &[SourceRoot { root, harness: agent_history::Harness::Pi }],
                        &BackupOptions { read_git: false, ..Default::default() },
                    )
                    .unwrap();
                let imports = vault_core::migration::conversations::imports(&vault).unwrap();
                assert_eq!(imports.len(), 1);
                assert_eq!(imports[0]["added"], 4);
                let copy = target
                    .join(vault_layout::PREVIOUS_GENERATIONS_V06)
                    .join(imports[0]["previousCopy"].as_str().unwrap());
                let undo_path = if encrypted {
                    let report = vault_worker::restore_with_current_password(
                        &session,
                        Some(PASSWORD),
                        None,
                        true,
                        false,
                        &vault_core::SnapshotRestoreRequest {
                            snapshot_path: copy.display().to_string(),
                        },
                    )
                    .unwrap();
                    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
                    let copies = vault_worker::list_recovery_snapshots().unwrap();
                    std::path::PathBuf::from(
                        &copies.iter().find(|c| c.source_op == "importUndo").unwrap().path,
                    )
                } else {
                    vault_worker::run_retention_plan(
                        &vault,
                        &vault_core::RetentionPruneRequest {
                            copies: vec![copy.display().to_string()],
                            ..Default::default()
                        },
                    )
                    .unwrap();
                    assert!(!copy.exists());
                    let undo = vault_core::migration::conversations::undo(
                        &vault,
                        imports[0]["id"].as_str().unwrap().into(),
                    )
                    .unwrap();
                    assert_eq!(undo["moved"], 3);
                    std::path::PathBuf::from(undo["copyPath"].as_str().unwrap())
                };
                let archive = session.vault().unwrap().agent_history().unwrap();
                assert!(!archive.session(&continued.id).unwrap().trashed);
                let saved =
                    agent_history::Archive::open(&undo_path, EXPORT_PASSWORD.as_bytes()).unwrap();
                assert!(saved.session(&local.id).is_err() && saved.session(&continued.id).is_err());
                assert!(!undo_path.join("archive/history-vault.db").exists());
                for row in rows.iter().filter(|r| r.id != local.id && r.id != continued.id) {
                    assert_eq!(saved.session(&row.id).unwrap().native_id, row.native_id);
                }
                drop(saved);
                assert!(!archive.session(&local.id).unwrap().trashed);
                assert!(
                    rows.iter()
                        .filter(|r| r.id != local.id && r.id != continued.id)
                        .all(|r| archive.session(&r.id).unwrap().trashed)
                );
                if !encrypted {
                    let (_, repeated) = vault_worker::apply_import(
                        vault.paths(),
                        Some(&vault),
                        session.owner(),
                        bundle.clone(),
                        vault_core::ApplyImportOptions {
                            confirm_overwrite: true,
                            source_archive_key: Some(EXPORT_PASSWORD.into()),
                        },
                    )
                    .unwrap();
                    let receipts =
                        vault_core::migration::conversations::imports(&repeated.vault).unwrap();
                    assert_eq!(receipts.len(), 1);
                    assert_eq!(receipts[0]["eligible"], 0);
                    let again = repeated.vault.agent_history().unwrap();
                    assert!(!again.session(&local.id).unwrap().trashed);
                    assert!(!again.session(&continued.id).unwrap().trashed);
                    repeated.vault.close().unwrap();
                }
            } else {
                corpus.check(&vault, Some(EXPORT_PASSWORD));
            }
            session.close_vault().unwrap();
        }
    }
}

#[path = "conversations/ownership.rs"]
mod ownership;

#[test]
fn reader_pause_and_wipe_cover_published_pages() {
    let fixture = Fixture::new(false);
    let corpus = Corpus::seed(&fixture);
    let vault = fixture.vault();
    let archive = vault.agent_history().unwrap();
    let id = sessions(&archive)["codex"]["id"].as_str().unwrap().to_owned();
    let head = archive.reader_header(&id).unwrap();
    {
        let _pause = archive.pause_jobs();
        assert!(archive.reader_window(&head, None, 0, 1, &Default::default()).is_err());
    }
    corpus.check(&vault, None);
    let report = vault_worker::wipe_all_data(vault_worker::WIPE_CONFIRMATION_WORD, || {
        fixture.session.close_vault().map_err(anyhow::Error::msg)
    })
    .unwrap();
    assert_eq!(report, vault_core::WipeReport::default());
    assert!(archive.reader_header(&id).is_err());
    assert!(!fixture.root.join("derived/agent-history-read-model.db").exists());
    assert!(!fixture.root.join("archive/agent-history.db").exists());
}
#[path = "conversations/damage.rs"]
mod damage;

#[path = "conversations/visibility.rs"]
mod visibility;

#[path = "conversations/repair.rs"]
mod repair;

#[path = "conversations/review.rs"]
mod review;

#[test]
fn a_cancelled_local_append_protects_the_import_on_retry_and_reopen() {
    use std::io::Write;
    use vault_core::migration::conversations::{imports, undo};
    use vault_store::{CancelToken, Db};
    let fixture = Fixture::new(false);
    let roots = ["retried", "reopened"].map(|name| SourceRoot {
        harness: agent_history::Harness::Pi,
        root: fixture.sandbox.path().join(name),
    });
    let files = roots.each_ref().map(|root| {
        let name = root.root.file_name().unwrap().to_str().unwrap();
        fixtures::pi(&root.root, "/project", name, "imported")
    });
    let donor = fixture.vault();
    donor.agent_history().unwrap().backup(&roots, &Default::default()).unwrap();
    let bundle = fixture.sandbox.path().join("original.pathkeep");
    vault_worker::export_app_data(&donor, bundle.clone(), EXPORT_PASSWORD).unwrap();
    let target = fixture.sandbox.path().join("destination");
    fs::create_dir(&target).unwrap();
    unsafe {
        std::env::set_var("CHB_PROJECT_ROOT", &target);
    }
    let paths = vault_core::project_paths_with_root(&target);
    let session = vault_worker::VaultSession::default();
    let lease = session.begin_maintenance().unwrap();
    let (_, installed) = vault_worker::apply_import(
        &paths,
        None,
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
    session.wait_for_open_work();
    let vault = session.vault().unwrap();
    let batch = imports(&vault).unwrap().remove(0);
    assert_eq!(batch["eligible"], 2);
    let archive = vault.agent_history().unwrap();
    for (source, file) in roots.iter().zip(files) {
        writeln!(
            fs::OpenOptions::new().append(true).open(file).unwrap(),
            "{}",
            fixtures::pi_message("continued", None, "user", "locally continued")
        )
        .unwrap();
        let cancel = CancelToken::new();
        let stop = cancel.clone();
        let interrupted = archive.backup(
            std::slice::from_ref(source),
            &BackupOptions {
                cancel,
                progress: Some(Arc::new(move |p| {
                    if p.phase == "raw_committed" {
                        stop.cancel();
                    }
                })),
                ..Default::default()
            },
        );
        assert!(matches!(interrupted, Err(agent_history::Error::Cancelled)));
    }
    let behind = |v: &Vault| {
        v.store().read(Db::AgentHistoryEvidence,|s|s.query_one(
        "SELECT count(*) FROM ah_source_conversations c JOIN ah_sources s ON s.id=c.source_id WHERE c.revision_id<>s.latest_revision_id",(),|r|Ok(r.get::<i64>(0)?))).unwrap()
    };
    assert_eq!(behind(&vault), 2);
    let retried = archive.backup(&roots[..1], &Default::default()).unwrap();
    assert_eq!(retried.unchanged, 1);
    assert_eq!(behind(&vault), 1);
    drop(archive);
    session.close_vault().unwrap();
    let opened = session
        .open_password(
            paths.clone(),
            vault_core::load_config(&paths).unwrap(),
            EXPORT_PASSWORD.into(),
        )
        .unwrap();
    session.wait_for_open_work();
    assert_eq!(behind(&opened), 0);
    let eligible = imports(&opened).unwrap()[0]["eligible"].clone();
    let result = undo(&opened, batch["id"].as_str().unwrap().into()).unwrap();
    assert_eq!(
        (eligible, result["moved"].clone()),
        (0.into(), 0.into()),
        "a continued import is protected on both paths"
    );
    assert_eq!(
        opened.agent_history().unwrap().list_sessions(&Default::default()).unwrap().items.len(),
        2
    );
}
