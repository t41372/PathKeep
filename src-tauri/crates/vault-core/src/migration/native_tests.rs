//! Responsibilities: portable native bundle behavior on real temporary roots.
//! Not responsible for: SQLCipher's legacy export API or UI confirmation text.
//! Failure modes: omitted canonical/evidence/agent rows or saved page text, derived leakage, wrong
//! export password, tamper accepted, fresh-root import requires an existing archive.
use super::*;
use vault_store::{Db, Priority};

#[test]
fn export_then_import_into_an_empty_root_round_trips_native_tables() {
    for key in [None, Some([53; 32])] {
        let source = crate::Vault::open_temp_with_key(key).unwrap();
        let search_pause = source.search().pause();
        crate::store_schema::tests::seed_maintenance(&source);
        let expected = crate::store_schema::tests::maintenance_rows(
            &source,
            &[Db::Archive, Db::SourceEvidence, Db::Agent],
        );
        for db in [Db::Archive, Db::SourceEvidence, Db::Agent] {
            source
                .store()
                .write(db, Priority::Batch, |s| {
                    s.execute(
                        "CREATE TABLE bundle_sentinel(id INTEGER PRIMARY KEY,value BLOB)",
                        (),
                    )?;
                    s.execute("INSERT INTO bundle_sentinel VALUES(1,X'0001FF')", ())?;
                    Ok(())
                })
                .unwrap();
        }
        // Saved page text lives beside the databases and can't always be fetched again.
        let page_text = std::path::Path::new("generic-readable/ab/abcdef.txt");
        let blob = source.paths().intelligence_blobs_dir.join(page_text);
        std::fs::create_dir_all(blob.parent().unwrap()).unwrap();
        std::fs::write(&blob, "saved article body").unwrap();
        let output = tempfile::tempdir().unwrap();
        let bundle = output.path().join("portable.pathkeep");
        let exported =
            native::export(&source, &bundle, "export password", Default::default(), |_| {})
                .unwrap();
        assert!(exported.manifest.files.iter().all(|f| !f.path.starts_with("derived/")));
        let root = tempfile::tempdir().unwrap();
        let paths = crate::project_paths_with_root(root.path());
        let preview = native::preview(&paths, &bundle).unwrap();
        assert!(!preview.will_overwrite_existing);
        let options = ApplyImportOptions {
            confirm_overwrite: true,
            source_archive_key: Some("export password".into()),
        };
        let (_, imported) =
            native::import(&paths, None, None, &bundle, &options, Default::default()).unwrap();
        // The imported archive's search index rebuilds on open; what it may write back
        // to the archive must leave consistent rows as they were exported.
        imported.vault.search().cycle().unwrap();
        assert_eq!(
            crate::store_schema::tests::maintenance_rows(
                &imported.vault,
                &[Db::Archive, Db::SourceEvidence, Db::Agent]
            ),
            expected
        );
        for db in [Db::Archive, Db::SourceEvidence, Db::Agent] {
            assert_eq!(
                imported
                    .vault
                    .store()
                    .read(db, |s| s.query_one("SELECT value FROM bundle_sentinel", (), |r| Ok(
                        r.get::<Vec<u8>>(0)?
                    )))
                    .unwrap(),
                vec![0, 1, 255]
            );
        }
        assert_eq!(
            std::fs::read_to_string(paths.intelligence_blobs_dir.join(page_text)).unwrap(),
            "saved article body"
        );
        imported.vault.close().unwrap();
        assert!(crate::Vault::unlock_data_key(&paths, "wrong").is_err());
        assert!(crate::Vault::unlock_data_key(&paths, "export password").is_ok());
        drop(search_pause);
    }
}

