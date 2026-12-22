//! Exercise the store boundary through public backup and reader entry points.
use super::*;

/// Query the actual kernel lock from outside the reader process. F_GETLK does
/// not report the calling process's own locks and never acquires a lock.
#[cfg(unix)]
#[test]
#[ignore = "child process of the snapshot lock regressions"]
fn inspect_parent_shared_lock() {
    use std::os::fd::AsRawFd;
    let Some(path) = std::env::var_os("PATHKEEP_TEST_LOCK_DATABASE") else { return };
    let parent: i32 = std::env::var("PATHKEEP_TEST_LOCK_OWNER").unwrap().parse().unwrap();
    let file = fs::File::open(path).unwrap();
    // SQLite's unix VFS holds a read lock in the 510-byte SHARED range.
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_start = 0x4000_0000 + 2;
    lock.l_len = 510;
    lock.l_whence = libc::SEEK_SET as _;
    lock.l_type = libc::F_WRLCK as _;
    // F_GETLK writes the conflict description into this initialized flock.
    assert_eq!(unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut lock) }, 0);
    assert_eq!(
        (i64::from(lock.l_type), lock.l_pid),
        (i64::from(libc::F_RDLCK), parent),
        "snapshot lost its main-file lock"
    );
    println!("observed parent SQLite lock");
}

#[cfg(unix)]
fn inspect_lock(path: &Path) -> std::process::Output {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "review::inspect_parent_shared_lock", "--ignored", "--nocapture"])
        .env("PATHKEEP_TEST_LOCK_DATABASE", path)
        .env("PATHKEEP_TEST_LOCK_OWNER", std::process::id().to_string())
        .output()
        .unwrap();
    if child.status.success() {
        assert!(
            String::from_utf8_lossy(&child.stdout).contains("observed parent SQLite lock"),
            "child probe did not run"
        );
    }
    child
}

#[cfg(unix)]
#[test]
fn shared_sqlite_export_retains_its_kernel_lock_while_emitting_rows() {
    struct Output<'a> {
        path: &'a Path,
        inspected: bool,
    }
    impl std::io::Write for Output<'_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if !self.inspected {
                let p = inspect_lock(self.path);
                assert!(p.status.success(), "{}", String::from_utf8_lossy(&p.stderr));
                self.inspected = true;
            }
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let t = tempdir().unwrap();
    drop(store(t.path()));
    let path = t.path().join("sessions.db");
    let mut sink = Output { path: &path, inspected: false };
    agent_history::sqlite::capture_sqlite(&path, &mut sink, &|| false).unwrap();
    assert!(sink.inspected);
}

#[cfg(unix)]
#[test]
fn review_regression_snapshot_keeps_its_kernel_lock() {
    let tmp = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: tmp.path().join("cli") };
    drop(store(&root.root));
    let database = root.root.join("sessions.db");
    let checked = Arc::new(std::sync::OnceLock::new());
    let result = checked.clone();
    let preview_root = root.clone();
    let mut o = options();
    o.progress = Some(Arc::new(move |p| {
        if p.phase == "member_found" {
            result.get_or_init(|| {
                let row = agent_history::capture::inventory_root(
                    &preview_root,
                    &Default::default(),
                    |_| {},
                )
                .unwrap();
                assert_eq!(row.reason, None);
                inspect_lock(&database)
            });
        }
    }));
    let a = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    a.backup(&[root], &o).unwrap();
    let child = checked.get().expect("the census reached a member");
    assert!(child.status.success(), "{}", String::from_utf8_lossy(&child.stderr));
}

#[test]
fn review_regression_member_footer_counts_its_tables_once() {
    let tmp = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: tmp.path().join("cli") };
    let _writer = store(&root.root);
    let a = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    a.backup(&[root], &options()).unwrap();
    for chat in a.list_sessions(&Default::default()).unwrap().items {
        let mut bytes = vec![];
        a.write_raw(chat.revision_id, &mut bytes).unwrap();
        let rows: Vec<serde_json::Value> = std::str::from_utf8(&bytes)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let actual = rows.iter().filter(|r| r["type"] == "table").count();
        assert_eq!(rows.last().unwrap()["tables"], actual);
    }
}

