//! Exercises partial admission, maintenance refusal and restart on real archives.
//! Source generation and conversation content comparisons belong to the shared corpus.

use super::*;
use std::{collections::BTreeMap, path::Path};
use vault_store::{Db, Priority};

const CONVERSATIONS: [Db; 2] = [Db::AgentHistoryEvidence, Db::AgentHistoryReadModel];

#[path = "damage/files.rs"]
mod files;
use files::{DAMAGE, Damage, spoil};

#[cfg(unix)]
fn unreadable_digest(path: &Path) -> String {
    use std::os::unix::fs::PermissionsExt;
    let original = path.metadata().unwrap().permissions();
    assert_eq!(original.mode() & 0o777, 0);
    // Only the fixture owner can do this. Restore the denial before the open or retry.
    fs::set_permissions(path, fs::Permissions::from_mode(0o400)).unwrap();
    let bytes = fs::read(path).unwrap();
    fs::set_permissions(path, original).unwrap();
    format!("unreadable {}", vault_core::utils::sha256_hex(&bytes))
}

/// A write that changes no row leaves a bare WAL header until the writer clears it,
/// just after answering. Opening an archive makes such writes. Read past that moment;
/// a header that stays is still returned.
fn read_settled(path: &Path) -> std::io::Result<Vec<u8>> {
    const WAL_HEADER: usize = 32;
    let wal = path.extension().is_some_and(|e| e.to_string_lossy().ends_with("-wal"));
    let started = std::time::Instant::now();
    loop {
        let bytes = fs::read(path)?;
        if !wal || bytes.len() != WAL_HEADER || started.elapsed().as_secs() >= 10 {
            return Ok(bytes);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn hashes(root: &Path) -> BTreeMap<String, String> {
    expected_root::files_under(root)
        .unwrap()
        .into_iter()
        .map(|path| {
            let digest = match read_settled(&root.join(&path)) {
                Ok(bytes) => vault_core::utils::sha256_hex(&bytes),
                #[cfg(unix)]
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    unreadable_digest(&root.join(&path))
                }
                Err(_) if read_unless_locked(root, &path).is_none() => "locked".into(),
                Err(e) => panic!("{path}: {e}"),
            };
            (path, digest)
        })
        .collect()
}

fn open(fixture: &Fixture, encrypted: bool) -> anyhow::Result<Vault> {
    let paths = vault_core::project_paths_with_root(&fixture.root);
    let config = vault_core::load_config(&paths)?;
    if encrypted {
        Ok(Vault::open_password(paths, config, PASSWORD, None)?.0)
    } else {
        Ok(Vault::open(paths, config, None)?)
    }
}

fn assert_open_failure(
    reason: &vault_store::StoreOpenFailure,
    role: Db,
    damage: Damage,
    encrypted: bool,
) {
    use vault_store::{Error, OpenStage};
    let stage = match damage {
        Damage::Migration if role == Db::AgentHistoryReadModel => OpenStage::Preflight,
        Damage::Migration => OpenStage::Migrate,
        Damage::FirstPageBit | Damage::FirstPageGarbage => {
            if encrypted {
                assert!(matches!(reason.cause, Error::WrongKey { .. }), "{reason:?}");
                OpenStage::KeyCheck
            } else {
                assert!(matches!(reason.cause, Error::Corrupt { .. }), "{reason:?}");
                OpenStage::Preflight
            }
        }
        _ => OpenStage::Preflight,
    };
    assert_eq!((reason.role, reason.stage), (role, stage), "{damage:?}: {reason:?}");
}

fn assert_later_read_fails(vault: &Vault, role: Db, encrypted: bool) {
    let archive = vault.agent_history().unwrap();
    let error = if role == Db::AgentHistoryEvidence {
        let revision = archive.list_sessions(&Default::default()).unwrap().items[0].revision_id;
        archive.write_raw(revision, &mut std::io::sink()).unwrap_err()
    } else {
        archive.list_sessions(&Default::default()).unwrap_err()
    };
    let cause = match (&error, role) {
        (agent_history::Error::Io(io), Db::AgentHistoryEvidence) => {
            io.get_ref().and_then(|e| e.downcast_ref::<vault_store::Error>())
        }
        (agent_history::Error::Store(cause), _) => Some(cause),
        _ => None,
    };
    let cause = match cause {
        Some(vault_store::Error::Open(reason)) => {
            assert_eq!((reason.role, reason.stage), (role, vault_store::OpenStage::Read));
            Some(&reason.cause)
        }
        other => other,
    };
    if encrypted {
        assert!(matches!(cause, Some(vault_store::Error::WrongKey { .. })), "{error:?}");
    } else {
        // Turso may report invalid b-tree data directly, or panic while stepping
        // the statement. In both cases the read must return to the caller.
        assert!(
            matches!(
                cause,
                Some(vault_store::Error::Corrupt { .. } | vault_store::Error::JobPanicked { .. })
            ),
            "{error:?}"
        );
    }
}

#[test]
fn conversation_files_fail_as_one_group_and_browsing_works() {
    for encrypted in [false, true] {
        for role in CONVERSATIONS {
            for &damage in DAMAGE {
                let f = Fixture::new(encrypted);
                let _corpus = Corpus::seed(&f);
                spoil(&f, role, damage);
                let before = hashes(&f.root);
                let vault = open(&f, encrypted).unwrap();
                if matches!(damage, Damage::LaterPageGarbage) {
                    vault.conversation_availability().unwrap();
                } else {
                    let failure = vault.conversation_availability().unwrap_err();
                    assert_open_failure(&failure, role, damage, encrypted);
                    assert!(
                        matches!(vault.agent_history(), Err(agent_history::Error::Store(vault_store::Error::Open(reason))) if Arc::ptr_eq(&reason, &failure))
                    );
                    for db in CONVERSATIONS {
                        assert_eq!(vault.store().database_encrypted(db), None);
                    }
                    assert_eq!(
                        vault.available_kinds(),
                        [vault_layout::DataScope::Browsing, vault_layout::DataScope::Assistant]
                    );
                }
                if matches!(damage, Damage::Directory) {
                    assert!(f.root.join(vault_layout::database_path(role)).is_dir());
                }
                let during = hashes(&f.root);
                assert!(during.keys().eq(before.keys()), "{role:?} {damage:?}: membership changed");
                for (path, digest) in during {
                    // A Windows mandatory sentinel lock can only be hashed again after close.
                    if digest != "locked" {
                        assert_eq!(digest, before[&path], "{path}");
                    }
                }
                vault.close().unwrap();
                assert_eq!(hashes(&f.root), before);
                let reopened = f.reopen(encrypted);
                if matches!(damage, Damage::LaterPageGarbage) {
                    assert_later_read_fails(&reopened, role, encrypted);
                    assert_eq!(reopened.conversation_availability().unwrap_err().role, role);
                    assert!(reopened.agent_history().is_err());
                    assert!(reopened.retry_conversations().is_err());
                    assert_eq!(reopened.conversation_availability().unwrap_err().role, role);
                }
                f.create_browser();
                assert_eq!(f.backup().run.unwrap().new_visits, 1);
                let title: String = f.vault().store().read(Db::Archive, |s| {
                    s.query_one("SELECT title FROM urls WHERE url='https://lifecycle.example.test/page'", (), |r| Ok(r.get(0)?))
                }).unwrap();
                assert_eq!(title, "pksearchelm");
            }
        }
    }
}

#[test]
fn browsing_file_damage_refuses_the_archive() {
    for encrypted in [false, true] {
        for &damage in DAMAGE.iter().filter(|d| !matches!(d, Damage::LaterPageGarbage)) {
            let f = Fixture::new(encrypted);
            let _corpus = Corpus::seed(&f);
            spoil(&f, Db::SourceEvidence, damage);
            let error = open(&f, encrypted).unwrap_err();
            let Some(vault_store::Error::Open(reason)) = error.downcast_ref() else {
                panic!("expected a role-specific failure: {error:#}");
            };
            assert_open_failure(reason, Db::SourceEvidence, damage, encrypted);
        }
    }
}

#[test]
fn shared_failures_win_over_conversation_damage() {
    let f = Fixture::new(true);
    let paths = f.vault().paths().clone();
    let config = f.vault().config().clone();
    let key = Vault::unlock_data_key(&paths, PASSWORD).unwrap();
    spoil(&f, CONVERSATIONS[0], Damage::Missing);
    let password_open = open(&f, true).unwrap();
    let password_failure = password_open.conversation_availability().unwrap_err();
    password_open.close().unwrap();
    let raw = Vault::open(paths.clone(), config.clone(), Some(*key.expose_bytes())).unwrap();
    let raw_failure = raw.conversation_availability().unwrap_err();
    assert_eq!(raw_failure.role, CONVERSATIONS[0]);
    assert_eq!(
        (raw_failure.role, raw_failure.stage),
        (password_failure.role, password_failure.stage)
    );
    raw.close().unwrap();
    let wrong = Vault::open_password(paths.clone(), config.clone(), "incorrect", None).unwrap_err();
    assert!(wrong.is::<vault_core::ArchivePasswordWrong>());
    let wrong = Vault::open(paths.clone(), config.clone(), Some([42; 32])).unwrap_err();
    assert!(matches!(wrong, vault_store::Error::Open(reason)
        if !CONVERSATIONS.contains(&reason.role) && reason.stage == vault_store::OpenStage::KeyCheck));
    let envelope = paths.artifact_path(vault_layout::ArtifactId::Envelope);
    let saved = fs::read(&envelope).unwrap();
    fs::remove_file(&envelope).unwrap();
    for missing in [true, false] {
        if !missing {
            fs::write(&envelope, b"invalid").unwrap();
        }
        assert!(open(&f, true).is_err());
        assert!(Vault::open_owned(paths.clone(), config.clone(), Some(&key), None).is_err());
    }
    fs::write(envelope, saved).unwrap();
    let mut control: serde_json::Value =
        serde_json::from_slice(&fs::read(&paths.config_path).unwrap()).unwrap();
    control["archiveMode"]["compatibility"]["revision"] = 100.into();
    control["archiveMode"]["compatibility"]["minWriter"] = 100.into();
    fs::write(&paths.config_path, serde_json::to_vec(&control).unwrap()).unwrap();
    let refused = open(&f, true).unwrap_err();
    assert!(
        refused.chain().any(|e| e
            .downcast_ref::<vault_core::admission::Refusal>()
            .is_some_and(|r| r.reason == vault_core::admission::Reason::WriterTooOld)),
        "{refused:#}"
    );
    for missing in [true, false] {
        if missing {
            fs::remove_file(&paths.config_path).unwrap();
        } else {
            fs::write(&paths.config_path, b"broken control").unwrap();
        }
        assert!(Vault::open_owned(paths.clone(), config.clone(), Some(&key), None).is_err());
    }
}

#[test]
fn remembered_key_opens_browsing_with_a_damaged_conversation_store_and_envelope_tag() {
    let f = Fixture::new(true);
    let paths = f.vault().paths().clone();
    let key = Vault::unlock_data_key(&paths, PASSWORD).unwrap();
    vault_worker::store_data_key_in_keyring(&key).unwrap();
    spoil(&f, Db::AgentHistoryReadModel, Damage::Header);

    let envelope = paths.artifact_path(vault_layout::ArtifactId::Envelope);
    let mut bytes = fs::read(&envelope).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&envelope, &bytes).unwrap();
    let password_error = open(&f, true).unwrap_err();
    assert!(password_error.is::<vault_core::ArchivePasswordWrong>());
    f.session.unlock_from_keychain().unwrap();
    assert_eq!(f.vault().conversation_availability().unwrap_err().role, Db::AgentHistoryReadModel);
    f.create_browser();
    assert_eq!(f.backup().run.unwrap().new_visits, 1);
    let title: String = f
        .vault()
        .store()
        .read(Db::Archive, |s| {
            s.query_one(
                "SELECT title FROM urls WHERE url='https://lifecycle.example.test/page'",
                (),
                |r| Ok(r.get(0)?),
            )
        })
        .unwrap();
    assert_eq!(title, "pksearchelm");
    assert_eq!(fs::read(envelope).unwrap(), bytes);
}

#[test]
fn plaintext_partial_open_refuses_a_key_envelope() {
    let f = Fixture::new(false);
    let envelope = f.vault().paths().artifact_path(vault_layout::ArtifactId::Envelope);
    spoil(&f, Db::AgentHistoryEvidence, Damage::Missing);
    fs::write(envelope, b"unexpected envelope").unwrap();
    assert!(open(&f, false).is_err());
}

#[test]
fn crash_between_groups_can_reopen() {
    const CHILD: &str = "PATHKEEP_GROUP_CRASH_MODE";
    if let Ok(mode) = std::env::var(CHILD) {
        vault_core::fault_inject::exit_process_at_next_checkpoint("browsing-group-open");
        let paths = vault_core::project_paths().unwrap();
        let config = vault_core::load_config(&paths).unwrap();
        if mode == "true" {
            Vault::open_password(paths, config, PASSWORD, None).unwrap();
        } else {
            Vault::open(paths, config, None).unwrap();
        }
        panic!("missed the crash boundary");
    }
    for encrypted in [false, true] {
        let f = Fixture::new(encrypted);
        let corpus = Corpus::seed(&f);
        f.session.close_vault().unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "conversations::damage::crash_between_groups_can_reopen"])
            .env(CHILD, encrypted.to_string())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(86));
        corpus.check(&f.reopen(encrypted), encrypted.then_some(PASSWORD));
    }
}

