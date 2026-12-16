//! The lifecycle drivers compare each cell with a value read before the operation.
//! Every scenario owns a fresh installation. In particular the two move endpoints
//! never share their keyring, scheduler, capture-device ID or transcript directories.
use super::*;
use crate::support::{EXPORT_PASSWORD, Fixture, NEW_PASSWORD, PASSWORD, expected_root};
use std::{collections::BTreeMap, path::Path};
use vault_core::{ArchiveMode, maintenance::rollback};
use vault_worker::{self as w, data_kinds::repair};

pub(super) type Values = BTreeMap<&'static str, Value>;

pub(super) fn observe(session: &VaultSession, sample: Option<Sample>) -> Values {
    REGISTRY.iter().map(|entry| (entry.name, (entry.probe)(session, sample))).collect()
}

fn write(fixture: &Fixture, label: &'static str, second: bool) -> Values {
    if !fixture.browser().exists() {
        fixture.create_browser();
        fixture.backup();
    }
    observe(&fixture.session, Some(Sample { label, second }));
    observe(&fixture.session, None)
}

fn compare(step: &str, expected: &Values, got: Values) {
    let mut differences = Vec::new();
    for (name, actual) in got {
        if actual != expected[name] {
            if let (Some(wanted), Some(found)) = (expected[name].as_object(), actual.as_object()) {
                for (key, value) in wanted {
                    if found.get(key) != Some(value) {
                        differences.push(format!(
                            "{name}: changed or missing {key} ({})",
                            value["name"].as_str().or(value.as_str()).unwrap_or(key)
                        ));
                    }
                }
                for key in found.keys().filter(|k| !wanted.contains_key(*k)) {
                    differences.push(format!("{name}: unexpected {key}"));
                }
            } else {
                differences.push(format!("{name}: expected {}, found {actual}", expected[name]));
            }
        }
    }
    assert!(differences.is_empty(), "{step}\n{}", differences.join("\n"));
}

fn expected(operation: Operation, source: &Values, local: &Values, empty: &Values) -> Values {
    REGISTRY
        .iter()
        .map(|row| {
            let name = row.name;
            let value = match row.after(operation) {
                Source => source[name].clone(),
                Local => local[name].clone(),
                Empty => empty[name].clone(),
                ReviewFolders => {
                    // Independent devices: the incoming evidence cannot attest the local selection.
                    let mut policy = local[name][0].clone();
                    policy.as_object_mut().unwrap().remove("selectionRef");
                    policy["enabledTools"] = json!([]);
                    json!([policy, Value::Null])
                }
                InitialPassword => json!("initial password"),
                ChangedPassword => json!("new password"),
                Plaintext => json!("plaintext"),
                Historical => unreachable!("released.rs owns the historical witnesses"),
                MovePassword => json!("move password"),
                Merge => {
                    let mut union = source[name].as_object().unwrap().clone();
                    union.extend(local[name].as_object().unwrap().clone());
                    Value::Object(union)
                }
            };
            (name, value)
        })
        .collect()
}

fn preserved(session: &VaultSession, operation: Operation, saved: &Values, step: &str) {
    compare(step, &expected(operation, saved, saved, saved), observe(session, None));
}

fn copy(session: &VaultSession) -> String {
    let plan = repair::preview_safety_copy(session).unwrap();
    repair::create_safety_copy(session, request(json!({"previewToken":plan.preview_token})))
        .unwrap()
        .path
}

#[test]
fn reopen() {
    let fixture = Fixture::new(false);
    let saved = write(&fixture, "reopen", false);
    fixture.session.close_vault().unwrap();
    fixture.reopen(false);
    preserved(&fixture.session, Operation::Reopen, &saved, "reopen");
}

#[test]
fn password_change() {
    let fixture = Fixture::new(true);
    let saved = write(&fixture, "password", false);
    fixture.rekey(ArchiveMode::Encrypted, Some(PASSWORD), Some(NEW_PASSWORD));
    fixture.session.close_vault().unwrap();
    let paths = vault_core::project_paths_with_root(&fixture.root);
    assert!(vault_core::Vault::unlock_data_key(&paths, PASSWORD).is_err());
    let c = vault_core::load_config(&paths).unwrap();
    fixture.session.open_password(paths, c, NEW_PASSWORD.into()).unwrap();
    preserved(&fixture.session, Operation::Password, &saved, "changed password");
}

#[test]
fn change_modes() {
    let fixture = Fixture::new(false);
    let saved = write(&fixture, "mode", false);
    fixture.rekey(ArchiveMode::Encrypted, None, Some(PASSWORD));
    preserved(&fixture.session, Operation::Encrypt, &saved, "encryption on");
    fixture.rekey(ArchiveMode::Plaintext, Some(PASSWORD), None);
    preserved(&fixture.session, Operation::Decrypt, &saved, "encryption off");
}

