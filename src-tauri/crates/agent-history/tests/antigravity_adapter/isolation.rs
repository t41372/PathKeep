//! Responsibilities: prove malformed native data stays local to its input.
//! Not responsible for: running a native agent or reading personal conversations.

use super::*;
use agent_history::{ParseContext, adapters::adapter};

fn root(dir: &Path) -> SourceRoot {
    SourceRoot { harness: Harness::Antigravity, root: dir.join("antigravity") }
}

#[test]
fn missing_and_mismatched_identity_leave_the_following_claude_root_readable() {
    let tmp = tempdir().unwrap();
    let ag = root(tmp.path());
    body(&ag.root, MAIN, "");
    body(&ag.root, CHILD, include_str!("../fixtures/antigravity/coordinator.sql"));
    let claude = SourceRoot { harness: Harness::ClaudeCode, root: tmp.path().join("claude") };
    write(&claude.root,&format!("projects/example/{LEGACY}.jsonl"),
        format!("{{\"type\":\"user\",\"uuid\":\"question\",\"sessionId\":\"{LEGACY}\",\"message\":{{\"role\":\"user\",\"content\":\"A separate question\"}}}}\n").as_bytes());
    let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let roots = [ag, claude];
    for _ in 0..2 {
        let run = archive
            .backup(&roots, &BackupOptions { read_git: false, ..Default::default() })
            .unwrap();
        for id in [MAIN, CHILD] {
            let path = format!("conversations/{id}.db");
            assert!(
                run.issues.iter().any(|d| d.path.as_deref() == Some(&path)),
                "{id} needs an individual diagnostic"
            );
        }
        let chats = archive.list_sessions(&SessionQuery::default()).unwrap().items;
        let saved = chats.iter().find(|s| s.harness == Harness::ClaudeCode).unwrap();
        assert_eq!(
            archive.events(&EventQuery::new(&saved.id)).unwrap().items[0].text,
            "A separate question"
        );
    }
}

#[test]
fn a_missing_payload_column_retains_every_unread_ordinal() {
    let tmp = tempdir().unwrap();
    let ag = root(tmp.path());
    let db = body(&ag.root, MAIN, include_str!("../fixtures/antigravity/coordinator.sql"));
    db.execute_batch("ALTER TABLE steps RENAME COLUMN step_payload TO obsolete_payload").unwrap();
    drop(db);
    let a = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let run = a.backup(&[ag], &Default::default()).unwrap();
    let chat = a.list_sessions(&SessionQuery::default()).unwrap().items.remove(0);
    assert_eq!(a.chat_header(&chat.id).unwrap()["physicalRecords"], 5);
    assert_eq!(a.chat_header(&chat.id).unwrap()["unparsedRecords"], 5);
    assert!(run.issues.iter().any(|issue| issue.ordinal == Some(0)));
}

#[test]
fn a_text_cell_leaves_both_neighbouring_steps_readable_offline() {
    let tmp = tempdir().unwrap();
    let ag = root(tmp.path());
    let db = body(&ag.root, MAIN, include_str!("../fixtures/antigravity/coordinator.sql"));
    db.execute("UPDATE steps SET step_payload='historical text' WHERE idx=2", []).unwrap();
    drop(db);
    let a = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let run = a.backup(std::slice::from_ref(&ag), &Default::default()).unwrap();
    assert!(run.issues.iter().any(|issue| issue.ordinal == Some(2)));
    fs::remove_dir_all(&ag.root).unwrap();
    let chat = a.list_sessions(&SessionQuery::default()).unwrap().items.remove(0);
    a.reparse_source(&chat.source_id, &Default::default()).unwrap();
    let events = a.events(&EventQuery::new(&chat.id)).unwrap().items;
    assert_eq!(events.iter().map(|r| r.ordinal).collect::<Vec<_>>(), [0, 1, 3, 4]);
    assert_eq!(a.chat_header(&chat.id).unwrap()["unparsedRecords"], 1);
}

#[test]
fn a_truncated_or_malformed_summary_does_not_poison_other_bodies() {
    let tmp = tempdir().unwrap();
    let ag = root(tmp.path());
    body(&ag.root, MAIN, include_str!("../fixtures/antigravity/coordinator.sql"));
    let a = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    for data in [&[0x0a, 0x80][..], &[0x08, 0x01], &[0x0a, 0x05, 0x0a, 0x01, b'x']] {
        write(&ag.root, "agyhub_summaries_proto.pb", data);
        let run = a.backup(std::slice::from_ref(&ag), &Default::default()).unwrap();
        assert!(run.issues.iter().any(|d| d.path.as_deref() == Some("agyhub_summaries_proto.pb")));
        let chat = a.list_sessions(&SessionQuery::default()).unwrap().items.remove(0);
        assert_eq!(a.events(&EventQuery::new(&chat.id)).unwrap().items.len(), 5);
    }
}