#[test]
fn maintenance_waits_for_retry() {
    for encrypted in [false, true] {
        let f = Fixture::new(encrypted);
        let corpus = Corpus::seed(&f);
        let path = f.root.join(vault_layout::database_path(CONVERSATIONS[1]));
        let safety = f.sandbox.path().join("saved-before-damage");
        vault_core::maintenance::snapshot(&f.vault(), &safety).unwrap();
        f.session.close_vault().unwrap();
        let original = fs::read(&path).unwrap();
        fs::write(&path, b"bad").unwrap();
        let vault = f.reopen(encrypted);
        let snapshot = f.sandbox.path().join("snapshot");
        let bundle = f.sandbox.path().join("move.pathkeep");
        let mode = if encrypted { ArchiveMode::Plaintext } else { ArchiveMode::Encrypted };
        let switch = || {
            vault_worker::rekey_archive_database(
                &f.session,
                &vault_worker::RekeyRequest {
                    new_mode: mode.clone(),
                    current_key: encrypted.then(|| PASSWORD.into()),
                    new_key: (!encrypted).then(|| NEW_PASSWORD.into()),
                    remember_in_keychain: None,
                },
            )
        };
        let before = hashes(&f.root);
        assert!(vault.retry_conversations().is_err());
        let failure = vault.conversation_availability().unwrap_err();
        for error in [
            vault_worker::export_app_data(&vault, bundle.clone(), EXPORT_PASSWORD).unwrap_err(),
            switch().unwrap_err(),
        ] {
            assert!(
                matches!(error.downcast_ref::<vault_store::Error>(), Some(vault_store::Error::RepairRequired(reason)) if Arc::ptr_eq(reason, &failure)),
                "{error:#}"
            );
        }
        assert!(
            vault_worker::reconcile_archive_encryption(&vault).unwrap().conversations_unreadable
        );
        assert!(!snapshot.exists() && !bundle.exists());
        assert_eq!(hashes(&f.root), before);
        vault
            .store()
            .write(Db::Scratch, Priority::Interactive, |s| {
                s.execute("CREATE TABLE retry_marker(id INTEGER)", ())?;
                Ok(())
            })
            .unwrap();
        fs::write(path, original).unwrap();
        vault.retry_conversations().unwrap();
        vault.conversation_availability().unwrap();
        // Retry on this owner; re-opening it would discard retry_marker.
        corpus.check(&vault, encrypted.then_some(PASSWORD));
        vault
            .store()
            .read(Db::Scratch, |s| {
                s.query_one("SELECT count(*) FROM retry_marker", (), |r| Ok(r.get::<i64>(0)?))
            })
            .unwrap();
        vault
            .store()
            .read(Db::AgentHistoryReadModel, |s| {
                s.query_one("SELECT count(*) FROM scratch.retry_marker", (), |r| {
                    Ok(r.get::<i64>(0)?)
                })
            })
            .unwrap();
        vault_core::maintenance::snapshot(&vault, &snapshot).unwrap();
        vault_worker::export_app_data(&vault, bundle, EXPORT_PASSWORD).unwrap();
        vault_worker::reconcile_archive_encryption(&vault).unwrap();
        switch().unwrap();
        vault_worker::run_full_archive_restore(
            &f.session,
            (!encrypted).then_some(NEW_PASSWORD),
            &vault_core::SnapshotRestoreRequest {
                snapshot_path: safety_snapshot().display().to_string(),
            },
        )
        .unwrap();
        corpus.check(&f.vault(), (!encrypted).then_some(NEW_PASSWORD));
    }
}

