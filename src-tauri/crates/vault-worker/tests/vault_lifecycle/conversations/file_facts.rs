//! A restored safety copy may reuse this machine's file facts. A portable
//! installation must learn them from a local read, even at the original path.
use super::*;

fn backup(vault: &Vault, root: &SourceRoot) -> (u64, u64) {
    let archive = vault.agent_history().unwrap();
    let lease = archive.reserve_backup(Default::default()).unwrap();
    let report = lease
        .execute(archive.start_backup_run().unwrap(), std::slice::from_ref(root), vec![])
        .unwrap();
    (report.captured, lease.source_bytes_read())
}

fn seed(fixture: &Fixture) -> (SourceRoot, std::path::PathBuf) {
    let root = SourceRoot {
        harness: agent_history::Harness::Pi,
        root: fixture.sandbox.path().join("native"),
    };
    let file = fixtures::pi(&root.root, "/synthetic", "file-facts", "question");
    std::thread::sleep(std::time::Duration::from_millis(2100));
    assert_eq!(backup(&fixture.vault(), &root).0, 1);
    assert_eq!(backup(&fixture.vault(), &root), (0, 0));
    (root, file)
}

#[test]
fn a_restored_copy_rechecks_a_file_changed_since_the_copy() {
    let fixture = Fixture::new(false);
    let (root, file) = seed(&fixture);
    fixture.rekey(ArchiveMode::Encrypted, None, Some(PASSWORD));
    let snapshot = safety_snapshot();
    let changed = fs::read_to_string(&file).unwrap().replace("question", "QUESTION");
    fs::write(&file, changed).unwrap();
    vault_worker::run_full_archive_restore(
        &fixture.session,
        Some(PASSWORD),
        &vault_core::SnapshotRestoreRequest { snapshot_path: snapshot.display().to_string() },
    )
    .unwrap();
    assert_eq!(backup(&fixture.vault(), &root).0, 1);
}

#[test]
fn a_move_export_contains_no_local_file_facts() {
    let fixture = Fixture::new(false);
    let (root, file) = seed(&fixture);
    let vault = fixture.vault();
    let bundle = fixture.root.join("exports/pathkeep/format-3/facts.pathkeep");
    vault_worker::export_app_data(&vault, bundle.clone(), EXPORT_PASSWORD).unwrap();
    assert_eq!(backup(&vault, &root), (0, 0));
    let contents = tempfile::tempdir().unwrap();
    let manifest = vault_core::migration::read_and_validate_manifest(&bundle).unwrap();
    vault_core::migration::extract_bundle_into_cancel(
        &bundle,
        contents.path(),
        &manifest,
        &Default::default(),
    )
    .unwrap();
    let envelope =
        vault_crypto::read_envelope_file(&contents.path().join("archive/keys.envelope")).unwrap();
    let key = vault_crypto::Envelope::parse(&envelope)
        .unwrap()
        .unwrap(EXPORT_PASSWORD.as_bytes())
        .unwrap();
    let db = vault_store::Db::AgentHistoryEvidence;
    let entry = vault_layout::portable_entry(vault_layout::ArtifactId::AgentHistoryEvidence);
    vault
        .store()
        .pause()
        .unwrap()
        .with_staged_input(
            db,
            contents.path().join(entry),
            Some(*key.derive(vault_layout::database_spec(db).key).expose_bytes()),
            |s| {
                assert_eq!(
                    s.query_one("SELECT count(*) FROM incoming.ah_sources", (), |r| Ok(
                        r.get::<i64>(0)?
                    ))?,
                    1
                );
                assert_eq!(
                    s.query_one("SELECT count(*) FROM incoming.ah_file_facts", (), |r| Ok(r
                        .get::<i64>(
                        0
                    )?))?,
                    0
                );
                Ok(())
            },
        )
        .unwrap();
    let target = fixture.sandbox.path().join("destination");
    fs::create_dir_all(&target).unwrap();
    unsafe {
        std::env::set_var("CHB_PROJECT_ROOT", &target);
    }
    let session = vault_worker::VaultSession::default();
    let lease = session.begin_maintenance().unwrap();
    let (_, installed) = vault_worker::apply_import(
        &vault_core::project_paths_with_root(&target),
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
    let (captured, read) = backup(&session.vault().unwrap(), &root);
    assert_eq!(captured, 0);
    assert!(read >= fs::metadata(file).unwrap().len());
}
