//! Responsibilities: verify E72 evidence survives upgrade and read-only salvage.
//! The fixture includes real native bytes under the old source-wide state label.
//! An earlier build could already have expired another revision of that source.

#[allow(dead_code)]
mod support;

use agent_history::{Archive, Artifact, ArtifactKind, Harness, SourceRoot};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
use vault_store::{Config, Db, Priority, Store, params};

const E: Db = Db::AgentHistoryEvidence;
const LEGACY: &[u8] = b"{\"session_id\":\"before-upgrade\",\"ts\":0,\"text\":\"original\"}\n";

fn legacy_archive(root: &Path, source: &SourceRoot) {
    // Use the standalone marker and reader store, then install an actual 72-step
    // evidence store. A current schema with its last ledger entry erased is different.
    drop(Archive::create_unencrypted(root).unwrap());
    fs::remove_file(root.join(vault_layout::database_path(E))).unwrap();
    let mut cfg = Config::new(root);
    cfg.databases = vec![E, Db::Scratch];
    cfg.migrations.register(E, agent_history::schema_steps(E).into_iter().take(72).collect());
    let old = Store::open(cfg).unwrap();
    let artifact = Artifact {
        path: source.root.join("history.jsonl"),
        relative_path: "history.jsonl".into(),
        kind: ArtifactKind::Metadata,
        project_hint: None,
        generation: None,
        current: true,
    };
    let id = agent_history::capture::source_identity(source, &artifact).unwrap();
    let directory = source.root.to_str().unwrap().to_owned();
    old.write(E, Priority::Batch, move |tx| {
        tx.execute("INSERT INTO ah_sources(id,harness,root,relative_path,kind,retention,latest_revision_id,observed_at)
                    VALUES(?1,'codex',?2,'history.jsonl','metadata','state',1,0)", params![id.clone(),directory])?;
        let digest = hex::encode(Sha256::digest(LEGACY));
        tx.execute("INSERT INTO ah_revisions(id,source_id,digest,byte_len,captured_at,state,codec,bytes_retained)
                    VALUES(1,?1,?2,?3,0,'complete','native',1),(2,?1,?4,0,0,'complete','native',0)",
            params![id,digest.clone(),LEGACY.len() as i64,hex::encode(Sha256::digest([]))])?;
        tx.execute("INSERT INTO ah_chunks(hash,data,codec) VALUES(?1,?2,'native')",params![digest.clone(),LEGACY.to_vec()])?;
        tx.execute("INSERT INTO ah_revision_chunks(revision_id,ordinal,chunk_hash,byte_len,byte_offset)
                    VALUES(1,0,?1,?2,0)",params![digest,LEGACY.len() as i64])?;
        Ok(())
    }).unwrap();
    old.close().unwrap();
}

fn capture(archive: &Archive, source: &SourceRoot, text: &str) -> i64 {
    let record = serde_json::json!({"session_id":"after-upgrade","ts":1,"text":text});
    fs::write(source.root.join("history.jsonl"), format!("{record}\n")).unwrap();
    archive.backup(std::slice::from_ref(source), &Default::default()).unwrap();
    archive.list_sources(&Default::default()).unwrap().items[0].latest_revision_id.unwrap()
}

fn salvage(from: &Path, into: &Path) -> Archive {
    let repaired = Archive::create_unencrypted(into).unwrap();
    repaired
        .salvage_evidence(&Config::new(from), &Default::default(), &mut Default::default())
        .unwrap();
    repaired
}

#[test]
fn upgrade_and_salvage_only_carry_proof_the_original_revision_had() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("original");
    let directory = tmp.path().join("codex");
    fs::create_dir(&directory).unwrap();
    let source = SourceRoot { harness: Harness::Codex, root: directory.canonicalize().unwrap() };
    legacy_archive(&root, &source);

    let repaired = salvage(&root, &tmp.path().join("salvaged-72"));
    capture(&repaired, &source, "first after salvage");
    assert!(repaired.revision(1).unwrap().bytes_retained);

    let upgraded = Archive::open(&root, b"").unwrap();
    assert!(!upgraded.revision(2).unwrap().bytes_retained);
    let first = capture(&upgraded, &source, "first after upgrade");
    fs::write(source.root.join("history.jsonl"), LEGACY).unwrap();
    upgraded.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
    let proven =
        upgraded.list_sources(&Default::default()).unwrap().items[0].latest_revision_id.unwrap();
    assert_ne!(proven, 1, "a return to legacy bytes must leave the original unproven");
    assert!(!upgraded.revision(first).unwrap().bytes_retained);
    assert!(upgraded.revision(1).unwrap().bytes_retained);
    drop(upgraded);

    let repaired = salvage(&root, &tmp.path().join("salvaged-73"));
    capture(&repaired, &source, "second complete snapshot");
    assert!(!repaired.revision(proven).unwrap().bytes_retained);
    let mut recovered = Vec::new();
    repaired.write_raw(1, &mut recovered).unwrap();
    assert_eq!(recovered, LEGACY);
}

#[test]
fn move_and_import_undo_carry_proofs_with_the_bound_revision() {
    use agent_history::archive::move_import;
    use serde_json::json;
    use support::native::{codex_meta, codex_rollout};

    let tmp = tempfile::tempdir().unwrap();
    let codex = tmp.path().join("codex");
    fs::create_dir(&codex).unwrap();
    let source = SourceRoot { harness: Harness::Codex, root: codex.canonicalize().unwrap() };
    let history = source.root.join("history.jsonl");
    let donor = tmp.path().join("donor");
    legacy_archive(&donor, &source);
    let archive = Archive::open(&donor, b"").unwrap();
    fs::write(&history, LEGACY).unwrap();

    // One transcript binds the upgraded revision. The other binds a proven
    // snapshot of the same physical source. Both belong in the undo copy.
    let bind = |thread: &str| {
        let image = json!({"type":"event_msg","payload":{"type":"user_message",
            "local_images":[history],"message":"fixture attachment"}});
        let rollout = codex_rollout(
            &source.root,
            "2026-11-10T12-00-00",
            thread,
            &[codex_meta(thread, "/synthetic"), image],
        );
        archive.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
        rollout
    };
    let first = bind("11111111-1111-4111-8111-111111111111");
    fs::remove_file(first).unwrap();
    let bytes = b"{\"session_id\":\"changed\",\"ts\":1,\"text\":\"updated\"}\n";
    fs::write(&history, bytes).unwrap();
    archive.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
    bind("22222222-2222-4222-8222-222222222222");
    drop(archive);

    let merged = tmp.path().join("merged");
    let undo = tmp.path().join("undo");
    for folder in [&merged, &undo] {
        drop(Archive::create_unencrypted(folder).unwrap());
    }
    let mut cfg = Config::new(&merged);
    cfg.databases = vec![E, Db::Scratch];
    cfg.migrations.register(E, agent_history::schema_steps(E));
    let store = Store::open(cfg).unwrap();
    let evidence = vault_layout::database_path(E);
    let pause = store.pause().unwrap();
    pause
        .with_staged_input(E, donor.join(evidence), None, |s| {
            let merge = || {
                move_import::merge(
                    s,
                    "fixture-origin",
                    "fixture-import",
                    "2026-11-23",
                    &Default::default(),
                )
            };
            merge()?;
            // An earlier import followed by pre-73 expiry could leave the same
            // legacy revision here with only its digest. Importing the retained
            // copy must make those bytes readable in the destination.
            let old = hex::encode(Sha256::digest(LEGACY));
            s.execute(
                "DELETE FROM ah_revision_chunks WHERE revision_id IN
                       (SELECT id FROM ah_revisions WHERE digest=?1)",
                [old.as_str()],
            )?;
            s.execute("UPDATE ah_revisions SET bytes_retained=0 WHERE digest=?1", [old])?;
            merge()
        })
        .unwrap();
    pause
        .with_staged_input(E, undo.join(evidence), None, |s| {
            let members=s.query("SELECT conversation_id FROM ah_import_conversations WHERE import_id='fixture-import'",(),|r|Ok(r.get::<String>(0)?))?;
            move_import::copy_members(s, &members)
        })
        .unwrap();
    drop(pause);
    store.close().unwrap();

    for folder in [merged, undo] {
        let proof = |bytes: &[u8]| {
            Store::inspect_existing(&Config::new(&folder), E, |s| {
                s.query_one(
                    "SELECT state_format FROM ah_revisions WHERE digest=?1 AND bytes_retained=1",
                    [hex::encode(Sha256::digest(bytes))],
                    |r| Ok(r.get::<Option<String>>(0)?),
                )
            })
            .unwrap()
        };
        assert_eq!(proof(LEGACY), None);
        assert_eq!(proof(bytes).as_deref(), Some("codex-prompt-history-v1"));
    }
}

#[test]
fn salvage_keeps_provenance_from_before_root_sightings() {
    let tmp = tempfile::tempdir().unwrap();
    let directory = tmp.path().join("codex");
    fs::create_dir(&directory).unwrap();
    let source = SourceRoot { harness: Harness::Codex, root: directory.canonicalize().unwrap() };
    let old = tmp.path().join("old");
    legacy_archive(&old, &source);
    let recovered = salvage(&old, &tmp.path().join("recovered"));
    let sources = recovered.list_sources(&Default::default()).unwrap().items;
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].root, source.root.to_str().unwrap());
    assert_eq!(sources[0].relative_path, "history.jsonl");
}