#[test]
fn wipe_includes_the_unavailable_group() {
    for encrypted in [false, true] {
        let f = Fixture::new(encrypted);
        let _corpus = Corpus::seed(&f);
        spoil(&f, CONVERSATIONS[0], Damage::Directory);
        assert!(f.reopen(encrypted).conversation_availability().is_err());
        vault_worker::wipe_all_data(vault_worker::WIPE_CONFIRMATION_WORD, || {
            f.session.close_vault().map_err(anyhow::Error::msg)
        })
        .unwrap();
        assert_eq!(
            observe(&f.root, None, "wipe-with-unavailable-conversations"),
            expected("wiped")
        );
    }
}

#[test]
fn retry_reopens_replaced_roles_before_reporting_availability() {
    for (db, table) in
        [(CONVERSATIONS[0], "ah_backup_runs"), (CONVERSATIONS[1], "ah_projection_work")]
    {
        let f = Fixture::new(false);
        let corpus = Corpus::seed(&f);
        f.session.close_vault().unwrap();
        let path = f.root.join(vault_layout::database_path(db));
        let saved = f.sandbox.path().join("healthy-role.db");
        fs::copy(&path, &saved).unwrap();
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute(&format!("ALTER TABLE {table} RENAME TO temporarily_missing"), ())
            .unwrap();
        let vault = f.reopen(false);
        assert!(vault.agent_history().is_err());
        let why = vault.conversation_availability().unwrap_err();
        let stage = if db == Db::AgentHistoryReadModel {
            vault_store::OpenStage::Preflight
        } else {
            vault_store::OpenStage::Recover
        };
        assert_eq!((why.role, why.stage), (db, stage));
        fs::rename(saved, &path).unwrap();
        vault.retry_conversations().unwrap();
        vault.conversation_availability().unwrap();
        corpus.check(&vault, None);
    }
}