#[test]
fn an_escaped_side_table_name_does_not_change_the_transcript() {
    let tmp = tempdir().unwrap();
    let ag = root(tmp.path());
    let db = body(&ag.root, MAIN, include_str!("../fixtures/antigravity/coordinator.sql"));
    db.execute_batch(
        r#"CREATE TABLE "unusual""\name"(v); INSERT INTO "unusual""\name" VALUES (1);"#,
    )
    .unwrap();
    drop(db);
    let a = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    a.backup(&[ag], &Default::default()).unwrap();
    let chat = a.list_sessions(&SessionQuery::default()).unwrap().items.remove(0);
    assert_eq!(a.events(&EventQuery::new(&chat.id)).unwrap().items.len(), 5);
}

#[test]
fn malformed_evidence_is_a_diagnostic_but_reader_failure_propagates() {
    let tool = adapter(Harness::Antigravity);
    let context =
        ParseContext { relative_path: format!("conversations/{MAIN}.db"), ..Default::default() };
    let report = tool.parse(&mut &b"broken JSON\n"[..], &context, &mut |_| Ok(())).unwrap();
    assert!(report.session.is_none() && !report.diagnostics.is_empty());
    struct Broken;
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("synthetic disk failure"))
        }
    }
    assert!(tool.parse(&mut std::io::BufReader::new(Broken), &context, &mut |_| Ok(())).is_err());
}

#[test]
fn inline_media_preserve_their_mime_family_and_bytes() {
    fn field(n: u64, body: &[u8]) -> Vec<u8> {
        let mut b = vec![];
        prost::encoding::encode_varint(n << 3 | 2, &mut b);
        prost::encoding::encode_varint(body.len() as u64, &mut b);
        b.extend_from_slice(body);
        b
    }
    let tmp = tempdir().unwrap();
    let ag = root(tmp.path());
    let db = body(&ag.root, MAIN, include_str!("../fixtures/antigravity/coordinator.sql"));
    let mut user = vec![];
    for mime in ["image/png", "audio/wav", "video/webm", "application/pdf"] {
        let mut media = field(1, mime.as_bytes());
        media.extend(field(2, b"example"));
        user.extend(field(9, &media));
    }
    let mut step = vec![8, 14, 32, 3];
    step.extend(field(5, &[24, 4]));
    step.extend(field(19, &user));
    db.execute("UPDATE steps SET step_payload=?1 WHERE idx=0", [step]).unwrap();
    drop(db);
    let a = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    a.backup(&[ag], &Default::default()).unwrap();
    let chat = a.list_sessions(&SessionQuery::default()).unwrap().items.remove(0);
    let events = a.events(&EventQuery::new(&chat.id)).unwrap().items;
    let blocks = events[0].payload["message"]["content"].as_array().unwrap();
    assert_eq!(
        blocks.iter().map(|v| v["type"].as_str().unwrap()).collect::<Vec<_>>(),
        ["image", "audio", "video", "file"]
    );
    let q = serde_json::from_value(serde_json::json!({"id":chat.id,"view":"visible"})).unwrap();
    let window = a.chat_window(&q, &Default::default()).unwrap();
    let chips = window["rows"][0]["attachments"].as_array().unwrap();
    assert_eq!(chips.len(), 4);
    for chip in chips {
        let q=serde_json::from_value(serde_json::json!({"id":chat.id,"publication":window["publication"],"sourceId":chip["sourceId"],"ordinal":chip["ordinal"],"key":chip["key"],"limit":64,"offset":0})).unwrap();
        assert_eq!(
            a.chat_attachment(&q, &Default::default()).unwrap()["bytes"],
            serde_json::json!(b"example")
        );
    }
}

#[test]
fn the_hex_row_limit_keeps_the_ordinal_and_replay_resumes_at_the_next_step() {
    let tmp = tempdir().unwrap();
    let source = root(tmp.path());
    let db = body(&source.root, MAIN, include_str!("../fixtures/antigravity/coordinator.sql"));
    db.execute("UPDATE steps SET step_payload=zeroblob(3000) WHERE idx=2", []).unwrap();
    drop(db);
    let a = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let options = BackupOptions { max_record_bytes: 4096, read_git: false, ..Default::default() };
    let run = a.backup(&[source], &options).unwrap();
    assert!(run.issues.iter().any(|d| d.code == "record_too_large" && d.ordinal == Some(2)));
    let chat = a.list_sessions(&SessionQuery::default()).unwrap().items.remove(0);
    let header = a.chat_header(&chat.id).unwrap();
    assert_eq!(header["physicalRecords"], 5);
    assert_eq!(header["unparsedRecords"], 1);
    let events = a.events(&EventQuery::new(chat.id)).unwrap().items;
    assert_eq!(events.iter().map(|e| e.ordinal).collect::<Vec<_>>(), [0, 1, 3, 4]);
}