#[test]
fn wrong_export_password_and_changed_database_bytes_preserve_the_target() {
    let source = crate::Vault::open_temp().unwrap();
    let files = tempfile::tempdir().unwrap();
    let bundle = files.path().join("bundle.pathkeep");
    native::export(&source, &bundle, "export password", Default::default(), |_| {}).unwrap();
    let (_root, target, _) = crate::maintenance::tests::encrypted();
    let paths = target.paths().clone();
    let envelope = std::fs::read(paths.app_root.join("archive/keys.envelope")).unwrap();
    let wrong = ApplyImportOptions {
        confirm_overwrite: true,
        source_archive_key: Some("wrong password".into()),
    };
    assert!(
        native::import(&paths, Some(&target), None, &bundle, &wrong, Default::default()).is_err()
    );
    assert_eq!(std::fs::read(paths.app_root.join("archive/keys.envelope")).unwrap(), envelope);
    let damaged = files.path().join("damaged.pathkeep");
    let mut original = zip::ZipArchive::new(std::fs::File::open(&bundle).unwrap()).unwrap();
    let mut output = zip::ZipWriter::new(std::fs::File::create(&damaged).unwrap());
    for index in 0..original.len() {
        let mut entry = original.by_index(index).unwrap();
        let name = entry.name().unwrap().into_owned();
        output.start_file(name.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
        if name == "archive/history-vault.db" {
            output.write_all(b"changed database").unwrap();
        } else {
            std::io::copy(&mut entry, &mut output).unwrap();
        }
    }
    output.finish().unwrap();
    let correct = ApplyImportOptions {
        confirm_overwrite: true,
        source_archive_key: Some("export password".into()),
    };
    assert!(
        native::import(&paths, Some(&target), None, &damaged, &correct, Default::default())
            .is_err()
    );
    assert!(target.store().is_open());
    assert_eq!(std::fs::read(paths.app_root.join("archive/keys.envelope")).unwrap(), envelope);
}

#[test]
fn export_cannot_replace_the_live_archive_or_its_configuration() {
    let vault = crate::Vault::open_temp().unwrap();
    for path in [&vault.paths().archive_db, &vault.paths().config_path] {
        let error = native::export(&vault, path, "export password", Default::default(), |_| {})
            .unwrap_err();
        assert!(error.to_string().contains("export-target-is-managed"));
    }
    assert!(vault.store().is_open());
    assert_eq!(
        vault
            .store()
            .read(Db::Archive, |s| s
                .query_one("SELECT count(*) FROM pages", (), |r| Ok(r.get::<i64>(0)?)))
            .unwrap(),
        0
    );
}

#[test]
fn portable_provenance_is_encrypted_relocated_and_replayable_on_an_empty_root() {
    use browser_history_fixtures::{ChromiumHistoryFixture, ChromiumUrlRow, ChromiumVisitRow};
    for key in [None, Some([31; 32])] {
        let source = crate::Vault::open_temp_with_key(key).unwrap();
        let checkpoint = source.paths().raw_snapshots_dir.join("chrome-safe").join("checkpoint");
        std::fs::create_dir_all(&checkpoint).unwrap();
        ChromiumHistoryFixture::new()
            .add_url(ChromiumUrlRow {
                id: 100,
                url: "https://portable-artifact.test/secret".into(),
                title: Some("SENSITIVE PORTABLE CHECKPOINT".into()),
                visit_count: 1,
                typed_count: 0,
                last_visit_unix_ms: 1_800_000_000_000,
                hidden: false,
            })
            .add_visit(ChromiumVisitRow {
                id: 100,
                url_id: 100,
                visit_time_unix_ms: 1_800_000_000_000,
                from_visit: None,
                transition: Some(1),
                visit_duration_micros: None,
                is_known_to_sync: false,
                visited_link_id: None,
                external_referrer_url: None,
                app_id: None,
            })
            .write(&checkpoint.join("History"))
            .unwrap();
        let audit = source.paths().manifests_dir.join("portable.json");
        std::fs::create_dir_all(audit.parent().unwrap()).unwrap();
        std::fs::write(&audit, b"{\"provenance\":\"kept\"}").unwrap();
        let checkpoint_path = checkpoint.display().to_string();
        let audit_path = audit.display().to_string();
        let audit_hash = crate::utils::sha256_hex(&std::fs::read(&audit).unwrap());
        source.store().write(Db::Archive,Priority::Batch,move |s|{
            s.execute("INSERT INTO source_profiles(id,profile_key,browser_kind,browser_family,profile_name,profile_path,discovered_at) VALUES(1,'chrome:Default','chrome','chromium','Default','/fixture','2026-10-06T00:00:00Z')",())?;
            s.execute("INSERT INTO runs(id,run_type,trigger,started_at,finished_at,status,profile_scope_json,stats_json,warnings_json) VALUES(41,'backup','manual','2026-10-06T00:00:00Z','2026-10-06T00:00:00Z','success','[\"chrome:Default\"]','{}','[]')",())?;
            s.execute("INSERT INTO snapshots(run_id,file_path,file_size,reason,created_at) VALUES(41,?1,1,'raw-source-checkpoint','2026-10-06T00:00:00Z')",[checkpoint_path])?;
            s.execute("INSERT INTO manifests(run_id,content_hash,row_counts_json,created_at,file_path) VALUES(41,?1,'{}','2026-10-06T00:00:00Z',?2)",vault_store::params![audit_hash,audit_path])?;
            for name in ["snapshots","manifests","sourceProfiles"] {s.execute("UPDATE archive_totals SET value=1 WHERE name=?1",[name])?;}
            Ok(())
        }).unwrap();
        let files = tempfile::tempdir().unwrap();
        let bundle = files.path().join("portable.pathkeep");
        native::export(&source, &bundle, "portable password", Default::default(), |_| {}).unwrap();
        let bytes = std::fs::read(&bundle).unwrap();
        let needle = b"https://portable-artifact.test/secret";
        assert!(!bytes.windows(needle.len()).any(|b| b == needle));
        let target = tempfile::tempdir().unwrap();
        let paths = crate::project_paths_with_root(target.path());
        let (_, installed) = native::import(
            &paths,
            None,
            None,
            &bundle,
            &ApplyImportOptions {
                confirm_overwrite: true,
                source_archive_key: Some("portable password".into()),
            },
            Default::default(),
        )
        .unwrap();
        // Looked up by the text of the path this computer writes: its own separators throughout.
        let imported = paths.raw_snapshots_dir.join("chrome-safe").join("checkpoint");
        assert_eq!(
            std::fs::read(imported.join("History")).unwrap(),
            std::fs::read(checkpoint.join("History")).unwrap()
        );
        assert_eq!(
            std::fs::read(paths.manifests_dir.join("portable.json")).unwrap(),
            std::fs::read(&audit).unwrap()
        );
        let restored = crate::run_snapshot_restore(
            &installed.vault,
            &crate::SnapshotRestoreRequest { snapshot_path: imported.display().to_string() },
        )
        .unwrap();
        assert_eq!(restored.run.unwrap().new_visits, 1);
    }
}

#[test]
fn device_policy_is_removed_from_a_move_file_and_kept_at_its_destination() {
    let vault = crate::Vault::open_temp().unwrap();
    let mut config = vault.config().clone();
    config.capture_policy.read_git = false;
    config.agent_viewer.mcp_may_read = true;
    config.capture_policy.selection_ref = Some("source-grant".into());
    config.capture_policy.pending_first_save = Some("source-request".into());
    config.capture_policy.empty_tools_chosen = true;
    config.dismissed_agent_hints.insert(crate::AgentHint::Intro);
    let source = vault.with_config(config);
    let bundle_dir = tempfile::tempdir().unwrap();
    let bundle = bundle_dir.path().join("policy.pathkeep");
    native::export(&source, &bundle, "export", Default::default(), |_| {}).unwrap();
    let (_root, target, _) = crate::maintenance::tests::encrypted();
    let mut config = target.config().clone();
    config.capture_policy.browsing = crate::KindState::Paused;
    config.capture_policy.agent_history = crate::KindState::On;
    config.capture_policy.selection_ref = Some("destination-grant".into());
    config.capture_policy.enabled_tools.insert(crate::AgentTool::Pi);
    let dir = bundle_dir.path().join("approved-pi");
    std::fs::create_dir(&dir).unwrap();
    let source =
        agent_history::SourceRoot { harness: agent_history::Harness::Pi, root: dir.clone() };
    let root_id = agent_history::capture::root_identity(&source).unwrap();
    let pinned = agent_history::capture::directory_handle(&source.root).unwrap();
    let directory = agent_history::capture::directory_identity(&pinned).unwrap();
    drop(pinned);
    let descriptor =
        serde_json::json!([{"tool":"pi","path":dir,"id":root_id,"directory":directory}])
            .to_string();
    target
        .store()
        .write(Db::AgentHistoryEvidence, Priority::Interactive, move |s| {
            s.execute(
            "INSERT INTO ah_capture_selections(id,descriptor_json) VALUES('destination-grant',?1)",
            [descriptor],
        )?;
            Ok(())
        })
        .unwrap();
    config.agent_viewer.reader_show_thinking = false;
    config.dismissed_agent_hints.insert(crate::AgentHint::AutoDelete);
    crate::save_config(&crate::ControlGate::acquire(target.paths()), &config).unwrap();
    let options =
        ApplyImportOptions { confirm_overwrite: true, source_archive_key: Some("export".into()) };
    // The same immutable selection still resolves even when its removable media is offline.
    let matching = bundle_dir.path().join("matching.pathkeep");
    native::export(&target, &matching, "export", Default::default(), |_| {}).unwrap();
    std::fs::remove_dir(dir).unwrap();
    let (_, same) = native::import(
        target.paths(),
        Some(&target),
        None,
        &matching,
        &options,
        Default::default(),
    )
    .unwrap();
    assert_eq!(same.vault.config().capture_policy, config.capture_policy);
    let target = same.vault;
    let (_, installed) =
        native::import(target.paths(), Some(&target), None, &bundle, &options, Default::default())
            .unwrap();
    assert_eq!(installed.vault.config().agent_viewer, config.agent_viewer);
    assert_eq!(installed.vault.config().dismissed_agent_hints, config.dismissed_agent_hints);
    let policy = &installed.vault.config().capture_policy;
    assert_eq!(policy.agent_history, crate::KindState::On);
    assert_eq!(policy.browsing, crate::KindState::Paused);
    assert_eq!(policy.selection_ref, None);
    assert!(policy.enabled_tools.is_empty() && policy.pending_first_save.is_none());
    assert_eq!(
        crate::load_config(&crate::project_paths_with_root(&installed.previous_files))
            .unwrap()
            .capture_policy,
        Default::default()
    );
    // Inspect the control inside the bundle as well: preserving the destination by
    // itself would hide a leak of the source choices in the portable file.
    let key = native::bundle_key(&bundle, "export").unwrap();
    let copied = native::source_control(&bundle, &key).unwrap();
    let copied = crate::config::decode_config(&bundle, &copied).unwrap().config;
    assert_eq!(copied.agent_viewer, Default::default());
    assert!(copied.dismissed_agent_hints.is_empty());
    assert_eq!(copied.capture_policy, Default::default());
}

/// A future writer's format-3 bundle has an authenticated database member
/// and a matching manifest. Exercise the import entry point on both branches.
#[test]
fn a_move_refuses_a_future_reader_on_empty_and_populated_destinations() {
    use std::{fs, io::Write};
    use vault_layout::ArtifactId;
    const R: Db = Db::AgentHistoryReadModel;
    const PASSWORD: &str = "synthetic move key";
    let source = crate::Vault::open_temp_with_key(None).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let original = temp.path().join("current.pathkeep");
    let exported =
        native::export(&source, &original, PASSWORD, Default::default(), |_| {}).unwrap();
    let key = native::bundle_key(&original, PASSWORD).unwrap();
    let ticket = source
        .store()
        .read(Db::AgentHistoryEvidence, |s| {
            s.query_one("SELECT ticket FROM ah_pair_seal", (), |r| Ok(r.get::<String>(0)?))
        })
        .unwrap();
    let name = vault_layout::portable_entry(ArtifactId::AgentHistoryReadModel);
    let root = tempfile::tempdir_in(temp.path()).unwrap();
    let mut cfg = vault_store::Config::new(root.path());
    cfg.databases = vec![Db::Scratch, R];
    let mut steps = agent_history::schema_steps(R);
    steps.push(vault_store::Migration::sql(
        crate::store_schema::schema_version(R) + 1,
        "CREATE TABLE future_reader(id INTEGER)",
    ));
    cfg.migrations.register(R, steps);
    let reader = vault_store::Store::open(cfg).unwrap();
    let seal = ticket;
    reader
        .write(R, Priority::Batch, move |s| {
            s.execute("INSERT INTO ah_pair_seal VALUES(1,?1)", [seal])?;
            Ok(())
        })
        .unwrap();
    let member = root.path().join("sealed.db");
    reader
        .pause()
        .unwrap()
        .copy_database(
            R,
            member.clone(),
            Some(*key.derive(vault_layout::database_spec(R).key).expose_bytes()),
            Default::default(),
            |_| {},
        )
        .unwrap();
    let bytes = fs::read(member).unwrap();
    let bundle = root.path().join("move.pathkeep");
    let mut zip = zip::ZipArchive::new(fs::File::open(&original).unwrap()).unwrap();
    let mut out = zip::ZipWriter::new(fs::File::create(&bundle).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for i in 0..zip.len() {
        let file = zip.by_index(i).unwrap();
        if ![name, MANIFEST_ZIP_PATH, MANIFEST_SHA_ZIP_PATH]
            .contains(&file.name().unwrap().as_ref())
        {
            out.raw_copy_file(file).unwrap();
        }
    }
    let mut manifest = exported.manifest.clone();
    let info = manifest.files.iter_mut().find(|f| f.path == name).unwrap();
    info.size_bytes = bytes.len() as u64;
    info.sha256 = crate::utils::sha256_hex(&bytes);
    let json = serde_json::to_vec(&manifest).unwrap();
    for (entry, data) in [
        (name, bytes),
        (MANIFEST_ZIP_PATH, json.clone()),
        (MANIFEST_SHA_ZIP_PATH, crate::utils::sha256_hex(&json).into_bytes()),
    ] {
        out.start_file(entry, options).unwrap();
        out.write_all(&data).unwrap();
    }
    out.finish().unwrap();
    for populated in [false, true] {
        let empty = tempfile::tempdir().unwrap();
        let current = populated.then(|| crate::Vault::open_temp_with_key(None).unwrap());
        let empty_paths = crate::project_paths_with_root(empty.path());
        let paths = current.as_ref().map_or(&empty_paths, |v| v.paths());
        let before =
            current.as_ref().map(|v| v.agent_history().unwrap().reader_instance().to_owned());
        let result = native::import(
            paths,
            current.as_ref(),
            None,
            &bundle,
            &ApplyImportOptions {
                confirm_overwrite: true,
                source_archive_key: Some(PASSWORD.into()),
            },
            Default::default(),
        );
        assert!(result.is_err());
        assert_eq!(
            before,
            current.as_ref().map(|v| v.agent_history().unwrap().reader_instance().to_owned())
        );
        if !populated {
            assert!(!paths.archive_db.exists());
        }
    }
}

/// Native moves always install encryption. The v0.3 converter can also supply a plaintext
/// stage. The shared install must carry the saved run journal across either key boundary.
#[test]
fn ask_import_copies_only_chat_journals_across_encryption_modes() {
    use crate::store_schema::tests::{maintenance_rows, seed_maintenance};
    for local_key in [None, Some([27; 32])] {
        for file_key in [None, Some([83; 32])] {
            let local = crate::Vault::open_temp_with_key(local_key).unwrap();
            seed_maintenance(&local);
            let expected = maintenance_rows(&local, &[Db::Agent]);
            crate::begin_agent_run(
                &local,
                &crate::BeginAgentRun { id: "unsaved".into(), ..Default::default() },
            )
            .unwrap();

            let staged = crate::Vault::open_temp_with_key(file_key).unwrap();
            crate::begin_agent_run(
                &staged,
                &crate::BeginAgentRun {
                    id: "superseded".into(),
                    conversation_id: Some("sample".into()),
                    ..Default::default()
                },
            )
            .unwrap();

            // One populated plaintext archive is opened from the refusal screen.
            let current = if local_key.is_none() && file_key.is_none() {
                local.close().unwrap();
                None
            } else {
                Some(&local)
            };
            ask::keep_local(local.paths(), current, &staged, &Default::default()).unwrap();
            assert_eq!(maintenance_rows(&staged, &[Db::Agent]), expected);
        }
    }
}

#[test]
fn import_from_recovery_keeps_the_files_chats_if_local_ask_is_unreadable() {
    let donor = crate::Vault::open_temp().unwrap();
    crate::begin_agent_run(
        &donor,
        &crate::BeginAgentRun {
            id: "donor-run".into(),
            conversation_id: Some("donor-chat".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("move.pathkeep");
    native::export(&donor, &bundle, "move password", Default::default(), |_| {}).unwrap();

    let local = crate::Vault::open_temp().unwrap();
    let paths = local.paths();
    local.close().unwrap();
    let ask = vault_layout::database_path(Db::Agent);
    let damaged = b"unreadable Ask store";
    std::fs::write(paths.app_root.join(ask), damaged).unwrap();
    let options = ApplyImportOptions {
        confirm_overwrite: true,
        source_archive_key: Some("move password".into()),
    };
    let (_, installed) =
        native::import(paths, None, None, &bundle, &options, Default::default()).unwrap();
    assert!(crate::load_agent_run(&installed.vault, "donor-run").unwrap().is_some());
    assert_eq!(std::fs::read(installed.previous_files.join(ask)).unwrap(), damaged);
}