/// A retained worker is not proof that its pathname still belongs to a complete archive.
#[cfg(unix)]
#[test]
fn whole_operations_recheck_required_files() {
    let f = Fixture::new(false);
    let vault = f.vault();
    let path = f.root.join(vault_layout::database_path(Db::AgentHistoryReadModel));
    let saved = f.sandbox.path().join("saved.db");
    fs::rename(&path, &saved).unwrap();
    let refused = vault.require_complete().unwrap_err();
    assert!(
        matches!(refused, vault_store::Error::RepairRequired(ref why) if why.role == Db::AgentHistoryReadModel)
    );
    let result = vault_worker::reconcile_archive_encryption(&vault);
    fs::rename(saved, path).unwrap();
    assert!(result.unwrap().conversations_unreadable);
    assert_eq!(vault.conversation_availability().unwrap_err().role, Db::AgentHistoryReadModel);
    vault.retry_conversations().unwrap();
    assert!(!vault_worker::reconcile_archive_encryption(&vault).unwrap().conversations_unreadable);
}

#[test]
fn a_missing_sibling_cannot_hide_an_alias_to_browsing() {
    for encrypted in [false, true] {
        let f = Fixture::new(encrypted);
        spoil(&f, Db::AgentHistoryEvidence, Damage::Missing);
        let model = f.root.join(vault_layout::database_path(Db::AgentHistoryReadModel));
        fs::remove_file(&model).unwrap();
        fs::hard_link(f.root.join(vault_layout::database_path(Db::SourceEvidence)), &model)
            .unwrap();
        let before = hashes(&f.root);
        let failure = open(&f, encrypted).unwrap_err();
        assert!(
            matches!(failure.downcast_ref::<vault_store::Error>(), Some(vault_store::Error::Open(reason))
            if matches!(reason.cause, vault_store::Error::InvalidConfig(_))),
            "{failure:#}"
        );
        assert_eq!(hashes(&f.root), before);
    }
}

