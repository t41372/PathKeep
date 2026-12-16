//! Plans and private-work boundaries on the same paths used by capture and readers.
use super::*;
use crate::model::Artifact;
use sha2::{Digest, Sha256};
use vault_store::QueryPlan;

fn fixture(harness: crate::Harness) -> (tempfile::TempDir, Archive, SourceRoot) {
    let dir = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    let root = SourceRoot { harness, root: dir.path().join(harness.as_str()) };
    (dir, archive, root)
}

fn source_fixture(root: &SourceRoot) -> Artifact {
    Artifact {
        path: root.root.join("chat.jsonl"),
        relative_path: "chat.jsonl".into(),
        kind: ArtifactKind::Transcript,
        project_hint: None,
        generation: None,
        current: true,
    }
}

fn plans(a: &Archive, action: impl FnOnce()) -> Vec<QueryPlan> {
    let db = Db::AgentHistoryEvidence;
    a.store.capture_query_plans(db, true).unwrap();
    action();
    a.store.capture_query_plans(db, false).unwrap();
    a.store.take_query_plans(db).unwrap()
}

fn assert_source_seek(plan: &QueryPlan) {
    assert!(
        plan.steps.iter().any(|s| s.contains("SEARCH ") && s.contains("id=?")),
        "source ID seek: {plan:?}"
    );
    assert!(
        !plan.steps.iter().any(|s| s.starts_with("SCAN s ")
            || s == "SCAN s"
            || s.starts_with("SCAN ah_sources")
            || s.starts_with("CO-ROUTINE ah_observed_sources")),
        "source traversal: {plan:?}"
    );
}

#[test]
fn admission_seeks_the_physical_owner() {
    let (_dir, a, root) = fixture(crate::Harness::Pi);
    let file = source_fixture(&root);
    a.register_source("owner", &root, &file).unwrap();
    let captured = plans(&a, || a.register_source("owner", &root, &file).unwrap());
    let lookup = captured
        .iter()
        .find(|p| {
            p.sql.contains("relative_path")
                && p.sql.contains("latest_revision_id")
                && p.sql.contains("WHERE")
                && p.sql.contains("retention")
        })
        .unwrap();
    assert_source_seek(lookup);
}

#[test]
fn effective_clock_seeks_the_source_and_its_root() {
    let (_dir, a, root) = fixture(crate::Harness::Pi);
    a.register_source("owner", &root, &source_fixture(&root)).unwrap();
    let captured = plans(&a, || {
        a.source("owner").unwrap();
    });
    assert_source_seek(&captured[0]);
    assert!(
        captured[0]
            .steps
            .iter()
            .any(|s| s.contains("SEARCH") && s.contains("harness=?") && s.contains("root=?")),
        "{captured:?}"
    );
}

#[test]
fn branch_sightings_drive_from_member_keys() {
    let (_dir, a, root) = fixture(crate::Harness::ClaudeCode);
    append_to_peers(&root, "first");
    a.backup(&[root], &Default::default()).unwrap();
    let id = a
        .store
        .read(Db::AgentHistoryReadModel, |s| {
            s.query_one("SELECT conversation FROM ah_reader_head LIMIT 1", (), |r| {
                Ok(r.get::<String>(0)?)
            })
        })
        .unwrap();
    let captured = plans(&a, || {
        a.chat_branches(
            &serde_json::from_value(serde_json::json!({"id":id})).unwrap(),
            &Default::default(),
        )
        .unwrap();
    });
    let lookup = captured
        .iter()
        .find(|p| p.sql.contains("json_each(?1) wanted") && p.sql.contains("last_seen_at"))
        .unwrap();
    assert_source_seek(lookup);
    assert!(
        lookup.steps.first().is_some_and(|s| s.contains("wanted") || s.contains("json_each")),
        "{lookup:?}"
    );
}

#[test]
fn freshly_reserved_completion_skips_existing_owner_admission() {
    let (_dir, a, root) = fixture(crate::Harness::ClaudeCode);
    append_to_peers(&root, "first");
    let captured = plans(&a, || {
        save_groups(&a, &root, &Default::default(), std::iter::once(0..6).collect()).unwrap()
    });
    assert!(captured.iter().any(|p| p.sql.contains("UPDATE ah_revisions SET state=")));
    let repeated = captured
        .iter()
        .filter(|p| {
            p.sql.contains("SELECT facts FROM ah_file_facts WHERE source_id=?1 AND revision_id=?2")
        })
        .count();
    assert_eq!(repeated, 0, "existing-owner admission for new reservations");
}