#[test]
fn member_heads_publish_only_after_the_last_member_was_staged() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let t = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: t.path().join("cli") };
    let _writer = store(&root.root);
    let archive = Arc::new(Archive::create_unencrypted(&t.path().join("archive")).unwrap());
    let reader = archive.clone();
    let calls = Arc::new(AtomicUsize::new(0));
    let visited = calls.clone();
    let mut o = options();
    o.progress = Some(Arc::new(move |p| {
        if p.phase == "member_found" && visited.fetch_add(1, Ordering::SeqCst) == 1 {
            let seen = reader.list_sources(&Default::default()).unwrap().items;
            assert!(
                seen.iter().all(|s| s.latest_revision_id.is_none()),
                "verified a source head before finishing the pinned census"
            );
        }
    }));
    archive.backup(&[root], &o).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(archive.list_sessions(&Default::default()).unwrap().items.len(), 2);
}

#[test]
fn one_bad_node_records_one_note_under_its_member() {
    let t = tempdir().unwrap();
    let path = t.path().join("archive");
    let root = SourceRoot { harness: Harness::Devin, root: t.path().join("cli") };
    let db = store(&root.root);
    db.execute(
        "UPDATE message_nodes SET chat_message='{' WHERE session_id='orchard' AND node_id=1",
        [],
    )
    .unwrap();
    let a = Archive::create_unencrypted(&path).unwrap();
    let report = a.backup(&[root], &options()).unwrap();
    assert_eq!(report.issues.iter().filter(|d| d.code == "record-unrecognized").count(), 1);
    drop(a);
    let evidence =
        Connection::open(vault_layout::path(&path, vault_layout::ArtifactId::AgentHistoryEvidence))
            .unwrap();
    let subjects = evidence
        .prepare("SELECT subject FROM ah_capture_notes WHERE code='record-unrecognized'")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(subjects, ["sessions.db#orchard"]);
    assert_eq!(evidence.query_row("SELECT sum(seen) FROM ah_run_note_counts WHERE run_id=? AND code='record-unrecognized'",[report.run_id],|r|r.get::<_,i64>(0)).unwrap(),1);
}

#[test]
fn a_leftover_folder_warns_without_hiding_the_live_database() {
    let t = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: t.path().join("cli") };
    let _writer = store(&root.root);
    fs::create_dir(root.root.join("sessions")).unwrap();
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    let r = a.backup(&[root], &options()).unwrap();
    assert_eq!(r.issues.iter().filter(|d| d.code == "devin-unsupported-folder-store").count(), 1);
    assert_eq!(a.list_sessions(&Default::default()).unwrap().items.len(), 2);
}