#[test]
fn a_file_lost_after_preflight_is_never_created_by_the_writer() {
    let f = Fixture::new(false);
    let _corpus = Corpus::seed(&f);
    f.session.close_vault().unwrap();
    let mut config = vault_store::Config::new(&f.root);
    config.migrations = vault_core::store_schema::migration_registry();
    config.required_existing = Db::ALL.into_iter().filter(|db| *db != Db::Scratch).collect();
    let path = config.paths.agent_history_read_model.clone();
    let store = vault_store::Store::open_grouped(config, || {
        fs::remove_file(&path)?;
        Ok(())
    })
    .unwrap();
    assert_eq!(store.conversation_availability().unwrap_err().role, Db::AgentHistoryReadModel);
    assert!(!path.exists());
    for role in CONVERSATIONS {
        assert_eq!(store.database_encrypted(role), None);
    }
}

/// A conversation writer also opens a connection to shared Scratch. A key failure
/// on that connection belongs to Scratch, even though the writer starting it is private.
#[cfg(unix)]
#[test]
fn conversation_start_refuses_a_replaced_shared_scratch() {
    let f = Fixture::new(true);
    let key = Vault::unlock_data_key(f.vault().paths(), PASSWORD).unwrap();
    f.session.close_vault().unwrap();
    let mut config = vault_store::Config::new(&f.root);
    config.required_existing = Db::ALL.into_iter().filter(|db| *db != Db::Scratch).collect();
    config.keys =
        Db::ALL.map(|db| Some(*key.derive(vault_layout::database_spec(db).key).expose_bytes()));
    config.migrations = vault_core::store_schema::migration_registry();
    let scratch = config.paths.scratch.clone();
    let replacement = f.sandbox.path().join("replacement.db");
    fs::copy(&config.paths.archive, &replacement).unwrap();
    // Replace the name after browsing authenticates. The open workers retain their
    // original handles; the next ATTACH encounters a file under a different role key.
    let mut browsing_started = false;
    let result = vault_store::Store::open_grouped(config, || {
        browsing_started = true;
        fs::rename(replacement, scratch)?;
        Ok(())
    });
    assert!(browsing_started);
    match result {
        Err(vault_store::Error::Open(reason)) => {
            assert_eq!((reason.role, reason.stage), (Db::Scratch, vault_store::OpenStage::Open));
            assert!(matches!(reason.cause, vault_store::Error::WrongKey { .. }), "{reason:?}");
        }
        Err(other) => panic!("expected a role-specific open error: {other:?}"),
        Ok(store) => panic!("accepted replaced Scratch: {:?}", store.conversation_availability()),
    }
}

