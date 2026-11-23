//! Responsibilities: exercise retention failures beyond the CLI contract's small-file cases.
//! Not responsible for: adapter discovery or command presentation.
//! Failure modes written before implementation: state A→B→A reuses pruned manifests;
//! a multi-slice prefix→rewrite→append loses old bytes; a reader opened before prefix
//! retargeting sees a missing tail or reads beyond its own revision boundary.
use agent_history::{Archive, Artifact, ArtifactKind, Harness, SourceRoot};
use sha2::{Digest, Sha256};
use std::io::Read;
use vault_crypto::KdfParams;

fn create(path: &std::path::Path) -> Archive {
    Archive::create_with_params(
        &path.join("archive"),
        b"synthetic retention password",
        KdfParams { memory_kib: 32, iterations: 1, lanes: 1 },
    )
    .unwrap()
}

fn retain(archive: &Archive, kind: ArtifactKind, bytes: &[u8]) -> i64 {
    retain_slices(archive, kind, bytes, agent_history::archive::SLICE_BYTES)
}

fn retain_slices(archive: &Archive, kind: ArtifactKind, bytes: &[u8], slice_bytes: usize) -> i64 {
    let source = SourceRoot { harness: Harness::Codex, root: "/synthetic/codex".into() };
    let artifact = Artifact {
        path: "/synthetic/codex/state_5.sqlite".into(),
        relative_path: "state_5.sqlite".into(),
        kind,
        project_hint: None,
        generation: None,
        current: true,
    };
    let id = archive.begin_revision("retention-source", &source, &artifact).unwrap();
    for (ordinal, chunk) in bytes.chunks(slice_bytes).enumerate() {
        archive.append_chunk(id, ordinal as u64, chunk.to_vec()).unwrap();
    }
    archive
        .finish_revision(id, &hex::encode(Sha256::digest(bytes)), bytes.len() as u64)
        .unwrap()
        .revision_id
}

fn prompt(text: &str) -> Vec<u8> {
    let record = serde_json::json!({"session_id":"state","ts":1,"text":text});
    format!("{record}\n").into_bytes()
}

fn capture_state(archive: &Archive, bytes: &[u8]) -> i64 {
    let root = archive.root().parent().unwrap().join("codex");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("history.jsonl"), bytes).unwrap();
    archive.backup(&[SourceRoot { harness: Harness::Codex, root }], &Default::default()).unwrap();
    archive.list_sources(&Default::default()).unwrap().items[0].latest_revision_id.unwrap()
}

fn read(archive: &Archive, id: i64) -> Vec<u8> {
    let mut bytes = Vec::new();
    archive.raw_reader(id).unwrap().read_to_end(&mut bytes).unwrap();
    bytes
}

#[test]
fn a_state_returning_to_pruned_content_restores_its_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let archive = create(temp.path());
    let first = capture_state(&archive, &prompt("state A"));
    capture_state(&archive, &prompt("state B"));
    assert!(!archive.revision(first).unwrap().bytes_retained);
    let restored = capture_state(&archive, &prompt("state A"));
    assert_eq!(read(&archive, restored), prompt("state A"));
    assert_eq!(
        archive
            .revisions(&archive.revision(first).unwrap().source_id, 100, None)
            .unwrap()
            .items
            .iter()
            .filter(|r| r.bytes_retained)
            .count(),
        1
    );
}

#[test]
fn prefix_retargeting_keeps_open_readers_and_rewritten_branches_byte_exact() {
    let temp = tempfile::tempdir().unwrap();
    let archive = create(temp.path());
    let mut first = vec![b'x'; agent_history::archive::SLICE_BYTES + 37];
    let old = retain_slices(&archive, ArtifactKind::Transcript, &first, 1024 * 1024);
    let mut reader = archive.raw_reader(old).unwrap();
    let mut received = vec![0; 12345];
    reader.read_exact(&mut received).unwrap();
    let mut appended = first.clone();
    appended.extend(vec![b'y'; agent_history::archive::SLICE_BYTES + 29]);
    let next = retain(&archive, ArtifactKind::Transcript, &appended);
    reader.read_to_end(&mut received).unwrap();
    assert_eq!(received, first);
    first[19] = b'z';
    let rewrite = retain(&archive, ArtifactKind::Transcript, &first);
    first.extend(b"more after rewriting");
    let final_revision = retain(&archive, ArtifactKind::Transcript, &first);
    assert_eq!(read(&archive, old), appended[..agent_history::archive::SLICE_BYTES + 37]);
    assert_eq!(read(&archive, next), appended);
    assert_eq!(read(&archive, rewrite), first[..first.len() - 20]);
    assert_eq!(read(&archive, final_revision), first);
}

