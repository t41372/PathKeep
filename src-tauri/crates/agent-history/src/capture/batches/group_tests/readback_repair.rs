//! Backup-level stored-fault recovery, including reuse and later selected roots.
use super::*;
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};

fn root(dir: &std::path::Path, name: &str) -> SourceRoot {
    SourceRoot { harness: crate::Harness::ClaudeCode, root: dir.join(name) }
}

fn transcript(root: &SourceRoot, name: &str, text: &str) -> Vec<u8> {
    let folder = root.root.join("projects/test");
    fs::create_dir_all(&folder).unwrap();
    let mut bytes = serde_json::to_vec(&serde_json::json!({"type":"user","sessionId":name,"uuid":name,"message":{"role":"user","content":text}})).unwrap();
    bytes.push(b'\n');
    fs::write(folder.join(format!("{name}.jsonl")), &bytes).unwrap();
    bytes
}

fn contents(a: &Archive, id: i64) -> Vec<u8> {
    let mut bytes = vec![];
    a.raw_reader(id).unwrap().read_to_end(&mut bytes).unwrap();
    bytes
}

fn damage(a: &Archive, revision: i64) -> Result<()> {
    a.store.write(Db::AgentHistoryEvidence,vault_store::Priority::Batch,move |tx| {
        let n = tx.execute("UPDATE ah_chunks SET data=x'00' WHERE hash=(SELECT chunk_hash FROM ah_revision_chunks WHERE revision_id=?1 AND ordinal=0)",[revision])?;
        assert_eq!(n,1);
        Ok(())
    })?;
    Ok(())
}

fn head(a: &Archive, name: &str) -> i64 {
    let path = format!("projects/test/{name}.jsonl");
    a.store
        .read(Db::AgentHistoryEvidence, move |s| {
            s.query_one(
                "SELECT latest_revision_id FROM ah_sources WHERE relative_path=?1",
                [path],
                |r| Ok(r.get(0)?),
            )
        })
        .unwrap()
}

#[test]
fn shared_chunk_is_repaired_before_the_backup_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    let first = root(dir.path(), "a");
    let later = root(dir.path(), "z");
    let before = transcript(&first, "shared", &"x".repeat(crate::archive::SLICE_BYTES));
    a.backup(std::slice::from_ref(&first), &Default::default()).unwrap();
    let old = head(&a, "shared");
    damage(&a, old).unwrap();
    let mut after = before.clone();
    after.extend_from_slice(
        b"{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"next\"}}\n",
    );
    fs::write(first.root.join("projects/test/shared.jsonl"), &after).unwrap();
    let sibling = transcript(&later, "later", "after the damaged file");
    // Let grant-bound witnesses qualify for the normal grouped path.
    std::thread::sleep(Duration::from_millis(2100));
    let roots = [first, later];
    let report = a.backup(&roots, &Default::default()).unwrap();
    assert_eq!(report.status, "complete");
    assert_ne!(head(&a, "shared"), old);
    assert_eq!(contents(&a, head(&a, "shared")), after);
    assert_eq!(contents(&a, old), before);
    assert_eq!(contents(&a, head(&a, "later")), sibling);
    let next = a.backup(&roots, &Default::default()).unwrap();
    assert_eq!((next.status.as_str(), next.captured, next.unchanged), ("complete", 0, 2));
}