#[test]
fn safety_copy_carries_unavailable_conversation_bytes() {
    for encrypted in [false, true] {
        let f = Fixture::new(encrypted);
        let _corpus = Corpus::seed(&f);
        spoil(&f, Db::AgentHistoryReadModel, Damage::FirstPageGarbage);
        let vault = f.reopen(encrypted);
        // No conversation worker owns this file. Every opaque companion matters,
        // including a WAL the damaged main file prevents SQLite from replaying.
        let broken = vault_layout::database_path(Db::AgentHistoryReadModel);
        for suffix in ["-wal", "-shm", "-tshm"] {
            fs::write(f.root.join(format!("{broken}{suffix}")), suffix.as_bytes()).unwrap();
        }
        for direct_store in [true, false] {
            let target = vault
                .paths()
                .artifact_path(vault_layout::ArtifactId::NativeSnapshots)
                .join(format!("opaque-{direct_store}"));
            if direct_store {
                vault.store().pause().unwrap().snapshot(&target).unwrap();
            } else {
                vault_core::maintenance::snapshot(&vault, &target).unwrap();
                let copies = vault_core::maintenance::list_snapshots(vault.paths()).unwrap();
                let copy = copies.iter().find(|copy| Path::new(&copy.path) == target).unwrap();
                assert_eq!(serde_json::to_value(copy).unwrap()["conversationsUnreadable"], true);
            }
            assert_eq!(
                fs::read(target.join(vault_layout::UNREADABLE_CONVERSATIONS)).unwrap(),
                b"1\n"
            );
            for suffix in ["-wal", "-shm", "-tshm"] {
                assert_eq!(
                    fs::read(target.join(format!("{broken}{suffix}"))).unwrap(),
                    suffix.as_bytes()
                );
            }
            for db in CONVERSATIONS {
                let name = vault_layout::database_path(db);
                assert_eq!(
                    fs::read(target.join(name)).unwrap(),
                    fs::read(f.root.join(name)).unwrap()
                );
            }
        }
    }
}

#[test]
fn retry_refuses_an_independently_closed_conversation_role() {
    let f = Fixture::new(false);
    let _corpus = Corpus::seed(&f);
    f.session.close_vault().unwrap();
    let other = f.sandbox.path().join("diverged");
    let paths = vault_core::project_paths_with_root(&other);
    for name in expected_root::files_under(&f.root).unwrap() {
        let target = other.join(&name);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(f.root.join(name), target).unwrap();
    }
    let fork = Vault::open(paths.clone(), vault_core::load_config(&paths).unwrap(), None).unwrap();
    fork.agent_history().unwrap().start_backup_run().unwrap();
    fork.close().unwrap();
    let name = vault_layout::database_path(Db::AgentHistoryEvidence);
    fs::remove_file(f.root.join(name)).unwrap();
    let vault = f.reopen(false);
    fs::copy(other.join(name), f.root.join(name)).unwrap();
    let before = hashes(&f.root);
    assert!(vault.retry_conversations().is_err());
    assert!(vault.conversation_availability().is_err());
    let error =
        vault_core::maintenance::preview_conversation_repair(&vault, None, None).unwrap_err();
    assert!(error.to_string().contains("conversation-pair-unverified"));
    assert_eq!(hashes(&f.root), before);
}