// Failure mode: retention removes a state manifest between reader slices and
// misreports the intentional expiry as archive corruption.
#[test]
fn a_state_reader_reports_expiry_instead_of_missing_slice_damage() {
    let temp = tempfile::tempdir().unwrap();
    let archive = create(temp.path());
    let first = prompt(&"a".repeat(agent_history::archive::SLICE_BYTES));
    let revision = capture_state(&archive, &first);
    let mut reader = archive.raw_reader(revision).unwrap();
    reader.read_exact(&mut [0; 1]).unwrap();
    capture_state(&archive, &prompt("new state"));
    let error = reader.read_to_end(&mut Vec::new()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert!(error.to_string().contains("expired by retention"));
    assert!(!error.to_string().contains("chunk is missing"));
}

// Failure mode: raw export wraps the reader's intentional expiry as a generic I/O error.
#[test]
fn raw_export_keeps_the_existing_expired_revision_error() {
    let temp = tempfile::tempdir().unwrap();
    let archive = create(temp.path());
    let bytes = prompt(&"a".repeat(agent_history::archive::SLICE_BYTES));
    let revision = capture_state(&archive, &bytes);
    struct Expire<'a> {
        archive: &'a Archive,
        done: bool,
    }
    impl std::io::Write for Expire<'_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if !self.done {
                self.done = true;
                capture_state(self.archive, &prompt("replacement state"));
            }
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let error =
        archive.write_raw(revision, &mut Expire { archive: &archive, done: false }).unwrap_err();
    assert_eq!(error.code(), "not_found");
    assert!(error.to_string().contains("expired by retention"));
}

#[test]
fn expired_record_rejects_even_an_empty_final_continuation() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = create(tmp.path());
    let id = capture_state(&archive, &prompt("one"));
    let revision = archive.revision(id).unwrap();
    let mut locator = None;
    archive
        .scan_revision(id, &Default::default(), &Default::default(), &mut |row, _, _| {
            locator = Some(row);
            Ok(())
        })
        .unwrap();
    let row = locator.unwrap();
    assert!(
        archive
            .record_bytes(&revision, &row, row.length, 16, &Default::default())
            .unwrap()
            .bytes
            .is_empty()
    );
    capture_state(&archive, &prompt("replacement"));
    for offset in [0, row.length] {
        let error =
            archive.record_bytes(&revision, &row, offset, 16, &Default::default()).unwrap_err();
        assert_eq!(error.code(), "not_found");
    }
}

#[test]
fn replacing_retained_state_removes_its_reader_publication() {
    let temp = tempfile::tempdir().unwrap();
    let archive = create(temp.path());
    let revision = capture_state(&archive, &prompt("original"));
    let source = archive.revision(revision).unwrap().source_id;
    let attempt = archive.prepare_projection(&source, revision, "state", true).unwrap().unwrap();
    archive
        .publish_projection_attempt(
            &attempt,
            &agent_history::SessionMetadata { native_id: "state".into(), ..Default::default() },
            true,
        )
        .unwrap();
    let id = archive.list_sessions(&Default::default()).unwrap().items.remove(0).id;
    let h = archive.reader_header(&id).unwrap();
    assert_eq!(archive.reader_window(&h, None, 0, 1, &Default::default()).unwrap().len(), 1);
    capture_state(&archive, &prompt("replacement"));
    assert!(matches!(archive.reader_header(&id), Err(agent_history::Error::ConversationNotFound)));
    while archive.prune_reader_pages(2).unwrap() > 0 {}
}

#[test]
fn mid_window_expiry_never_substitutes_the_new_head() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = create(tmp.path());
    let old = prompt(&"old".repeat(700_000));
    let id = capture_state(&archive, &old.repeat(3));
    let info = archive.revision(id).unwrap();
    let mut records = Vec::new();
    archive
        .scan_revision(id, &Default::default(), &Default::default(), &mut |r, c, _| {
            records.push((r, c.clone()));
            Ok(())
        })
        .unwrap();
    let mut seen = 0;
    let result = archive.read_window(&info, &records, 32, &Default::default(), &mut |r| {
        assert_eq!(r.raw.bytes, old[..32]);
        assert_eq!(r.revision_digest, info.digest);
        if seen == 0 {
            capture_state(&archive, &prompt("new").repeat(3));
        }
        seen += 1;
        Ok(())
    });
    match result {
        Ok(()) => assert_eq!(seen, 3),
        Err(e) => {
            assert!(seen > 0);
            assert_eq!(e.code(), "not_found");
            assert!(e.to_string().contains("expired"));
        }
    }
}