#[test]
fn repeated_storage_damage_warns_for_one_file_and_continues() {
    let dir = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    let first = root(dir.path(), "a");
    let later = root(dir.path(), "z");
    let before = transcript(&first, "broken", "original");
    a.backup(std::slice::from_ref(&first), &Default::default()).unwrap();
    let old = head(&a, "broken");
    let owner = a.revision(old).unwrap().source_id;
    let after = transcript(&first, "broken", "modified");
    let peer = transcript(&first, "sibling", "same root");
    let tail = transcript(&later, "later", "next root");
    let attempts = Arc::new(AtomicUsize::new(0));
    let seen = attempts.clone();
    let options = BackupOptions {
        after_private_seal: Some(Arc::new(move |a, infos| {
            for info in infos.iter().filter(|i| i.source_id == owner) {
                seen.fetch_add(1, Ordering::Relaxed);
                damage(a, info.id)?;
            }
            Ok(())
        })),
        ..Default::default()
    };
    // Let grant-bound witnesses qualify for the normal grouped path.
    std::thread::sleep(Duration::from_millis(2100));
    let roots = [first, later];
    let report = a.backup(&roots, &options).unwrap();
    assert_eq!(attempts.load(Ordering::Relaxed), 2);
    assert_eq!(report.status, "partial");
    let outcome = report.capture_outcome.unwrap();
    assert_eq!(outcome.warning_count, 1);
    let warning = &outcome.warnings[0].diagnostic;
    assert_eq!(warning.path.as_deref(), Some("projects/test/broken.jsonl"));
    assert_eq!(warning.detail.as_deref(), Some("damaged"));
    assert_eq!(head(&a, "broken"), old);
    assert_eq!(contents(&a, old), before);
    assert_eq!(contents(&a, head(&a, "sibling")), peer);
    assert_eq!(contents(&a, head(&a, "later")), tail);
    assert_eq!(a.backup(&roots, &Default::default()).unwrap().status, "complete");
    assert_eq!(contents(&a, head(&a, "broken")), after);
}

#[test]
fn unreadable_historical_duplicate_yields_to_verified_copy() {
    let dir = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    let roots = [root(dir.path(), "a")];
    let first = transcript(&roots[0], "duplicate", "first");
    a.backup(&roots, &Default::default()).unwrap();
    let old = head(&a, "duplicate");
    transcript(&roots[0], "duplicate", "other");
    a.backup(&roots, &Default::default()).unwrap();
    let previous = head(&a, "duplicate");
    a.store.write(Db::AgentHistoryEvidence,vault_store::Priority::Batch,move|s| {
        s.execute("UPDATE ah_revision_chunks SET chunk_hash=(SELECT chunk_hash FROM ah_revision_chunks WHERE revision_id=?2 AND ordinal=0) WHERE revision_id=?1 AND ordinal=0",vault_store::params![old,previous]).map(drop)
    }).unwrap();
    transcript(&roots[0], "duplicate", "first");
    let report = a.backup(&roots, &Default::default()).unwrap();
    assert_eq!(report.status, "complete");
    assert_eq!((report.captured, report.batch_files), (1, 0));
    let current = head(&a, "duplicate");
    assert!(current > previous);
    assert_eq!(contents(&a, current), first);
}

#[test]
fn a_damaged_media_target_is_retried_without_resaving_its_parent() {
    let dir = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    let root = SourceRoot { harness: crate::Harness::Codex, root: dir.path().join("codex") };
    let id = "00000000-1234-4000-8000-000000000001";
    let folder = root.root.join("sessions");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(format!("rollout-2026-11-01T00-00-00-{id}.jsonl"));
    let header = serde_json::json!({"type":"session_meta","payload":{"id":id,"cwd":"/project"}});
    let message = serde_json::json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"local_image","path":"photo.png"}]}});
    fs::write(path, format!("{header}\n{message}\n")).unwrap();
    fs::write(root.root.join("photo.png"), b"photo").unwrap();
    std::thread::sleep(Duration::from_millis(2100));
    let attempts = Arc::new(AtomicUsize::new(0));
    let seen = attempts.clone();
    let options = BackupOptions {
        after_private_seal: Some(Arc::new(move |a, infos| {
            for info in infos {
                if a.source(&info.source_id)?.relative_path == "photo.png"
                    && seen.fetch_add(1, Ordering::Relaxed) == 0
                {
                    assert_eq!(infos.len(), 2, "the grouped seal must include parent and target");
                    damage(a, info.id)?;
                }
            }
            Ok(())
        })),
        ..Default::default()
    };
    let result = a.backup(&[root], &options).unwrap();
    assert_eq!(
        (result.status.as_str(), result.captured, attempts.load(Ordering::Relaxed)),
        ("complete", 2, 2)
    );
    let chat = a.list_sessions(&Default::default()).unwrap().items.remove(0);
    let pointer = crate::Reference {
        kind: "attachment".into(),
        target: "photo.png".into(),
        end_byte_offset: None,
        end_ordinal_exclusive: None,
    };
    let target = a.bound_reference(chat.revision_id, &pointer).unwrap().unwrap();
    assert_eq!(contents(&a, target.id), b"photo");
    assert_eq!(chat.attachments_not_kept, 0);
}
