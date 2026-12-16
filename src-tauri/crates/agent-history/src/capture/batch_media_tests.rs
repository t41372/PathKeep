//! Exercise the directory capture entry point and the immediate serving rows for media and forks.
use super::*;
use crate::{Harness, Reference};
use serde_json::json;
use std::{fs, io::Read};
use vault_store::Db;

#[test]
fn media_and_forks_use_the_group_writer_and_keep_the_old_binding() {
    let temp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let root = SourceRoot { harness: Harness::Codex, root: temp.path().join("codex") };
    let folder = root.root.join("sessions");
    fs::create_dir_all(&folder).unwrap();
    let id = "00000000-1234-4000-8000-000000000001";
    let fork = "00000000-1234-4000-8000-000000000002";
    let path = |id| folder.join(format!("rollout-2026-11-01T00-00-00-{id}.jsonl"));
    let header = |id| json!({"type":"session_meta","payload":{"id":id,"cwd":"/project"}});
    let base = format!("{}\n", header(id));
    let mut branch = header(fork);
    branch["payload"]["history_base"] =
        json!({"thread_id":id,"end_ordinal_exclusive":1,"end_byte_offset":base.len()});
    let message = json!({"type":"response_item","payload":{"type":"message","role":"user","content":[
        {"type":"input_text","text":"Review these files"},{"type":"local_image","path":"photo.png"},
        {"type":"local_image","path":"/outside-synthetic-grant/private.png"}]}});
    let photo = root.root.join("photo.png");
    fs::write(&photo, b"original photo").unwrap();
    fs::write(path(id), format!("{base}{message}\n")).unwrap();
    fs::write(path(fork), format!("{branch}\n")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2100));
    let backup = || archive.backup(std::slice::from_ref(&root), &Default::default()).unwrap();
    let first = backup();
    assert_eq!(first.status, "complete", "{:?}", first.issues);
    assert_eq!(first.batch_files, 3);
    assert_eq!(first.batch_bytes, first.bytes);
    assert!(first.issues.iter().any(|d| d.detail.as_deref() == Some("outside_roots")));
    let valid = archive
        .store
        .read(Db::AgentHistoryReadModel, |s| {
            s.query_one("SELECT count(*) FROM ah_lineage_validation WHERE valid=1", (), |r| {
                Ok(r.get::<i64>(0)?)
            })
        })
        .unwrap();
    assert_eq!(valid, 1);
    let saved = archive
        .list_sources(&Default::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| s.relative_path.contains(id))
        .unwrap();
    let revision = saved.latest_revision_id.unwrap();
    let pointer = Reference {
        kind: "attachment".into(),
        target: "photo.png".into(),
        end_byte_offset: None,
        end_ordinal_exclusive: None,
    };
    let original = archive.bound_reference(revision, &pointer).unwrap().unwrap();
    fs::write(&photo, b"replacement").unwrap();
    let second = backup();
    assert_eq!(second.captured, 1);
    assert_eq!(second.batch_files, 1);
    let replacement = archive.bound_reference(revision, &pointer).unwrap().unwrap();
    assert_ne!(replacement.id, original.id);
    fs::remove_file(photo).unwrap();
    backup();
    assert_eq!(archive.bound_reference(revision, &pointer).unwrap().unwrap().id, replacement.id);
    for (r, expected) in
        [(original, b"original photo".as_slice()), (replacement, b"replacement".as_slice())]
    {
        let mut bytes = Vec::new();
        archive.raw_reader(r.id).unwrap().read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, expected);
    }
}

