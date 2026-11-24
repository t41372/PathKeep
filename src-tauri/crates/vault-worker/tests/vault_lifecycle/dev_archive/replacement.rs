//! Admission, crash recovery, evidence preservation and phase measurements on private fixtures.
use super::*;

fn digest_family(root: &Path, role: vault_store::Db) -> Vec<Option<String>> {
    use vault_layout::CompanionUse;
    vault_layout::database_spec(role)
        .companions
        .suffixes(CompanionUse::Install)
        .iter()
        .map(|suffix| {
            let name = format!("{}{suffix}", vault_layout::database_path(role));
            fs::read(root.join(name)).ok().map(|bytes| vault_core::utils::sha256_hex(&bytes))
        })
        .collect()
}
#[test]
fn a_reader_rejects_lexical_and_semantic_commits_from_another_instance() {
    let (f, v, expected) = open_development_archive();
    let a = v.agent_history().unwrap();
    let renamed = &by_native_id(&a)[expected["renamed"]["nativeId"].as_str().unwrap()];
    assert!(search(&a, "quillwort").contains(&renamed.id));
    let index = vault_layout::path(&f.root, vault_layout::ArtifactId::AgentHistorySearch);
    let path = index.join("meta.json");
    let mut meta: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut payload: Value = serde_json::from_str(meta["payload"].as_str().unwrap()).unwrap();
    assert_eq!(payload["reader_instance"], a.reader_instance());
    payload["reader_instance"] = json!("earlier-instance");
    meta["payload"] = json!(payload.to_string());
    fs::write(&path, serde_json::to_vec(&meta).unwrap()).unwrap();
    assert!(a.index_lag().unwrap().indexed_through.is_none());
    let files = a.semantic_files(&Default::default()).unwrap();
    fs::create_dir_all(files.path()).unwrap();
    let mut manifest = json!({"generation":"generation-1","provider":"fixture","model":"fixture","endpoint":"",
        "projection":0,"marks":0,"passages":0,"vectors":0,"dimension":1,"vectorPages":0,"addressPages":0,"builtAt":0});
    for instance in [None, Some("earlier-instance"), Some(a.reader_instance())] {
        if let Some(id) = instance {
            manifest["readerInstance"] = json!(id);
        }
        files.write(None, "current", &serde_json::to_vec(&manifest).unwrap()).unwrap();
        assert_eq!(
            vault_core::ai::conversation_vectors::current(&a).unwrap().is_some(),
            instance == Some(a.reader_instance())
        );
    }
}

const OLD: &str = "fixture-prior-parser-id";

fn record_prior_id(path: &Path) -> String {
    let db = rusqlite::Connection::open(path).unwrap();
    let id: String = db
        .query_row("SELECT conversation_id FROM ah_user_state WHERE starred=1", [], |r| r.get(0))
        .unwrap();
    for table in ["ah_user_state", "ah_source_conversations", "ah_conversation_digests"] {
        db.execute(
            &format!("UPDATE {table} SET conversation_id=?1 WHERE conversation_id=?2"),
            [OLD, &id],
        )
        .unwrap();
    }
    id
}