#[test]
fn source_pages_seek_from_the_id_cursor() {
    let (_dir, a, root) = fixture(crate::Harness::Pi);
    a.register_source("owner", &root, &source_fixture(&root)).unwrap();
    let captured = plans(&a, || {
        a.list_sources(&Default::default()).unwrap();
    });
    let lookup = captured.iter().find(|p| p.sql.contains("ORDER BY id LIMIT")).unwrap();
    assert!(lookup.steps.iter().any(|s| s.contains("SEARCH") && s.contains("id>?")), "{lookup:?}");
    assert!(
        !lookup.steps.iter().any(|s| s.starts_with("CO-ROUTINE ah_observed_sources")),
        "{lookup:?}"
    );
}

#[test]
fn root_clock_respects_harness_and_freezes_when_a_source_disappears() {
    let (_dir, a, root) = fixture(crate::Harness::Pi);
    a.register_source("owner", &root, &source_fixture(&root)).unwrap();
    let db = Db::AgentHistoryEvidence;
    a.store.write(db, vault_store::Priority::Batch, |s| {
        s.execute("UPDATE ah_sources SET last_seen_at=10 WHERE id='owner'", ())?;
        s.execute("INSERT INTO ah_root_state(harness,root,state,run_id,listed_at) SELECT 'codex',root,'available',1,1000 FROM ah_sources WHERE id='owner'", ())?;
        Ok(())
    }).unwrap();
    assert_eq!(a.source("owner").unwrap().last_seen_at, Some(10));
    a.store.write(db, vault_store::Priority::Batch, |s| {
        s.execute("INSERT INTO ah_root_state(harness,root,state,run_id,listed_at) SELECT harness,root,'available',1,NULL FROM ah_sources WHERE id='owner'", ())?;
        Ok(())
    }).unwrap();
    assert_eq!(a.source("owner").unwrap().last_seen_at, Some(10));
    a.store
        .write(db, vault_store::Priority::Batch, |s| {
            s.execute("UPDATE ah_root_state SET listed_at=90 WHERE harness='pi'", ()).map(drop)
        })
        .unwrap();
    assert_eq!(a.source("owner").unwrap().last_seen_at, Some(90));
    a.observe_source(a.start_backup_run().unwrap(), "owner", false).unwrap();
    a.store
        .write(db, vault_store::Priority::Batch, |s| {
            s.execute("UPDATE ah_root_state SET listed_at=110 WHERE harness='pi'", ()).map(drop)
        })
        .unwrap();
    let missing = a.source("owner").unwrap();
    assert!(missing.missing_since.is_some());
    assert_eq!(missing.last_seen_at, Some(90));
}

#[test]
fn a_retained_parent_with_a_private_target_needs_a_seal() {
    let root = SourceRoot { harness: crate::Harness::Pi, root: "/synthetic/pi".into() };
    let source = crate::archive::descriptor("owner", &root, &source_fixture(&root)).unwrap();
    let file = || BatchFile {
        source: source.clone(),
        prepare_head: false,
        new_reservation: false,
        previous: None,
        launch: None,
        evidence: Default::default(),
        bytes: None,
        references: vec![],
    };
    let mut parent = file();
    let mut target = file();
    target.bytes = Some(());
    parent.references.push(crate::archive::BatchReference {
        key: "image-1".into(),
        reason: None,
        target: Some(target),
    });
    let mut group = pipeline::Group::new();
    group.push(0, parent, None);
    assert!(group.needs_seal());
}

#[test]
fn completion_refuses_a_conflicting_private_owner() {
    let (_dir, a, root) = fixture(crate::Harness::ClaudeCode);
    append_to_peers(&root, "first");
    let opts = BackupOptions {
        after_private_seal: Some(Arc::new(|a, seals| {
            let id = seals[0].source_id.clone();
            a.store.write(Db::AgentHistoryEvidence, vault_store::Priority::Batch, move |tx| {
                tx.execute("UPDATE ah_sources SET relative_path='another-file' WHERE id=?1", [id])
                    .map(drop)
            })?;
            Ok(())
        })),
        ..Default::default()
    };
    assert!(save_groups(&a, &root, &opts, std::iter::once(0..6).collect()).is_err());
    let heads = a
        .store
        .read(Db::AgentHistoryEvidence, |s| {
            s.query_one(
                "SELECT count(*) FROM ah_sources WHERE latest_revision_id IS NOT NULL",
                (),
                |r| Ok(r.get::<i64>(0)?),
            )
        })
        .unwrap();
    assert_eq!(heads, 0);
}