#[test]
fn restore_copy() {
    let fixture = Fixture::new(false);
    let saved = write(&fixture, "copy", false);
    let path = copy(&fixture.session);
    // A copy has the archive's empty folders. Empty ones must not replace this computer's files.
    for placeholder in ["staging", "raw-snapshots", "sidecars/intelligence-blobs"] {
        std::fs::create_dir_all(Path::new(&path).join(placeholder)).unwrap();
    }
    fixture.rekey(ArchiveMode::Encrypted, None, Some(NEW_PASSWORD));
    let here = write(&fixture, "after-copy", true);
    for entry in REGISTRY.iter().filter(|r| r.name != "onboarding") {
        if entry.name == "installed-schedule" && here[entry.name] == "manual" {
            continue;
        }
        assert_ne!(
            saved[entry.name], here[entry.name],
            "restore fixture did not change {}",
            entry.name
        );
    }
    w::run_full_archive_restore(
        &fixture.session,
        None,
        &vault_core::SnapshotRestoreRequest { snapshot_path: path },
    )
    .unwrap();
    let vault = fixture.vault();
    assert_eq!(
        vault_core::load_config(vault.paths()).unwrap().archive_mode,
        ArchiveMode::Encrypted
    );
    vault_core::Vault::unlock_data_key(vault.paths(), NEW_PASSWORD).unwrap();
    compare(
        "restore",
        &expected(Operation::Restore, &saved, &here, &here),
        observe(&fixture.session, None),
    );
}

#[test]
fn rejoin() {
    let fixture = Fixture::new(false);
    let saved = write(&fixture, "handoff", false);
    let paths = fixture.vault().paths().clone();
    rollback::detach(&paths, Some(&fixture.vault()), None, None).unwrap();
    fixture.session.close_vault().unwrap();
    assert_eq!(
        vault_core::admission::root_layout(&fixture.root).unwrap(),
        vault_layout::ArchiveLayout::BrowsingV1
    );
    rollback::resolve(&paths, None, true, None, None).unwrap();
    fixture.reopen(false);
    preserved(&fixture.session, Operation::Rejoin, &saved, "take the conversations back");
}

/// Returns the destination with the file imported, and what it held when new, before the import
/// and after it.
fn move_file(populated: bool) -> (Fixture, [Values; 3]) {
    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("move.pathkeep");
    let source = {
        let donor = Fixture::new(false);
        let source = write(&donor, "donor", false);
        let safety_copy = copy(&donor.session);
        w::export_app_data(&donor.vault(), bundle.clone(), EXPORT_PASSWORD).unwrap();
        inspect_move(&bundle, Path::new(&safety_copy).strip_prefix(&donor.root).unwrap());
        source
    };
    let fixture = Fixture::new(false);
    let empty = observe(&fixture.session, None);
    let local = if populated { write(&fixture, "destination", true) } else { empty.clone() };
    let target = if populated {
        fixture.root.clone()
    } else {
        fixture.session.close_vault().unwrap();
        let root = fixture.sandbox.path().join("empty");
        // Fixture holds the environment mutex and restores the override after this test.
        unsafe {
            std::env::set_var("CHB_PROJECT_ROOT", &root);
        }
        root
    };
    let paths = vault_core::project_paths_with_root(&target);
    let lease = fixture.session.begin_maintenance().unwrap();
    let (_, installed_archive) = w::apply_import(
        &paths,
        fixture.session.current_vault().as_ref(),
        fixture.session.owner(),
        bundle,
        vault_core::ApplyImportOptions {
            confirm_overwrite: true,
            source_archive_key: Some(EXPORT_PASSWORD.into()),
        },
    )
    .unwrap();
    fixture
        .session
        .install_archive(
            installed_archive,
            Some(EXPORT_PASSWORD.into()),
            w::KeychainAfterInstall::AsSaved,
        )
        .unwrap();
    drop(lease);
    let copies = w::list_recovery_snapshots().unwrap();
    assert_eq!(copies.len(), usize::from(populated), "a donor safety copy crossed machines");
    let expected = expected(
        if populated { Operation::MovePopulated } else { Operation::MoveEmpty },
        &source,
        &local,
        &empty,
    );
    let imported = observe(&fixture.session, None);
    compare("move import", &expected, imported.clone());
    (fixture, [empty, local, imported])
}
#[test]
fn import_empty() {
    move_file(false);
}
#[test]
fn import_populated() {
    move_file(true);
}