fn canonical_e(root: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open_with_flags(
        root.join(vault_layout::database_path(vault_store::Db::AgentHistoryEvidence)),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
}

/// Migration may change pages, tickets and recovery metadata. Compare every
/// revision digest, manifest link and stored chunk, including its encoded blob.
pub(super) fn saved_bytes(root: &Path) -> Vec<Vec<Vec<rusqlite::types::Value>>> {
    let db = canonical_e(root);
    [
        "SELECT id,source_id,digest,byte_len,bytes_retained,manifest_revision_id,codec FROM ah_revisions ORDER BY id",
        "SELECT revision_id,ordinal,chunk_hash,byte_len,byte_offset FROM ah_revision_chunks ORDER BY revision_id,ordinal",
        "SELECT hash,codec,data FROM ah_chunks ORDER BY hash",
    ].iter().map(|sql| {
        let mut stmt = db.prepare(sql).unwrap();
        let columns = stmt.column_count();
        stmt.query_map([], |r|(0..columns).map(|i|r.get(i)).collect::<rusqlite::Result<Vec<_>>>()).unwrap()
            .collect::<rusqlite::Result<Vec<_>>>().unwrap()
    }).collect()
}

fn evidence_version(db: &rusqlite::Connection) -> i64 {
    db.query_row("SELECT max(version) FROM __pk_migrations", [], |r| r.get(0)).unwrap()
}

pub(super) fn assert_current_e(root: &Path) {
    let db = canonical_e(root);
    assert_eq!(
        evidence_version(&db),
        vault_core::store_schema::schema_version(vault_store::Db::AgentHistoryEvidence)
    );
}

pub(super) fn assert_stage_clean(root: &Path) {
    // The archive has a permanent staging container. Each operation owns a child.
    let staging = root.join("staging");
    assert!(
        !staging.exists() || fs::read_dir(staging).unwrap().next().is_none(),
        "abandoned workspace"
    );
}

fn assert_no_e_copy(root: &Path) {
    fn visit(dir: &Path) {
        if !dir.exists() {
            return;
        }
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                visit(&entry.path());
            } else {
                let name = entry.file_name();
                assert!(
                    !["agent-history.db", "evidence.db"]
                        .iter()
                        .any(|p| name.to_string_lossy().starts_with(p)),
                    "found staged evidence {name:?}"
                );
            }
        }
    }
    visit(&root.join("staging"));
}

#[test]
fn a_changed_id_keeps_its_star_before_and_after_the_first_canonical_edit() {
    // A returned open must already have committed the session 3 change in E.
    let (f, expected) = unpack_development_archive();
    let path = f.root.join(vault_layout::database_path(vault_store::Db::AgentHistoryEvidence));
    let current = record_prior_id(&path);
    let before = saved_bytes(&f.root);
    let v = f.reopen(false);
    let a = v.agent_history().unwrap();
    let rows = by_native_id(&a);
    let card = &rows[expected["starred"].as_str().unwrap()];
    assert!(card.starred);
    assert_eq!(card.id, current);
    let db = canonical_e(&f.root);
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM ah_source_conversations WHERE conversation_id=?1",
            [OLD],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    assert!(
        db.query_row(
            "SELECT starred FROM ah_user_state WHERE conversation_id=?1",
            [&current],
            |r| r.get::<_, bool>(0)
        )
        .unwrap()
    );
    drop(db);
    assert!(saved_bytes(&f.root) == before);
    a.mark_conversation(
        &current,
        &ConversationMark { starred: Some(false), ..Default::default() },
        true,
    )
    .unwrap();
    drop(a);
    drop(v);
    f.session.close_vault().unwrap();
    let db =
        rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let star = |id: &str| {
        db.query_row("SELECT starred FROM ah_user_state WHERE conversation_id=?1", [id], |r| {
            r.get::<_, bool>(0)
        })
        .unwrap()
    };
    assert!(star(OLD));
    assert!(!star(&current));
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM ah_source_conversations WHERE conversation_id=?1",
            [OLD],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    assert!(
        !by_native_id(&f.reopen(false).agent_history().unwrap())
            [expected["starred"].as_str().unwrap()]
        .starred
    );
}