#[test]
fn a_move_keeps_the_donors_last_sighting_until_the_receiver_sees_the_source() {
    let temp = tempfile::tempdir().unwrap();
    let directory = temp.path().join("codex");
    fs::create_dir(&directory).unwrap();
    let root = SourceRoot { harness: Harness::Codex, root: directory.canonicalize().unwrap() };
    let donor = temp.path().join("donor");
    let a = Archive::create_unencrypted(&donor).unwrap();
    capture(&a, &root, "donor");
    let original = a.list_sources(&Default::default()).unwrap().items.remove(0);
    drop(a);
    let dest = temp.path().join("dest");
    let a = Archive::create_unencrypted(&dest).unwrap();
    capture(&a, &root, "receiver");
    let receiver = a.list_sources(&Default::default()).unwrap().items.remove(0);
    assert!(receiver.last_seen_at > original.last_seen_at);
    drop(a);
    let mut config = Config::new(&dest);
    config.databases = vec![E, Db::Scratch];
    config.migrations.register(E, agent_history::schema_steps(E));
    let store = Store::open(config).unwrap();
    store
        .pause()
        .unwrap()
        .with_staged_input(E, donor.join(vault_layout::database_path(E)), None, |tx| {
            agent_history::archive::move_import::merge(
                tx,
                "donor",
                "batch",
                "2026-12-03",
                &Default::default(),
            )
        })
        .unwrap();
    store.close().unwrap();
    let a = Archive::open(&dest, b"").unwrap();
    let imported = format!("move:donor:{}", original.id);
    assert_eq!(a.source(&imported).unwrap().last_seen_at, original.last_seen_at);
    a.backup(&[root], &Default::default()).unwrap();
    assert!(a.source(&imported).unwrap().last_seen_at > receiver.last_seen_at);
}