#[test]
fn a_bad_image_leaves_its_sibling_call_text_and_valid_image_readable() {
    let t = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: t.path().join("cli") };
    let db = store(&root.root);
    let msg = json!({"message_id":"one","role":"assistant","content":"Keep this answer","metadata":{"telemetry":{"source":"assistant"}},
        "tool_calls":[{"id":"one-call","name":"survey","arguments":{"count":7}}],
        "images":[{"mime_type":"image/png"},{"mime_type":"image/png","base64_data":"YWJj"}]});
    db.execute(
        "UPDATE message_nodes SET chat_message=? WHERE session_id='orchard' AND node_id=2",
        [msg.to_string()],
    )
    .unwrap();
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    a.backup(&[root], &options()).unwrap();
    let s = a
        .list_sessions(&Default::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| s.native_id == "orchard")
        .unwrap();
    assert_eq!(a.chat_header(&s.id).unwrap()["unparsedRecords"], 1);
    use agent_history::adapters::interpretation::AuthoredClass;
    let mut affected = 0;
    a.scan_interpreted_revision(
        s.revision_id,
        &Default::default(),
        &Default::default(),
        &mut |record| {
            if record.native_id.as_deref() == Some("orchard#2") {
                affected += 1;
                assert_eq!(
                    record
                        .parts
                        .iter()
                        .filter(|b| b.class == AuthoredClass::Unread)
                        .map(|b| b.number)
                        .collect::<Vec<_>>(),
                    [2]
                );
                assert!(record.parts.iter().any(|b| b.class == AuthoredClass::Agent
                    && b.text.as_deref() == Some("Keep this answer")));
            }
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(affected, 1);
    let w = a
        .chat_window(&serde_json::from_value(json!({"id":s.id})).unwrap(), &Default::default())
        .unwrap();
    let r = w["rows"].as_array().unwrap().iter().find(|r| r["nativeId"] == "orchard#2").unwrap();
    assert!(r["parts"].as_array().unwrap().iter().any(|p| p["text"] == "Keep this answer"));
    assert!(r["operations"].as_array().unwrap().iter().any(|p| p["callId"] == "one-call"));
    assert_eq!(r["attachments"].as_array().unwrap().len(), 1);
}

#[test]
fn a_receipt_missing_a_seen_member_falls_back_to_a_census() {
    let t = tempdir().unwrap();
    let path = t.path().join("archive");
    let root = SourceRoot { harness: Harness::Devin, root: t.path().join("cli") };
    let _writer = store(&root.root);
    let a = Archive::create_unencrypted(&path).unwrap();
    let run = a.backup(std::slice::from_ref(&root), &options()).unwrap().run_id;
    drop(a);
    {
        let e = Connection::open(vault_layout::path(
            &path,
            vault_layout::ArtifactId::AgentHistoryEvidence,
        ))
        .unwrap();
        assert_eq!(e.execute("DELETE FROM ah_source_observations WHERE run_id=? AND source_id=(SELECT id FROM ah_sources WHERE relative_path='sessions.db#nursery')",[run]).unwrap(),1);
    }
    let a = Archive::open(&path, b"").unwrap();
    let opened = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let witness = opened.clone();
    let mut o = options();
    o.progress = Some(Arc::new(move |p| {
        if p.phase == "store_opened" {
            witness.store(true, std::sync::atomic::Ordering::SeqCst)
        }
    }));
    let result = a.backup(&[root], &o).unwrap();
    assert!(opened.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(result.unchanged, 2);
}

#[test]
fn clean_exit_then_empty_wal_allows_the_next_idle_skip() {
    let t = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: t.path().join("cli") };
    drop(store(&root.root));
    assert!(!root.root.join("sessions.db-wal").exists());
    let path = t.path().join("archive");
    let a = Archive::create_unencrypted(&path).unwrap();
    a.backup(std::slice::from_ref(&root), &options()).unwrap();
    // A restart can renumber the volume without changing the database or its WAL.
    #[cfg(unix)]
    let a = {
        drop(a);
        let db = Connection::open(vault_layout::path(
            &path,
            vault_layout::ArtifactId::AgentHistoryReadModel,
        ))
        .unwrap();
        let updated = db
            .execute(
                "UPDATE ah_meta SET value=json_set(value,
             '$.marks.main.identity[0]', json_extract(value,'$.marks.main.identity[0]')+1,
             '$.marks.wal.identity[0]', json_extract(value,'$.marks.wal.identity[0]')+1)
             WHERE key LIKE 'devin-census/%'",
                [],
            )
            .unwrap();
        assert_eq!(updated, 1);
        drop(db);
        Archive::open(&path, b"").unwrap()
    };
    let mut o = options();
    o.progress = Some(Arc::new(|p| assert_ne!(p.phase, "store_opened")));
    assert_eq!(a.backup(std::slice::from_ref(&root), &o).unwrap().unchanged, 2);

    let writer = Connection::open(root.root.join("sessions.db")).unwrap();
    writer.execute("UPDATE sessions SET title='New title' WHERE id='orchard'", []).unwrap();
    assert_eq!(a.backup(&[root], &options()).unwrap().captured, 1);
}