#[test]
fn a_manifest_with_an_extra_fractional_ordinal_is_rejected() {
    let (_dir, a, root) = fixture(crate::Harness::Pi);
    let id = a.begin_revision("owner", &root, &source_fixture(&root)).unwrap();
    a.append_chunk(id, 0, vec![b'a']).unwrap();
    a.append_chunk(id, 1, vec![b'b']).unwrap();
    a.store.write(Db::AgentHistoryEvidence, vault_store::Priority::Batch, move |s| {
        s.execute("INSERT INTO ah_revision_chunks(revision_id,ordinal,byte_offset,byte_len,chunk_hash)
            SELECT revision_id,0.5,3,byte_len,chunk_hash FROM ah_revision_chunks
            WHERE revision_id=?1 AND ordinal=0", [id]).map(drop)
    }).unwrap();
    assert!(a.finish_revision(id, &hex::encode(Sha256::digest(b"ab")), 2).is_err());
    assert_eq!(a.source("owner").unwrap().latest_revision_id, None);
}

/// The pass on open looks up 128 sources at a time. Driven from the published
/// versions instead, it walked every published version of the archive for each
/// batch and reparsed the 128 IDs for each one, so opening an archive cost the
/// square of its transcripts (2026-12-07: about a third of the Agent store
/// thread during a next-day backup).
#[test]
fn retained_head_check_starts_from_the_batch() {
    let (_dir, a, root) = fixture(crate::Harness::ClaudeCode);
    append_to_peers(&root, "first");
    a.backup(std::slice::from_ref(&root), &Default::default()).unwrap();
    let db = Db::AgentHistoryReadModel;
    a.store.capture_query_plans(db, true).unwrap();
    a.maintain_retained_heads().unwrap();
    a.store.capture_query_plans(db, false).unwrap();
    let captured = a.store.take_query_plans(db).unwrap();
    let lookup = captured
        .iter()
        .find(|p| p.sql.contains("json_each(?1) wanted") && p.sql.contains("ah_reader_member"))
        .expect("the published-head lookup ran");
    assert!(
        lookup.steps.first().is_some_and(|s| s.contains("wanted") || s.contains("json_each")),
        "{lookup:?}"
    );
    assert!(
        lookup.steps.iter().all(|s| !s.starts_with("SCAN ") || s.contains("json_each")),
        "{lookup:?}"
    );
}

/// Every open asks whether any published page came from an older renderer. Through the state
/// index alone it read one row per published source, so it grew with the archive.
#[test]
fn renderer_check_on_open_reads_one_index_entry() {
    let (_dir, a, root) = fixture(crate::Harness::ClaudeCode);
    append_to_peers(&root, "first");
    a.backup(std::slice::from_ref(&root), &Default::default()).unwrap();
    let db = Db::AgentHistoryReadModel;
    a.store.capture_query_plans(db, true).unwrap();
    a.upgrade_reader_versions(&Default::default()).unwrap();
    a.store.capture_query_plans(db, false).unwrap();
    let captured = a.store.take_query_plans(db).unwrap();
    let check = captured
        .iter()
        .find(|p| p.sql.contains("renderer<?1") && p.sql.contains("EXISTS"))
        .expect("the renderer check ran");
    assert!(check.steps.iter().any(|s| s.contains("ah_reader_renderer")), "{check:?}");
    assert!(
        check.steps.iter().all(|s| !s.starts_with("SCAN ") || s.contains("CONSTANT")),
        "{check:?}"
    );
}

/// A grown conversation is published again and its old publication collected. Collection
/// names its tables one by one, so a table added without it keeps every old publication's
/// rows forever; this checks every table that has a publication column.
#[test]
fn collected_publications_leave_no_rows() {
    let (_dir, a, root) = fixture(crate::Harness::ClaudeCode);
    for message in ["first", "second", "third"] {
        append_to_peers(&root, message);
        a.backup(std::slice::from_ref(&root), &Default::default()).unwrap();
    }
    let stale = a
        .store
        .read(Db::AgentHistoryReadModel, |s| {
            let tables = s.query(
                "SELECT name FROM sqlite_schema WHERE type='table' AND name GLOB 'ah_*'",
                (),
                |r| Ok(r.get::<String>(0)?),
            )?;
            let mut stale = Vec::new();
            for table in tables {
                // The chat clock's `publication` counts publications; it names none.
                if table == "ah_chat_clock"
                    || !s.table_columns(&table)?.iter().any(|c| c == "publication")
                {
                    continue;
                }
                let n = s.query_one(
                    &format!(
                        "SELECT count(*) FROM {table} t WHERE NOT EXISTS(
                         SELECT 1 FROM ah_reader_head h WHERE h.publication=t.publication)"
                    ),
                    (),
                    |r| Ok(r.get::<i64>(0)?),
                )?;
                if n > 0 {
                    stale.push((table, n));
                }
            }
            Ok(stale)
        })
        .unwrap();
    assert_eq!(stale, Vec::<(String, i64)>::new());
}