#[test]
fn superseded_transcripts_and_descriptor_metadata_keep_their_raw_only_roles() {
    let temp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let root = SourceRoot { harness: Harness::ClaudeCode, root: temp.path().join("claude") };
    let project = root.root.join("projects/test");
    fs::create_dir_all(&project).unwrap();
    let current = b"{\"type\":\"user\",\"sessionId\":\"s\",\"uuid\":\"u\",\"message\":{\"role\":\"user\",\"content\":\"current\"}}\n";
    let retired = b"{\"type\":\"user\",\"sessionId\":\"old\",\"message\":{\"role\":\"user\",\"content\":\"retired\"}}\n";
    for (name, bytes) in [
        ("s.jsonl", current.as_slice()),
        ("s.jsonl.superseded-123", retired.as_slice()),
        ("s.orphaned-123-old.jsonl", retired.as_slice()),
        ("local_project.json", b"{}".as_slice()),
    ] {
        fs::write(project.join(name), bytes).unwrap();
    }
    std::thread::sleep(std::time::Duration::from_millis(2100));
    let backup = || archive.backup(std::slice::from_ref(&root), &Default::default()).unwrap();
    let first = backup();
    assert_eq!(first.batch_files, 4);
    assert_eq!(archive.chat_counts(&Default::default()).unwrap()["savedRoots"], 1);
    fs::write(project.join("s.jsonl.superseded-123"), b"second raw version").unwrap();
    let next = backup();
    assert_eq!(next.batch_files, 1);
    assert_eq!(next.unchanged, 3);
    assert_eq!(archive.chat_counts(&Default::default()).unwrap()["savedRoots"], 1);
    let sources = archive.list_sources(&Default::default()).unwrap().items;
    let saved = sources.iter().find(|s| s.relative_path.ends_with(".superseded-123")).unwrap();
    let mut output = Vec::new();
    archive.write_raw(saved.latest_revision_id.unwrap(), &mut output).unwrap();
    assert_eq!(output, b"second raw version");
}

#[test]
fn a_second_rollout_elects_the_longer_copy_on_capture_and_parser_reread() {
    let temp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let root = SourceRoot { harness: Harness::Codex, root: temp.path().join("codex") };
    let folder = root.root.join("sessions");
    fs::create_dir_all(&folder).unwrap();
    let thread = "00000000-1234-4000-8000-000000000001";
    let prefix =
        format!("{}\n", json!({"type":"session_meta","payload":{"id":thread,"cwd":"/project"}}));
    let path = folder.join(format!("rollout-2026-11-01T00-00-00-{thread}.jsonl"));
    fs::write(path, &prefix).unwrap();
    let backup =
        |options: &BackupOptions| archive.backup(std::slice::from_ref(&root), options).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2100));
    let options = BackupOptions::default();
    assert_eq!(backup(&options).batch_files, 1);

    let longer = format!(
        "{prefix}{}\n",
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"new turn"}]}})
    );
    let compressed = zstd::encode_all(longer.as_bytes(), 1).unwrap();
    let path =
        folder.join("rollout-2026-11-02T00-00-00-00000000-1234-4000-8000-000000000002.jsonl.zst");
    fs::write(path, &compressed).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2100));
    let report = backup(&options);
    assert_eq!(report.batch_transcript_bytes, compressed.len() as u64);

    const COPIES: &str = "SELECT count(*),sum(copy.copy_of_source_id=current.id)
        FROM ah_sessions current JOIN ah_sessions copy ON copy.conversation_id=current.conversation_id
        AND copy.id<>current.id WHERE current.conversation_current=1
        AND current.relative_path LIKE '%.zst'";
    let elected = || {
        archive
            .store
            .read(Db::AgentHistoryReadModel, |tx| {
                tx.query_one(COPIES, (), |row| Ok((row.get::<i64>(0)?, row.get::<i64>(1)?)))
            })
            .unwrap()
    };
    assert_eq!(elected(), (1, 1));
    let reread =
        backup(&BackupOptions { max_record_bytes: options.max_record_bytes / 2, ..options });
    assert_eq!(reread.captured, 0);
    assert_eq!(reread.grouped_unchanged_files, 2);
    assert_eq!(elected(), (1, 1));
}