#[test]
fn browsing_restore_from_a_marked_copy_keeps_both_live_roles_and_the_displaced_bytes() {
    for encrypted in [false, true] {
        let f = Fixture::new(encrypted);
        f.create_browser();
        assert_eq!(f.backup().run.unwrap().new_visits, 1);
        let _corpus = Corpus::seed(&f);
        spoil(&f, Db::AgentHistoryEvidence, Damage::Truncated);
        let vault = f.reopen(encrypted);
        let copies = vault.paths().artifact_path(vault_layout::ArtifactId::NativeSnapshots);
        let copy = copies.join("manual-damaged");
        vault_core::maintenance::snapshot(&vault, &copy).unwrap();
        vault
            .store()
            .write(Db::Archive, Priority::Interactive, |s| {
                s.execute("UPDATE urls SET title='after the copy'", ())?;
                Ok(())
            })
            .unwrap();
        let before =
            CONVERSATIONS.map(|db| fs::read(f.root.join(vault_layout::database_path(db))).unwrap());
        let report = vault_worker::run_full_archive_restore(
            &f.session,
            encrypted.then_some(PASSWORD),
            &vault_core::SnapshotRestoreRequest { snapshot_path: copy.display().to_string() },
        )
        .unwrap();
        let kept = Path::new(&report.quarantine_dir);
        assert!(kept.join(vault_layout::UNREADABLE_CONVERSATIONS).exists());
        for (db, bytes) in CONVERSATIONS.into_iter().zip(before) {
            let file = vault_layout::database_path(db);
            assert_eq!(fs::read(f.root.join(file)).unwrap(), bytes);
            assert_eq!(fs::read(kept.join(file)).unwrap(), bytes);
        }
        let vault = f.vault();
        assert!(vault.conversation_availability().is_err());
        let title: String = vault
            .store()
            .read(Db::Archive, |s| s.query_one("SELECT title FROM urls", (), |r| Ok(r.get(0)?)))
            .unwrap();
        assert_eq!(title, "pksearchelm");
    }
}

#[test]
fn recent_runs_quarantines_the_role_at_the_failing_read() {
    use vault_worker::data_kinds::{self, backups};
    for encrypted in [false, true] {
        let f = Fixture::new(encrypted);
        let corpus = Corpus::seed(&f);
        let page: i64 = f
            .vault()
            .store()
            .read(Db::AgentHistoryEvidence, |s| {
                s.query_one(
                    "SELECT rootpage FROM sqlite_schema WHERE name='ah_desktop_backups'",
                    (),
                    |r| Ok(r.get(0)?),
                )
            })
            .unwrap();
        f.session.close_vault().unwrap();
        files::overwrite_page(
            &f.root.join(vault_layout::database_path(Db::AgentHistoryEvidence)),
            page as u64,
            false,
        );
        let vault = f.reopen(encrypted);
        vault.conversation_availability().unwrap();
        let req = serde_json::from_value(
            serde_json::json!({"space":"agent-history","includeArchiveWide":false,"limit":10}),
        )
        .unwrap();
        assert!(backups::list_runs(&f.session, req).is_err());
        let why = vault.conversation_availability().unwrap_err();
        assert_eq!((why.role, why.stage), (Db::AgentHistoryEvidence, vault_store::OpenStage::Read));
        let rows = serde_json::to_value(data_kinds::list(&f.session).unwrap()).unwrap();
        assert_eq!(rows["kinds"][1]["availability"], "unavailable");
        assert_eq!(rows["kinds"][1]["failure"]["stage"], "read");
        let preview =
            vault_core::maintenance::preview_conversation_repair(&vault, None, None).unwrap();
        assert_eq!(preview.action, "startFresh");
        assert_eq!(preview.conversations, "4");
        assert_eq!(preview.conversations_only_in_copy.as_deref(), Some("0"));
        assert!(vault.retry_conversations().is_err());
        let installed = vault_core::maintenance::repair_conversations(
            &vault,
            None,
            None,
            &preview.token,
            Default::default(),
        )
        .unwrap();
        corpus.check_salvaged_content(&installed.vault, encrypted.then_some(PASSWORD), true);
    }
}