/// The undo the import offers: restoring the copy it made of the archive it replaced. That copy
/// holds this computer's values from before the import; what a restore keeps stays as the
/// import left it.
#[test]
fn undo_import() {
    let (fixture, [empty, before, imported]) = move_file(true);
    let [copy] = &w::list_recovery_snapshots().unwrap()[..] else {
        panic!("the import left more or fewer than one safety copy")
    };
    let saved = Path::new(&copy.path);
    assert!(saved.join("sidecars/intelligence-blobs").is_dir());
    let checkpoints = before["browsing-files"]["checkpoints"].as_array().unwrap();
    assert!(!checkpoints.is_empty());
    for path in checkpoints {
        assert!(saved.join(path.as_str().unwrap()).is_dir());
    }
    w::run_full_archive_restore(
        &fixture.session,
        None,
        &vault_core::SnapshotRestoreRequest { snapshot_path: copy.path.clone() },
    )
    .unwrap();
    compare(
        "restore the copy made before the import",
        &expected(Operation::Restore, &before, &imported, &empty),
        observe(&fixture.session, None),
    );
    let redo = w::list_recovery_snapshots()
        .unwrap()
        .into_iter()
        .find(|snapshot| snapshot.path != copy.path)
        .unwrap();
    w::run_full_archive_restore(
        &fixture.session,
        Some(EXPORT_PASSWORD),
        &vault_core::SnapshotRestoreRequest { snapshot_path: redo.path },
    )
    .unwrap();
    assert_eq!(browsing::browsing_files(&fixture.session, None), imported["browsing-files"]);
    assert!(saved.join("sidecars/intelligence-blobs").is_dir());
    for path in checkpoints {
        assert!(saved.join(path.as_str().unwrap()).is_dir());
    }
}

#[test]
fn wipe() {
    let fixture = Fixture::new(false);
    let fresh = observe(&fixture.session, None);
    let initial = fixture.vault().config().clone();
    fixture.rekey(ArchiveMode::Encrypted, None, Some(PASSWORD));
    write(&fixture, "wipe", false);
    w::store_data_key_in_keyring(
        &vault_core::Vault::unlock_data_key(fixture.vault().paths(), PASSWORD).unwrap(),
    )
    .unwrap();
    assert!(w::read_database_key_from_keyring().unwrap().is_some());
    let plan = w::preview_schedule_plan(None, None, None).unwrap();

    copy(&fixture.session);
    let report = w::wipe_all_data("DELETE", || fixture.session.close_vault()).unwrap();
    assert_eq!(report.schedule_removed, plan.apply_supported);
    assert!(report.schedule_error.is_none());
    for path in expected_root::files_under(&fixture.root).unwrap() {
        // On automatic-install platforms removal writes its own scheduler audit.
        assert!(
            expected_root::classify(&path).is_some_and(|p| p.survives_wipe)
                || (report.schedule_removed
                    && path
                        .strip_prefix("audit/scheduler/remove-")
                        .is_some_and(|name| !name.contains('/') && name.ends_with(".json"))),
            "wipe left {path}"
        );
    }
    assert!(vault_platform::keyring_get_provider_api_key(settings::PROVIDER).unwrap().is_none());
    assert!(w::read_database_key_from_keyring().unwrap().is_none());
    // After the physical check, reopen every logical reader in a new archive on the same device.
    w::initialize_archive_database_with_progress(&fixture.session, &initial, None, |_| {}).unwrap();
    preserved(&fixture.session, Operation::Wipe, &fresh, "first run after wipe");
}

fn inspect_move(bundle: &Path, copy: &Path) {
    use vault_core::migration::{extract_bundle_into_cancel, read_and_validate_manifest};
    let dir = tempfile::tempdir().unwrap();
    let manifest = read_and_validate_manifest(bundle).unwrap();
    extract_bundle_into_cancel(bundle, dir.path(), &manifest, &Default::default()).unwrap();
    let envelope =
        vault_crypto::read_envelope_file(&dir.path().join("archive/keys.envelope")).unwrap();
    let key = vault_crypto::Envelope::parse(&envelope)
        .unwrap()
        .unwrap(EXPORT_PASSWORD.as_bytes())
        .unwrap();
    let mut bytes = Vec::new();
    vault_crypto::decrypt_artifact(dir.path(), "config/config.json", &key, &mut bytes, || false)
        .unwrap();
    let portable: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(portable.get("captureInstallation").is_none());
    assert_eq!(portable["rememberDatabaseKeyInKeyring"], false);
    assert_eq!(portable["appLock"], json!(vault_core::AppLockConfig::default()));
    assert_eq!(portable["capturePolicy"], json!(vault_core::CapturePolicy::default()));
    for name in ["onboardingChoices", "agentViewer", "dismissedAgentHints"] {
        assert!(portable.get(name).is_none(), "{name} traveled");
    }
    vault_crypto::read_artifact(dir.path(), "archive/portable-artifacts.pkf", &key, |input| {
        for entry in tar::Archive::new(input).entries()? {
            let entry = entry?;
            assert!(
                !entry.path()?.starts_with(copy),
                "move file carried the donor'session safety copy"
            );
        }
        Ok(())
    })
    .unwrap();
}