/// A committed WAL frame is evidence too. Recovery belongs to the open:
/// query canonical tables before any explicit edit can trigger migrations.
#[test]
fn opening_recovers_committed_wal_data_and_interrupted_attempts_in_canonical_e() {
    use vault_store::{Db, Priority};
    let (f, _) = unpack_development_archive();
    let role = Db::AgentHistoryEvidence;
    let path = f.root.join(vault_layout::database_path(role));
    let wal = PathBuf::from(format!("{}-wal", path.display()));
    let (main_bytes, wal_bytes, unfinished) = {
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
            CREATE TABLE synthetic_wal_witness(value INTEGER); INSERT INTO synthetic_wal_witness VALUES(42);
            UPDATE ah_backup_runs SET status='running',finished_at=NULL WHERE id=(SELECT max(id) FROM ah_backup_runs)").unwrap();
        let payload = b"native bytes committed only in the WAL";
        let digest = vault_core::utils::sha256_hex(payload);
        let tx = db.unchecked_transaction().unwrap();
        tx.execute(
            "INSERT INTO ah_revisions(source_id,captured_at,state,codec)
            SELECT id,0,'staged','zstd' FROM ah_sources LIMIT 1",
            [],
        )
        .unwrap();
        let unfinished = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO ah_chunks(hash,data,codec) VALUES(?1,?2,'native')",
            rusqlite::params![digest, payload.as_slice()],
        )
        .unwrap();
        tx.execute("INSERT INTO ah_revisions(source_id,digest,byte_len,captured_at,state,codec,next_ordinal)
            SELECT id,?1,?2,0,'complete','native',1 FROM ah_sources LIMIT 1",rusqlite::params![digest,payload.len() as i64]).unwrap();
        tx.execute("INSERT INTO ah_revision_chunks(revision_id,ordinal,chunk_hash,byte_len,byte_offset) VALUES(?1,0,?2,?3,0)",
            rusqlite::params![tx.last_insert_rowid(),digest,payload.len() as i64]).unwrap();
        tx.commit().unwrap();
        (fs::read(&path).unwrap(), fs::read(&wal).unwrap(), unfinished)
    };
    assert!(wal_bytes.len() > 32);
    fs::write(&path, main_bytes).unwrap();
    fs::write(&wal, wal_bytes).unwrap();
    let before = saved_bytes(&f.root);
    for _ in 0..2 {
        let v = f.reopen(false);
        let facts = v
            .store()
            .read(role, |s| {
                let value = s.query_one("SELECT value FROM synthetic_wal_witness", (), |r| {
                    Ok(r.get::<i64>(0)?)
                })?;
                let notices =
                    s.query_one("SELECT count(*) FROM ah_unversioned_format_notices", (), |r| {
                        Ok(r.get::<i64>(0)?)
                    })?;
                let status = s.query_one(
                    "SELECT status FROM ah_backup_runs ORDER BY id DESC LIMIT 1",
                    (),
                    |r| Ok(r.get::<String>(0)?),
                )?;
                Ok((value, notices, status))
            })
            .unwrap();
        assert_eq!(facts, (42, 0, "interrupted".into()));
        let bytes = b"native bytes committed only in the WAL";
        let revision = canonical_e(&f.root)
            .query_row(
                "SELECT id FROM ah_revisions WHERE digest=?1",
                [vault_core::utils::sha256_hex(bytes)],
                |r| r.get::<_, i64>(0),
            )
            .unwrap();
        let mut exported = Vec::new();
        v.agent_history().unwrap().write_raw(revision, &mut exported).unwrap();
        assert_eq!(exported, bytes);
        assert_stage_clean(&f.root);
        drop(v);
        f.session.close_vault().unwrap();
        assert_current_e(&f.root);
        let db = canonical_e(&f.root);
        assert_eq!(
            db.query_row("SELECT state FROM ah_revisions WHERE id=?1", [unfinished], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "abandoned"
        );
        assert_eq!(
            db.query_row("SELECT status FROM ah_backup_runs ORDER BY id DESC LIMIT 1", [], |r| {
                r.get::<_, String>(0)
            })
            .unwrap(),
            "interrupted"
        );
        assert!(saved_bytes(&f.root) == before);
        assert_stage_clean(&f.root);
    }
    let v = f.reopen(false);
    v.store()
        .write(role, Priority::Interactive, |s| {
            assert_eq!(s.schema_version()?, 75);
            s.execute("UPDATE synthetic_wal_witness SET value=43", ())?;
            Ok(())
        })
        .unwrap();
    drop(v);
    f.session.close_vault().unwrap();
    let db =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    assert_eq!(
        db.query_row("SELECT value FROM synthetic_wal_witness", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        43
    );
}

#[test]
fn a_short_reader_rebuild_volume_is_refused_before_building() {
    use vault_store::Db;
    let (f, _) = unpack_development_archive();
    let evidence = digest_family(&f.root, Db::AgentHistoryEvidence);
    let reader = digest_family(&f.root, Db::AgentHistoryReadModel);
    let paths = vault_core::project_paths_with_root(&f.root);
    vault_core::fault_inject::next_reader_free_space(17);
    let error =
        vault_core::Vault::open(paths.clone(), vault_core::load_config(&paths).unwrap(), None)
            .expect_err("accepted a short volume");
    assert!(
        matches!(error,vault_store::Error::ConversationRebuildNeedsSpace{needed_bytes,free_bytes:17} if needed_bytes>17)
    );
    assert_eq!(digest_family(&f.root, Db::AgentHistoryEvidence), evidence);
    assert_eq!(digest_family(&f.root, Db::AgentHistoryReadModel), reader);
    assert!(!vault_core::maintenance::install::pending(&paths));
    // Sample the fixture's additional disk footprint, including the canonical
    // WAL, while the real open builds, installs and cleans up its workspace.
    let footprint = || -> std::io::Result<u64> {
        expected_root::files_under(&f.root)?
            .into_iter()
            .map(|name| fs::symlink_metadata(f.root.join(name)).map(|m| m.len()))
            .sum()
    };
    let before = footprint().unwrap();
    let peak = std::thread::scope(|scope| {
        let opening = scope.spawn(|| {
            vault_core::Vault::open(paths.clone(), vault_core::load_config(&paths).unwrap(), None)
                .unwrap()
        });
        let mut peak = before;
        while !opening.is_finished() {
            match footprint() {
                Ok(bytes) => peak = peak.max(bytes),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => panic!("{e}"),
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let _vault = opening.join().unwrap();
        peak.max(footprint().unwrap()).saturating_sub(before)
    });
    let vault_store::Error::ConversationRebuildNeedsSpace { needed_bytes, .. } = error else {
        unreachable!()
    };
    assert!(needed_bytes >= peak, "reserved {needed_bytes} bytes, measured peak {peak}");
}
#[test]
fn interrupted_reader_upgrade_recovers_only_the_verified_generation() {
    const POINT: &str = "PATHKEEP_TEST_READER_KILL";
    if let Ok(point) = std::env::var(POINT) {
        let root = PathBuf::from(std::env::var_os("PATHKEEP_TEST_READER_ROOT").unwrap());
        let paths = vault_core::project_paths_with_root(&root);
        vault_core::fault_inject::exit_process_at_checkpoint_hit(
            &point,
            std::env::var("PATHKEEP_TEST_READER_HIT").unwrap().parse().unwrap(),
        );
        let _opened =
            vault_core::Vault::open(paths.clone(), vault_core::load_config(&paths).unwrap(), None)
                .unwrap();
        panic!("missed {point}");
    }
    // Recovery changes canonical metadata. Check native evidence and the
    // migrated/reconciled state at the cut itself as well as after restart.
    for point in [
        "conversation-upgrade-before-build",
        "conversation-upgrade-rebuild",
        "conversation-upgrade-search",
        "conversation-upgrade-verified",
    ] {
        kill_and_reopen(point, 1);
    }
}

#[test]
fn a_kill_after_e_migration_reopens_the_legacy_reader() {
    kill_and_reopen("conversation-upgrade-evidence-migrated", 1);
}

#[test]
fn a_kill_after_reconciliation_preserves_the_new_membership() {
    kill_and_reopen("conversation-upgrade-reconciled", 1);
}

#[test]
fn a_kill_during_install_restarts_with_all_saved_bytes() {
    for (point, hit) in [
        ("native-install-prepared", 1),
        ("native-install-preserved", 1),
        ("native-install-preserved", 2),
        ("native-install-installed", 1),
        ("native-install-installed", 2),
        ("native-install-publish-saved", 1),
    ] {
        kill_and_reopen(point, hit);
    }
}

#[test]
fn a_kill_after_install_admits_the_complete_generation() {
    kill_and_reopen("native-install-published", 1);
}

fn kill_and_reopen(point: &str, hit: usize) {
    use vault_store::Db;
    let (f, expected) = unpack_development_archive();
    let current =
        record_prior_id(&f.root.join(vault_layout::database_path(Db::AgentHistoryEvidence)));
    let before = saved_bytes(&f.root);
    let old = digest_family(&f.root, Db::AgentHistoryReadModel);
    let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "dev_archive::replacement::interrupted_reader_upgrade_recovers_only_the_verified_generation",
            ])
            .env("PATHKEEP_TEST_READER_KILL", point)
            .env("PATHKEEP_TEST_READER_HIT", hit.to_string())
            .env("PATHKEEP_TEST_READER_ROOT", &f.root)
            .output()
            .unwrap();
    assert_eq!(
        child.status.code(),
        Some(86),
        "{point}: {}",
        String::from_utf8_lossy(&child.stdout)
    );
    assert!(saved_bytes(&f.root) == before, "saved bytes changed at {point}");
    assert_no_e_copy(&f.root);
    if point != "conversation-upgrade-before-build" {
        assert_current_e(&f.root);
    }
    if matches!(point, "conversation-upgrade-evidence-migrated" | "conversation-upgrade-reconciled")
    {
        use agent_history::archive::reader_probe::{ReaderGeneration, probe_input};
        let mut cfg = vault_store::Config::new(&f.root);
        cfg.databases = vec![Db::Scratch, Db::AgentHistoryEvidence, Db::AgentHistoryReadModel];
        cfg.required_existing = vec![Db::AgentHistoryEvidence, Db::AgentHistoryReadModel];
        cfg.migrations = vault_core::store_schema::migration_registry();
        assert_eq!(probe_input(&cfg).unwrap(), ReaderGeneration::Legacy(191));
        assert_eq!(ledger(&f.root), (191, 1, 191));
        let db = canonical_e(&f.root);
        let prior: i64 = db
            .query_row(
                "SELECT count(*) FROM ah_source_conversations WHERE conversation_id=?1",
                [OLD],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(prior > 0, point == "conversation-upgrade-evidence-migrated");
    }
    if point == "native-install-published" {
        assert_eq!(ledger(&f.root), (1, 1000, 1000));
    }
    let paths = vault_core::project_paths_with_root(&f.root);
    vault_core::maintenance::install::recover_before_open(&paths).unwrap();
    if !matches!(point, "native-install-published" | "native-install-publish-saved") {
        assert_eq!(digest_family(&f.root, Db::AgentHistoryReadModel), old, "{point}");
    }
    let v = f.reopen(false);
    let a = v.agent_history().unwrap();
    let rows = by_native_id(&a);
    assert_eq!(rows.len(), expected["conversations"].as_u64().unwrap() as usize);
    assert!(rows[expected["starred"].as_str().unwrap()].starred);
    assert!(rows[expected["putAway"].as_str().unwrap()].put_away);
    assert!(rows[expected["trashed"].as_str().unwrap()].trashed);
    assert_eq!(
        rows[expected["renamed"]["nativeId"].as_str().unwrap()].title.as_deref(),
        Some(TITLE)
    );
    drop(a);
    drop(v);
    f.session.close_vault().unwrap();
    assert_current_e(&f.root);
    assert!(
        canonical_e(&f.root)
            .query_row(
                "SELECT starred FROM ah_user_state WHERE conversation_id=?1",
                [current],
                |r| r.get::<_, bool>(0)
            )
            .unwrap()
    );
    assert!(saved_bytes(&f.root) == before, "reopen after {point} hit {hit}");
    assert_stage_clean(&f.root);
}

#[cfg(debug_assertions)]
#[test]
fn the_first_rebuild_tick_precedes_the_debug_hold() {
    const CHILD: &str = "PATHKEEP_TEST_READER_HOLD_ROOT";
    if let Some(root) = std::env::var_os(CHILD) {
        let paths = vault_core::project_paths_with_root(Path::new(&root));
        let dir = PathBuf::from(std::env::var_os("PATHKEEP_TEST_FAULTS_DIR").unwrap());
        let entered = dir.join("passed-hold");
        let mut ticks = 0;
        vault_core::with_archive_upgrade_progress(
            |event| {
                if event.phase == vault_core::ArchiveUpgradePhase::ConversationRebuild {
                    ticks += 1;
                    if ticks == 2 {
                        fs::write(dir.join("heartbeat"), []).unwrap();
                    }
                }
            },
            move || {
                vault_core::fault_inject::once_at("conversation-upgrade-rebuild", move || {
                    fs::write(entered, []).unwrap()
                });
                Ok(vault_core::Vault::open(paths.clone(), vault_core::load_config(&paths)?, None)?)
            },
        )
        .unwrap();
        return;
    }
    let (f, _) = unpack_development_archive();
    let evidence = saved_bytes(&f.root);
    let faults = tempfile::tempdir().unwrap();
    let hold = faults.path().join("reader-rebuild-hold");
    fs::write(&hold, []).unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "dev_archive::replacement::the_first_rebuild_tick_precedes_the_debug_hold",
        ])
        .env(CHILD, &f.root)
        .env("PATHKEEP_TEST_FAULTS_DIR", faults.path())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
    while !faults.path().join("heartbeat").exists()
        && std::time::Instant::now() < deadline
        && child.try_wait().unwrap().is_none()
    {
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let held = faults.path().join("heartbeat").exists()
        && !faults.path().join("passed-hold").exists()
        && child.try_wait().unwrap().is_none();
    fs::remove_file(hold).unwrap();
    assert!(child.wait().unwrap().success());
    assert!(held, "the screen must receive progress while the builder is held");
    assert!(faults.path().join("passed-hold").exists());
    assert_current_e(&f.root);
    assert_stage_clean(&f.root);
    f.reopen(false).conversation_availability().unwrap();
    assert!(saved_bytes(&f.root) == evidence);
}
/// Same opening entry point and phase events as a keychain unlock. The large
/// input exceeds the 264 MB single-transcript scenario in the integration suite.
/// It is a deterministic 256-conversation set with native user/assistant rows.
#[test]
#[ignore = "release timing of reader and lexical replacement"]
fn release_reader_upgrade_timings() {
    const THREADS: u64 = 256;
    for large in [false, true] {
        let f = if large { Fixture::new(false) } else { unpack_development_archive().0 };
        let mut source_bytes = 0;
        if large {
            use std::io::Write;
            let root = f.sandbox.path().join("generated-pi");
            fs::create_dir_all(root.join("sessions")).unwrap();
            for thread in 0..THREADS {
                let file = root.join(format!("sessions/thread-{thread}.jsonl"));
                let mut w = std::io::BufWriter::new(fs::File::create(&file).unwrap());
                writeln!(w,"{}",json!({"type":"session","version":3,"id":format!("large-{thread}"),"cwd":"/synthetic/project"})).unwrap();
                for n in 0usize..256 {
                    let text=(0..50).map(|i|format!("checked synthetic source src/module_{thread}/part_{}.rs at revision {n:08x} line {}. ",i%13,n*50+i)).collect::<String>();
                    writeln!(w,"{}",json!({"type":"message","id":format!("m{n}"),"parentId":n.checked_sub(1).map(|p|format!("m{p}")),"message":{"role":if n%2==0{"user"}else{"assistant"},"content":[{"type":"text","text":text}]}})).unwrap();
                }
                drop(w);
                source_bytes += file.metadata().unwrap().len();
            }
            let a = f.vault().agent_history().unwrap();
            a.backup(
                &[SourceRoot { harness: agent_history::Harness::Pi, root }],
                &Default::default(),
            )
            .unwrap();
            drop(a);
            f.session.close_vault().unwrap();
            let db = rusqlite::Connection::open(
                f.root.join(vault_layout::database_path(vault_store::Db::AgentHistoryReadModel)),
            )
            .unwrap();
            db.execute_batch("DROP TABLE ah_reader_transition; DROP TABLE ah_reader_instance; DELETE FROM __pk_migrations;
                WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<191) INSERT INTO __pk_migrations SELECT i FROM n;
                PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
        }
        let start = Instant::now();
        let mut events = Vec::new();
        let session = &f.session;
        let vault = vault_core::with_archive_upgrade_progress(
            |p| events.push((start.elapsed(), p)),
            || session.background_vault().map_err(anyhow::Error::msg),
        )
        .unwrap();
        let elapsed = start.elapsed();
        // Canonical migration now precedes the rebuild. Its unit is registered steps.
        let migration: Vec<_> = events
            .iter()
            .filter(|(_, p)| {
                p.phase == vault_core::ArchiveUpgradePhase::SchemaMigration
                    && p.database.as_deref() == Some("AgentHistoryEvidence")
            })
            .collect();
        if let (Some((begin, _)), Some((end, event))) = (migration.first(), migration.last()) {
            println!(
                "large={large} phase=SchemaMigration steps={} seconds={:.3}",
                event.processed,
                (*end - *begin).as_secs_f64()
            );
        }
        for phase in [
            vault_core::ArchiveUpgradePhase::ConversationRebuild,
            vault_core::ArchiveUpgradePhase::ConversationSearch,
        ] {
            let ticks: Vec<_> = events.iter().filter(|(_, p)| p.phase == phase).collect();
            let (begin, _) = ticks.first().unwrap();
            let (end, event) = ticks.last().unwrap();
            let files = if large {
                THREADS
            } else if phase == vault_core::ArchiveUpgradePhase::ConversationRebuild {
                63
            } else {
                61
            };
            assert_eq!((event.processed, event.total), (files, files));
            println!(
                "large={large} phase={phase:?} sourceFiles={} seconds={:.3}",
                event.processed,
                (*end - *begin).as_secs_f64()
            );
        }
        println!(
            "large={large} sourceBytes={source_bytes} openSeconds={:.3}",
            elapsed.as_secs_f64()
        );
        vault.conversation_availability().unwrap();
    }
}

#[test]
fn rejoin_refuses_historical_and_future_readers() {
    use vault_store::Db;
    let (f, _) = unpack_development_archive();
    let package = tempfile::tempdir_in(f.sandbox.path()).unwrap();
    for role in [Db::AgentHistoryEvidence, Db::AgentHistoryReadModel] {
        let member = vault_layout::database_path(role);
        let path = package.path().join(member);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::copy(f.root.join(member), path).unwrap();
    }
    Archive::write_detached_control(package.path(), None).unwrap();
    for future in [false, true] {
        if future {
            rusqlite::Connection::open(
                package.path().join(vault_layout::database_path(Db::AgentHistoryReadModel)),
            )
            .unwrap()
            .execute("INSERT INTO __pk_migrations VALUES(1001)", [])
            .unwrap();
        }
        let inputs = || {
            [Db::AgentHistoryEvidence, Db::AgentHistoryReadModel]
                .map(|db| digest_family(package.path(), db))
        };
        let before = inputs();
        let stage = tempfile::tempdir_in(f.sandbox.path()).unwrap();
        let copied = Archive::copy_detached_pair(package.path(), b"", stage.path(), None);
        assert_eq!(inputs(), before);
        let error = copied.unwrap_err();
        if !future {
            assert!(error.to_string().contains("conversation-reader-replacement-required"));
        }
        assert_eq!(fs::read_dir(stage.path()).unwrap().count(), 0);
    }
}

/// The common input probe inspects the role without writing either file.
#[test]
fn reader_input_matrix_precedes_writes() {
    use agent_history::archive::reader_probe::{ReaderGeneration, probe_input};
    use vault_store::{Config, Db};
    let (f, _) = unpack_development_archive();
    let role = Db::AgentHistoryReadModel;
    let path = f.root.join(vault_layout::database_path(role));
    let old = fs::read(&path).unwrap();
    let config = || {
        let mut cfg = Config::new(&f.root);
        cfg.databases = vec![Db::Scratch, Db::AgentHistoryEvidence, role];
        cfg.required_existing = vec![Db::AgentHistoryEvidence, role];
        for db in [Db::AgentHistoryEvidence, role] {
            cfg.migrations.register(db, agent_history::schema_steps(db));
        }
        cfg
    };
    let check = |case: &str, valid: Option<ReaderGeneration>| {
        let evidence = digest_family(&f.root, Db::AgentHistoryEvidence);
        let model = digest_family(&f.root, role);
        let actual = probe_input(&config());
        match valid {
            Some(expected) => assert_eq!(actual.unwrap(), expected, "{case}"),
            None => {
                let vault_store::Error::Open(failure) = actual.expect_err(case) else {
                    panic!("{case} lacks a role")
                };
                let expected_role =
                    if case == "missing evidence" { Db::AgentHistoryEvidence } else { role };
                assert_eq!(failure.role, expected_role);
                let cause = &failure.cause;
                let correct = match case {
                    "future" => matches!(
                        cause,
                        vault_store::Error::SchemaTooNew { found: 1001, supported: 1000, .. }
                    ),
                    "hole" | "unknown" => {
                        cause.to_string().contains("conversation-reader-unknown-schema")
                    }
                    "foreign low version" => {
                        cause.to_string().contains("conversation-reader-foreign-role")
                    }
                    "missing" | "missing evidence" => {
                        matches!(cause, vault_store::Error::MissingStore(_))
                    }
                    "denied" => cause.access_refused(),
                    _ => panic!("missing expected refusal for {case}"),
                };
                assert!(correct, "{case}: {failure}");
            }
        }
        assert_eq!(digest_family(&f.root, Db::AgentHistoryEvidence), evidence, "{case}");
        assert_eq!(digest_family(&f.root, role), model, "{case}");
    };
    check("legacy", Some(ReaderGeneration::Legacy(191)));
    let evidence = f.root.join(vault_layout::database_path(Db::AgentHistoryEvidence));
    let saved = f.sandbox.path().join("held-test-evidence.db");
    fs::rename(&evidence, &saved).unwrap();
    check("missing evidence", None);
    fs::rename(saved, evidence).unwrap();

    for (case, sql) in [
        ("hole", "DELETE FROM __pk_migrations WHERE version=20"),
        ("unknown", "ALTER TABLE ah_events RENAME TO missing_required_events"),
        ("future", "INSERT INTO __pk_migrations VALUES(1001)"),
    ] {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(sql).unwrap();
        drop(c);
        check(case, None);
        fs::write(&path, &old).unwrap();
    }
    fs::remove_file(&path).unwrap();
    check("missing", None);
    let wrong = rusqlite::Connection::open(&path).unwrap();
    wrong.execute_batch("CREATE TABLE unrelated(id INTEGER); CREATE TABLE __pk_migrations(version INTEGER PRIMARY KEY); INSERT INTO __pk_migrations VALUES(1)").unwrap();
    drop(wrong);
    check("foreign low version", None);
    fs::write(&path, &old).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let permissions = fs::metadata(&path).unwrap().permissions();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::File::open(&path).is_err() {
            check("denied", None);
        }
        fs::set_permissions(&path, permissions).unwrap();
        assert_eq!(fs::read(&path).unwrap(), old);
    }
    let v = f.reopen(false);
    drop(v);
    f.session.close_vault().unwrap();
    check("current", Some(ReaderGeneration::Current));
}