#[cfg(unix)]
#[test]
fn same_mode_path_replacement_is_not_a_snapshot_of_the_writer() {
    let f = Fixture::new(false);
    let vault = f.vault();
    let main = f.root.join(vault_layout::database_path(Db::AgentHistoryEvidence));
    let older = f.sandbox.path().join("older");
    fs::copy(&main, &older).unwrap();
    let held = f.sandbox.path().join("held");
    fs::rename(&main, &held).unwrap();
    fs::rename(older, &main).unwrap();
    let output = f.sandbox.path().join("misleading");
    let failed = vault_core::maintenance::snapshot(&vault, &output).unwrap_err();
    assert!(
        matches!(failed.downcast_ref::<vault_store::Error>(), Some(vault_store::Error::Open(f)) if matches!(f.cause,vault_store::Error::ReplacedFile(_)))
    );
    assert!(!output.join("snapshot.json").exists());
    fs::rename(held, &main).unwrap();
}

#[test]
fn callback_panic_on_sound_pages_does_not_offer_repair() {
    let f = Fixture::new(false);
    let vault = f.vault();
    let failed = vault.store().read::<()>(Db::AgentHistoryEvidence, |_| panic!("caller failed"));
    assert!(matches!(failed, Err(vault_store::Error::JobPanicked { .. })));
    vault.conversation_availability().unwrap();
    let error =
        vault_core::maintenance::preview_conversation_repair(&vault, None, None).unwrap_err();
    assert!(error.to_string().contains("conversation-repair-healthy"));
}

#[test]
fn failed_evidence_migration_can_be_repaired_from_a_copy_or_started_fresh() {
    for encrypted in [false, true] {
        let f = Fixture::new(encrypted);
        let _corpus = Corpus::seed(&f);
        let good = f
            .vault()
            .paths()
            .artifact_path(vault_layout::ArtifactId::NativeSnapshots)
            .join("before-failed-migration");
        vault_core::maintenance::snapshot(&f.vault(), &good).unwrap();
        spoil(&f, Db::AgentHistoryEvidence, Damage::Migration);
        let vault = f.reopen(encrypted);
        let from_copy = vault_core::maintenance::preview_conversation_repair(
            &vault,
            Some(&good),
            encrypted.then_some(PASSWORD),
        )
        .unwrap();
        assert_eq!(from_copy.action, "fromCopy");
        assert_eq!(from_copy.conversations, "4");
        let fresh =
            vault_core::maintenance::preview_conversation_repair(&vault, None, None).unwrap();
        assert_eq!(fresh.action, "startFresh");
    }
}

#[test]
fn a_legacy_reader_leaves_browsing_available_and_evidence_unchanged() {
    let f = Fixture::new(false);
    f.create_browser();
    f.backup();
    Corpus::seed(&f);
    f.session.close_vault().unwrap();

    let role = Db::AgentHistoryReadModel;
    let legacy = tempfile::tempdir_in(f.sandbox.path()).unwrap();
    let mut config = vault_store::Config::new(legacy.path());
    config.databases = vec![Db::Scratch, role];
    config.migrations.register(role, agent_history::archive::legacy_reader_steps());
    vault_store::Store::open(config).unwrap().close().unwrap();
    let reader = vault_layout::database_path(role);
    fs::copy(legacy.path().join(reader), f.root.join(reader)).unwrap();

    let evidence = || {
        let db = Db::AgentHistoryEvidence;
        vault_layout::database_spec(db)
            .companions
            .suffixes(vault_layout::CompanionUse::Install)
            .iter()
            .map(|suffix| {
                let path = f.root.join(format!("{}{suffix}", vault_layout::database_path(db)));
                match fs::read(path) {
                    Ok(bytes) => Some(vault_core::utils::sha256_hex(&bytes)),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                    Err(e) => panic!("{e}"),
                }
            })
            .collect::<Vec<_>>()
    };
    let before = evidence();
    let vault = f.reopen(false);
    let failure = vault.conversation_availability().unwrap_err();
    assert_eq!((failure.role, failure.stage), (role, vault_store::OpenStage::Preflight));
    assert!(failure.cause.to_string().contains("conversation-reader-replacement-required"));
    assert!(vault.agent_history().is_err());
    assert!(
        vault
            .store()
            .read(Db::Archive, |s| s
                .query_one("SELECT count(*) FROM visits", (), |r| Ok(r.get::<i64>(0)?)))
            .unwrap()
            > 0
    );
    assert_eq!(evidence(), before);
}