#[test]
fn edits_show_three_lines_of_context_and_deletes_hide_the_old_body() {
    let t = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: t.path().join("cli") };
    let db = store(&root.root);
    let old = (1..=15).map(|v| format!("line {v:02}\n")).collect::<String>();
    let msg = json!({"role":"tool","message_id":"result","tool_call_id":"edit","content":"Edit finished","metadata":{"telemetry":{"source":"tool_result"},"extensions":{"chisel/file_operations":[
        {"operation":"edit","file_path":"map.txt","prev_contents":old,"new_contents":old.replace("line 08","new 08")},
        {"operation":"delete","file_path":"draft.txt","prev_contents":"obsolete material"}]}}});
    db.execute(
        "UPDATE message_nodes SET chat_message=? WHERE session_id='orchard' AND node_id=2",
        [msg.to_string()],
    )
    .unwrap();
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    a.backup(&[root], &options()).unwrap();
    let chat = a
        .list_sessions(&Default::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| s.native_id == "orchard")
        .unwrap();
    let event = a
        .events(&agent_history::query::EventQuery::new(&chat.id))
        .unwrap()
        .items
        .into_iter()
        .find(|e| e.native_id.as_deref() == Some("orchard#2"))
        .unwrap();
    assert_eq!(event.text, "Edit finished");
    let hits = a
        .search(&agent_history::search::SearchQuery {
            text: "obsolete material".into(),
            harness: Some(Harness::Devin),
            project_path: None,
            limit: 10,
        })
        .unwrap();
    assert!(
        hits.complete && hits.items.is_empty(),
        "deleted file contents reached authored search"
    );
    let h = a.reader_header(&chat.id).unwrap();
    let row = a
        .reader_visible_window(&h, None, 0, 30, &Default::default())
        .unwrap()
        .into_iter()
        .find(|r| r.native_id.as_deref() == Some("orchard#2"))
        .unwrap();
    let contents = row.parts.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n");
    assert!(contents.contains("@@ -5,7 +5,7 @@") && contents.contains("-line 08\n+new 08"));
    assert!(contents.contains(" line 05") && contents.contains(" line 11"));
    assert!(!contents.contains("line 04") && !contents.contains("line 12"));
    assert!(contents.contains("Deleted draft.txt") && !contents.contains("obsolete material"));
}

#[test]
fn in_session_heads_have_their_own_cursor_and_parent_address() {
    let t = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: t.path().join("cli") };
    let db = store(&root.root);
    db.execute("INSERT INTO subagent_heads VALUES('orchard','assistant',3,1700000001)", [])
        .unwrap();
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    a.backup(&[root], &options()).unwrap();
    let c = a
        .list_sessions(&Default::default())
        .unwrap()
        .items
        .into_iter()
        .find(|c| c.native_id == "orchard")
        .unwrap();
    let branches = |fields: serde_json::Value| {
        let mut q = json!({"id":c.id,"limit":1});
        for (k, v) in fields.as_object().unwrap() {
            q[k] = v.clone();
        }
        a.chat_branches(&serde_json::from_value(q).unwrap(), &Default::default()).unwrap()
    };
    let first = branches(json!({"childrenAfter":"unrelated-child-cursor"}));
    let cursor = &first["inSessionSubagentsAfter"];
    assert_eq!(cursor, "assistant");
    assert!(first["childrenAfter"].is_null());
    let next = branches(json!({"inSessionSubagentsAfter":cursor}));
    assert!(next["inSessionSubagentsAfter"].is_null());
    assert_eq!(
        next["inSessionSubagents"],
        json!([{"agentId":"worker","target":{"id":c.id,"branch":c.source_id,"leaf":5}}])
    );
    let old = format!("subagent/{}/{}/worker", c.id, c.source_id);
    assert!(a.chat_header(&old).is_err());
    assert!(
        a.mark_conversation(
            &old,
            &agent_history::archive::ConversationMark { starred: Some(true), ..Default::default() },
            true
        )
        .is_err()
    );
    assert!(!a.session(&c.id).unwrap().starred);
}

#[test]
fn cancelling_after_a_staged_member_preserves_its_previous_verified_head() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let t = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: t.path().join("cli") };
    let db = store(&root.root);
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    a.backup(std::slice::from_ref(&root), &options()).unwrap();
    let nursery = a
        .list_sessions(&Default::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| s.native_id == "nursery")
        .unwrap();
    db.execute("UPDATE sessions SET title='Changed' WHERE id='nursery'", []).unwrap();
    let mut o = options();
    let cancel = o.cancel.clone();
    let count = AtomicUsize::new(0);
    o.progress = Some(Arc::new(move |e| {
        if e.phase == "member_found" && count.fetch_add(1, Ordering::SeqCst) == 1 {
            cancel.cancel()
        }
    }));
    assert!(matches!(
        a.backup(std::slice::from_ref(&root), &o),
        Err(agent_history::Error::Cancelled)
    ));
    assert_eq!(a.latest_revision(&nursery.source_id).unwrap().unwrap().id, nursery.revision_id);
    a.backup(&[root], &options()).unwrap();
    assert_eq!(a.session(&nursery.id).unwrap().title.as_deref(), Some("Changed"));
}

