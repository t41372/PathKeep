//! Message attribution across entrypoints and rollouts, including offline reader upgrades.
use super::*;

fn claude_continuations() -> Vec<Value> {
    let mut rows = Vec::new();
    for (n, entrypoint, start, duration) in
        [("one", "sdk-cli", 0, 60), ("two", "cli", 3600, 120), ("three", "sdk-cli", 7200, 180)]
    {
        let mut prompt = input(n, n, start);
        prompt["entrypoint"] = json!(entrypoint);
        let mut reply = answer(&format!("answer-{n}"), start + duration);
        reply["entrypoint"] = json!(entrypoint);
        rows.extend([prompt, reply]);
    }
    rows
}

#[test]
fn review_claude_continuations_count_the_interactive_message() {
    let (_temp, a, id) = capture(Harness::ClaudeCode, &claude_continuations());
    let turns = footers(&a, &id);
    assert_eq!(turns.len(), 3);
    for (turn, (messages, ms)) in turns.iter().zip([(0, 60_000), (1, 120_000), (0, 180_000)]) {
        assert_eq!(turn["facts"]["messages"], messages);
        assert_eq!(turn["facts"]["agentMs"], ms);
    }
    let own = a.chat_info(&id).unwrap();
    assert_eq!(own["own"]["messages"], 1);
    let k = overview(&a);
    assert_eq!(k["timedHumanMessages"], 1);
    assert_eq!(k["presentMs"], 120_000);
    assert_eq!(k["agentSummedMs"], 360_000);
    assert_eq!(k["tokens"]["output"], 6);
}

#[test]
fn review_codex_resume_uses_the_new_rollout_originator() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("codex");
    let spec = RolloutSpec {
        thread: SHARED_ID,
        rollout: None,
        name_hour: 12,
        clock_hour: 12,
        cwd: "/work",
        base: None,
        meta: json!({"originator":"codex_exec","source":"exec"}),
        turns: &["Run"],
    };
    let run = codex_thread_rollout(&root, spec);
    codex_thread_rollout(
        &root,
        RolloutSpec {
            thread: SHARED_ID,
            rollout: Some("22222222-2222-4222-8222-222222222222"),
            name_hour: 13,
            clock_hour: 13,
            cwd: "/work",
            base: Some((&run, 3)),
            meta: json!({"originator":"codex_cli_rs","source":"cli"}),
            turns: &["Continue"],
        },
    );
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    a.backup(&[SourceRoot { harness: Harness::Codex, root }], &Default::default()).unwrap();
    let k = overview(&a);
    assert_eq!(k["conversationCount"], 1);
    assert_eq!(k["timedHumanMessages"], 1);
    assert_eq!(k["presentMs"], 60_000);
    assert_eq!(k["agentSummedMs"], 120_000);
}

#[test]
fn review_stale_readers_rebuild_independently_on_open() {
    use rusqlite::Connection;
    use vault_layout::{ArtifactId, path};

    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("logs");
    claude_main(&root, "c", &claude_continuations());
    claude_main(&root, "other", &[claude_user("other", "u", None, "/other", "Other")]);
    let archive = t.path().join("archive");
    let a = Archive::create_unencrypted(&archive).unwrap();
    a.backup(
        &[SourceRoot { harness: Harness::ClaudeCode, root: root.clone() }],
        &Default::default(),
    )
    .unwrap();
    drop(a);
    std::fs::remove_dir_all(root).unwrap();

    let model = Connection::open(path(&archive, ArtifactId::AgentHistoryReadModel)).unwrap();
    let conversation_id = |native: &str| {
        model
            .query_row(
                "SELECT conversation_id FROM ah_sessions WHERE native_id=?1",
                [native],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
    };
    let healthy = conversation_id("c");
    let damaged = conversation_id("other");
    assert_eq!(
        model
            .execute("UPDATE ah_reader_version SET renderer=8 WHERE state='published'", [])
            .unwrap(),
        2
    );
    let old_head: String = model
        .query_row(
            "SELECT publication FROM ah_reader_head WHERE conversation=?1",
            [&healthy],
            |r| r.get(0),
        )
        .unwrap();
    drop(model);

    // Preserve the lost bytes so a second open can retry the exact same revision.
    let evidence = path(&archive, ArtifactId::AgentHistoryEvidence);
    let db = Connection::open(&evidence).unwrap();
    let (hash, bytes): (String, Vec<u8>) = db
        .query_row(
            "SELECT c.hash,c.data FROM ah_sources s
         JOIN ah_revision_chunks r ON r.revision_id=s.latest_revision_id
         JOIN ah_chunks c ON c.hash=r.chunk_hash
         WHERE s.relative_path LIKE '%/other.jsonl' AND r.ordinal=0",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    db.execute("UPDATE ah_chunks SET data=x'' WHERE hash=?1", [&hash]).unwrap();
    drop(db);

    let a = Archive::open(&archive, b"").unwrap();
    let head = a.reader_header(&healthy).unwrap().publication.0;
    assert_ne!(head, old_head);
    assert_eq!(a.chat_info(&healthy).unwrap()["own"]["messages"], 1);
    assert_eq!(footers(&a, &healthy).len(), 3);
    assert_eq!(overview(&a)["presentMs"], 120_000);
    let window = serde_json::from_value(json!({"id":damaged,"limit":1})).unwrap();
    assert_eq!(
        a.chat_window(&window, &Default::default()).unwrap_err().code(),
        "reader_rebuild_required"
    );
    drop(a);

    let db = Connection::open(evidence).unwrap();
    db.execute("UPDATE ah_chunks SET data=?1 WHERE hash=?2", rusqlite::params![bytes, hash])
        .unwrap();
    drop(db);
    let a = Archive::open(&archive, b"").unwrap();
    assert_eq!(a.reader_header(&healthy).unwrap().publication.0, head);
    assert_eq!(footers(&a, &damaged).len(), 1);
}

#[test]
fn review_queued_messages_use_their_own_entrypoint() {
    let mut start = prompt();
    start["entrypoint"] = json!("sdk-cli");
    let human = queued();
    let mut program = at(queued(), 1050);
    program["uuid"] = json!("sdk-queue");
    program["entrypoint"] = json!("sdk-cli");
    let (_temp, a, id) = capture(Harness::ClaudeCode, &[start, human, program, answer("a", 1200)]);
    let k = overview(&a);
    assert_eq!(k["timedHumanMessages"], 1);
    assert_eq!(k["presentMs"], 600_000);
    assert_eq!(footers(&a, &id)[0]["facts"]["agentMs"], 1_200_000);
}
