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

fn window(a: &Archive, id: &str, view: &str) -> Value {
    let q = serde_json::from_value(json!({"id":id,"view":view})).unwrap();
    a.chat_window(&q, &Default::default()).unwrap()
}

fn check_directory(a: &Archive, id: &str, previews: &[&str]) {
    let page = window(a, id, "prompts");
    assert_eq!(page["total"], json!(previews.len()));
    assert_eq!(a.chat_header(id).unwrap()["promptCount"], page["total"]);
    let rows = page["rows"].as_array().unwrap();
    assert_eq!(rows.len(), previews.len());
    for (index, (row, preview)) in rows.iter().zip(previews).enumerate() {
        assert_eq!(row["turn"], json!(index + 1));
        assert_eq!(row["preview"], *preview);
    }
}

fn check_senders(a: &Archive, id: &str, expected: &[(u64, Option<&str>)]) {
    let page = window(a, id, "visible");
    let rows = page["rows"].as_array().unwrap();
    for &(ordinal, sender) in expected {
        let row = rows.iter().find(|row| row["ordinal"] == ordinal).unwrap();
        assert_eq!(row.get("sender"), Some(&json!(sender)), "ordinal {ordinal}");
    }
}

#[test]
fn reader_sender_codex_tasks() {
    let mut header = codex_meta(SHARED_ID, "/work");
    header["payload"]["originator"] = json!("Codex Desktop");
    let context = codex_user("<environment_context>/work</environment_context>");
    let agents =
        codex_user("# AGENTS.md instructions for /work\n<INSTRUCTIONS>Review</INSTRUCTIONS>");
    let rows = [
        header,
        start(0),
        context.clone(),
        agents.clone(),
        codex_user("First"),
        reply("a", 5),
        at(codex_user("Follow up"), 8),
        end(21, 20, 20),
        start(60),
        at(context, 60),
        at(agents, 61),
        at(codex_user("Second"), 62),
        reply("b", 65),
        end(71, 70, 10),
    ];
    let (_temp, a, id) = capture(Harness::Codex, &rows);
    assert_eq!(a.chat_info(&id).unwrap()["own"]["messages"], 3);
    check_senders(
        &a,
        &id,
        &[
            (2, Some("tool")),
            (3, Some("tool")),
            (4, Some("person")),
            (5, None),
            (6, Some("person")),
            (9, Some("tool")),
            (10, Some("tool")),
            (11, Some("person")),
        ],
    );
    check_directory(&a, &id, &["First", "Second"]);
}

#[test]
fn reader_sender_claude_runtime_and_queue() {
    let mut meta = input("meta", "Context", 5);
    meta["isMeta"] = json!(true);
    let rows = [
        prompt(),
        meta,
        wake("task", 10),
        wait_call("Read", 20),
        result(25),
        queued(),
        answer("a", 1200),
    ];
    let (_temp, a, id) = capture(Harness::ClaudeCode, &rows);
    check_senders(
        &a,
        &id,
        &[
            (0, Some("person")),
            (1, Some("tool")),
            (2, Some("tool")),
            (3, None),
            (4, None),
            (5, Some("person")),
            (6, None),
        ],
    );
    check_directory(&a, &id, &["Question"]);
}

fn check_continuation_reader(a: &Archive, id: &str) {
    check_directory(a, id, &["two"]);
    check_senders(a, id, &[(0, Some("program")), (2, Some("person")), (4, Some("program"))]);
    let page = window(a, id, "visible");
    let numbers: Vec<_> =
        page["rows"].as_array().unwrap().iter().map(|r| &r["turnNumber"]).collect();
    assert_eq!(json!(numbers), json!([null, null, 1, 1, null, null]));
}

#[test]
fn review_claude_continuations_count_the_interactive_message() {
    let (_temp, a, id) = capture(Harness::ClaudeCode, &claude_continuations());
    check_continuation_reader(&a, &id);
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
            .execute("UPDATE ah_reader_version SET renderer=11 WHERE state='published'", [])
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
    check_continuation_reader(&a, &healthy);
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
    check_directory(&a, &id, &[]);
    check_senders(&a, &id, &[(1, Some("person")), (2, Some("program"))]);
    let k = overview(&a);
    assert_eq!(k["timedHumanMessages"], 1);
    assert_eq!(k["presentMs"], 600_000);
    assert_eq!(footers(&a, &id)[0]["facts"]["agentMs"], 1_200_000);
}