/// Devin records what an edit did under the result (`chisel/file_operations`), and its edit tools
/// have their own names (the fixture's `edit_file`). Edit accounting read only the call's name and
/// arguments, so a Devin session that changed files had no edits: not under "has edits", no
/// changed files or lines in its info or in Insights.
#[test]
fn an_edit_recorded_under_its_result_counts_as_an_edit() {
    let t = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: t.path().join("cli") };
    let db = store(&root.root);
    let call = json!({"role":"assistant","message_id":"call","content":"Fixing the map",
        "tool_calls":[{"id":"edit","name":"edit_file","kind":"function","index":0,"arguments":{"target":"map.txt"}}],
        "metadata":{"telemetry":{"source":"assistant"}}});
    let old = (1..=6).map(|v| format!("line {v}\n")).collect::<String>();
    let result = json!({"role":"tool","message_id":"result","tool_call_id":"edit","content":"Edit finished",
        "metadata":{"telemetry":{"source":"tool_result"},"extensions":{"chisel/file_operations":[
            {"operation":"edit","file_path":"map.txt","prev_contents":old,"new_contents":old.replace("line 3","new 3")},
            {"operation":"create","file_path":"legend.txt","contents":"north\nsouth\n"}]}}});
    for (node, message) in [(1, call), (2, result)] {
        db.execute(
            "UPDATE message_nodes SET chat_message=? WHERE session_id='orchard' AND node_id=?",
            params![message.to_string(), node],
        )
        .unwrap();
    }
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    a.backup(&[root], &options()).unwrap();
    let chat = a
        .list_sessions(&Default::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| s.native_id == "orchard")
        .unwrap();
    let info = a.chat_info(&chat.id).unwrap();
    assert_eq!(info["editedFileCount"], 2, "{info}");
    let edited =
        a.chat_list(&serde_json::from_value(json!({"flags":["hasEdits"]})).unwrap()).unwrap();
    assert!(edited.to_string().contains(&chat.id), "listed under has edits: {edited}");
}

/// Devin can replace a call's node after its result was written, which gives the call a later
/// row than the result. The edit the result records (a created file of one line) must still win
/// over the one the call's arguments suggest (a write of unknown length).
#[test]
fn a_recorded_edit_wins_over_a_replaced_call_that_comes_after_it() {
    let t = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: t.path().join("cli") };
    let db = store(&root.root);
    let call = json!({"role":"assistant","message_id":"call","content":"Saving the map",
        "tool_calls":[{"id":"make-map","name":"write_file","kind":"function","index":0,"arguments":{"path":"map.txt","content":"map body"}}],
        "metadata":{"telemetry":{"source":"assistant"}}});
    let result = json!({"role":"tool","message_id":"result","tool_call_id":"make-map","content":"Saved.",
        "metadata":{"telemetry":{"source":"tool_result"},"extensions":{"chisel/file_operations":[
            {"operation":"create","file_path":"map.txt","contents":"map body"}]}}});
    for (node, message) in [(1, call), (2, result)] {
        db.execute(
            "UPDATE message_nodes SET chat_message=? WHERE session_id='orchard' AND node_id=?",
            params![message.to_string(), node],
        )
        .unwrap();
    }
    // The replaced call gets a row after its result.
    db.execute_batch("INSERT OR REPLACE INTO message_nodes(session_id,node_id,parent_node_id,chat_message,created_at,metadata)
        SELECT session_id,node_id,parent_node_id,chat_message,created_at,metadata FROM message_nodes WHERE session_id='orchard' AND node_id=1;").unwrap();
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    a.backup(&[root], &options()).unwrap();
    let chat = a
        .list_sessions(&Default::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| s.native_id == "orchard")
        .unwrap();
    let info = a.chat_info(&chat.id).unwrap();
    assert_eq!(
        (&info["own"]["addedLines"], &info["own"]["unknownEditCounts"]),
        (&json!(1), &json!(0)),
        "{info}"
    );
}
