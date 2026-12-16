//! Exercise a real shared WAL store, independent member revisions and the offline reader.
use agent_history::{
    Archive, Harness, SourceRoot,
    capture::BackupOptions,
    query::{SessionQuery, SourceQuery},
};
use rusqlite::{Connection, params};
use serde_json::json;
use std::{fs, path::Path, sync::Arc};
use tempfile::tempdir;

fn store(root: &Path) -> Connection {
    fs::create_dir_all(root).unwrap();
    let db = Connection::open(root.join("sessions.db")).unwrap();
    db.execute_batch(include_str!("fixtures/devin/store.sql")).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
        INSERT INTO refinery_schema_history VALUES(21,'window_tools','synthetic','0');
        INSERT INTO sessions(id,working_directory,backend_type,model,agent_mode,created_at,last_activity_at,title,main_chain_id)
        VALUES('orchard','/synthetic/orchard','windsurf','sample','smart',1700000000,1700000001,'Survey',2),
              ('nursery','/synthetic/nursery','windsurf','sample','smart',1700000000,1700000001,'Inventory',0);
        INSERT INTO subagent_heads VALUES('orchard','worker',5,1700000001);").unwrap();
    for (sid, n, parent, role, source, text) in [
        ("orchard", 0, None, "user", "user", "Survey the orchard"),
        ("orchard", 1, Some(0), "assistant", "assistant", "First pass"),
        ("orchard", 2, Some(1), "assistant", "assistant", "Current answer"),
        ("orchard", 3, Some(0), "assistant", "assistant", "Earlier branch"),
        ("orchard", 4, None, "user", "subagent_task", "Count trees"),
        ("orchard", 5, Some(4), "assistant", "assistant", "Seven trees"),
        ("nursery", 0, None, "user", "user", "Count seedlings"),
    ] {
        let message = json!({"message_id":"repeated-id","role":role,"content":text,
            "metadata":{"telemetry":{"source":source},"is_user_input":role=="user"}});
        db.execute("INSERT INTO message_nodes(session_id,node_id,parent_node_id,chat_message,created_at) VALUES(?,?,?,?,1700000000)",params![sid,n,parent,message.to_string()]).unwrap();
    }
    db
}

fn options() -> BackupOptions {
    BackupOptions { read_git: false, ..Default::default() }
}

#[test]
fn shared_store_members_survive_replacement_deletion_and_offline_reparse() {
    let tmp = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: tmp.path().join("cli") };
    let db = store(&root.root);
    let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let save = || archive.backup(std::slice::from_ref(&root), &options()).unwrap();
    assert_eq!(save().captured, 2);
    let chats = archive.list_sessions(&SessionQuery::default()).unwrap().items;
    assert_eq!(chats.len(), 2);
    let orchard = chats.iter().find(|s| s.native_id == "orchard").unwrap();
    let nursery = chats.iter().find(|s| s.native_id == "nursery").unwrap();
    let mut bytes = Vec::new();
    archive.write_raw(orchard.revision_id, &mut bytes).unwrap();
    let evidence = std::str::from_utf8(&bytes).unwrap();
    assert!(!evidence.contains("Count seedlings"));
    assert_eq!(orchard.origin, "unknown");
    assert!(orchard.parent_id.is_none());
    let check_line = || {
        let h = archive.reader_header(&orchard.id).unwrap();
        let rows = archive.reader_visible_window(&h, None, 0, 32, &Default::default()).unwrap();
        let text = serde_json::to_string(&rows).unwrap();
        assert!(text.contains("Current answer") && text.contains("First pass"));
        assert!(!text.contains("Earlier branch") && !text.contains("Seven trees"));
        assert!(
            archive.reader_leaves(&h, &h.current_source, 0, 32, &Default::default()).unwrap().total
                >= 3
        );
    };
    check_line();
    assert_eq!(save().unchanged, 2);
    db.execute_batch("INSERT OR REPLACE INTO message_nodes(session_id,node_id,parent_node_id,chat_message,created_at,metadata)
        SELECT session_id,node_id,parent_node_id,chat_message,created_at,metadata FROM message_nodes WHERE session_id='orchard' AND node_id=1;
        INSERT INTO message_nodes(session_id,node_id,parent_node_id,chat_message,created_at) VALUES('orchard',6,3,'{',1700000002);").unwrap();
    let changed = save();
    assert_eq!((changed.captured, changed.unchanged), (1, 1));
    assert_eq!(archive.session(&nursery.id).unwrap().revision_id, nursery.revision_id);
    assert_eq!(archive.chat_header(&orchard.id).unwrap()["unparsedRecords"], 1);
    check_line();
    db.execute_batch("DELETE FROM message_nodes WHERE session_id='nursery'; DELETE FROM sessions WHERE id='nursery';").unwrap();
    save();
    let sources = archive.list_sources(&SourceQuery::default()).unwrap().items;
    assert!(sources.iter().any(|s| s.id == nursery.source_id && s.missing_since.is_some()));
    drop(db);
    fs::remove_dir_all(&root.root).unwrap();
    archive.reparse_source(&orchard.source_id, &options()).unwrap();
    check_line();
    assert_eq!(archive.session(&nursery.id).unwrap().revision_id, nursery.revision_id);
}

#[test]
fn an_interrupted_census_cannot_retire_a_member() {
    let tmp = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: tmp.path().join("cli") };
    let db = store(&root.root);
    let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    archive.backup(std::slice::from_ref(&root), &options()).unwrap();
    db.execute_batch("DELETE FROM message_nodes WHERE session_id='nursery'; DELETE FROM sessions WHERE id='nursery';").unwrap();
    let mut o = options();
    let cancel = o.cancel.clone();
    o.progress = Some(Arc::new(move |event| {
        if event.phase == "member_found" {
            cancel.cancel();
        }
    }));
    assert!(matches!(archive.backup(&[root], &o), Err(agent_history::Error::Cancelled)));
    assert!(
        archive
            .list_sources(&Default::default())
            .unwrap()
            .items
            .iter()
            .all(|s| s.missing_since.is_none())
    );
}

#[test]
fn unsupported_stores_report_one_reason_and_keep_the_previous_members() {
    let tmp = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: tmp.path().join("cli") };
    let db = store(&root.root);
    let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let save = || archive.backup(std::slice::from_ref(&root), &options()).unwrap();
    save();
    for (sql, reason) in [
        ("PRAGMA journal_mode=DELETE", "rollback-journal"),
        (
            "PRAGMA journal_mode=WAL; DROP TABLE message_nodes; CREATE TABLE messages(session_id TEXT)",
            "linear-messages",
        ),
    ] {
        db.execute_batch(sql).unwrap();
        let r = save();
        assert_eq!(r.captured, 0);
        assert_eq!(
            r.issues.iter().filter(|d| d.code == format!("devin-unsupported-{reason}")).count(),
            1
        );
        assert_eq!(archive.list_sessions(&Default::default()).unwrap().items.len(), 2);
    }
    drop(db);
    fs::create_dir(root.root.join("sessions")).unwrap();
    let r = save();
    assert!(r.issues.iter().any(|d| d.code == "devin-unsupported-folder-store"));
}

#[test]
fn only_producer_history_references_bind_files_and_inline_media_remains_readable() {
    let tmp = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: tmp.path().join("cli") };
    let db = store(&root.root);
    let names = ["history_aaaaaaaaaaaaaaaa.md", "history_bbbbbbbbbbbbbbbb.md"];
    fs::create_dir(root.root.join("summaries")).unwrap();
    for name in names {
        fs::write(root.root.join("summaries").join(name), b"Synthetic history").unwrap();
    }
    let summary = |name: &str| {
        format!(
            "You are continuing work from a previous conversation thread. Below is a summary of the previous conversation thread:\nFull conversation history saved at /synthetic/cli/summaries/{name}.\nSummary:\nSynthetic summary"
        )
    };
    let image = json!({"message_id":"input","role":"user","content":summary(names[1]),"metadata":{"telemetry":{"source":"user"},"is_user_input":true},
                     "images":[{"mime_type":"image/png","base64_data":"ZXhhbXBsZQ=="}]});
    db.execute(
        "UPDATE message_nodes SET chat_message=? WHERE session_id='orchard' AND node_id=0",
        [image.to_string()],
    )
    .unwrap();
    let compaction = json!({"message_id":"summary","role":"system","content":summary(names[0]),"metadata":{"telemetry":{"source":"compaction"}}});
    db.execute(
        "UPDATE message_nodes SET chat_message=? WHERE session_id='orchard' AND node_id=1",
        [compaction.to_string()],
    )
    .unwrap();
    let archive = Arc::new(Archive::create_unencrypted(&tmp.path().join("archive")).unwrap());
    archive.backup(std::slice::from_ref(&root), &options()).unwrap();
    let chat = archive
        .list_sessions(&Default::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| s.native_id == "orchard")
        .unwrap();
    let sources = archive.list_sources(&Default::default()).unwrap().items;
    assert!(sources.iter().any(|s| s.relative_path == format!("summaries/{}", names[0])));
    assert!(!sources.iter().any(|s| s.relative_path.contains(names[1])));
    fs::write(root.root.join("summaries").join(names[0]), b"Longer synthetic history").unwrap();
    let mut unchanged_store = options();
    unchanged_store.progress = Some(Arc::new(|event| assert_ne!(event.phase, "store_opened")));
    let changed = archive.backup(std::slice::from_ref(&root), &unchanged_store).unwrap();
    assert_eq!(changed.captured, 1, "only the named history document grew");
    {
        let reservation = archive.reserve_backup(unchanged_store).unwrap();
        let idle = reservation
            .execute(archive.start_backup_run().unwrap(), std::slice::from_ref(&root), vec![])
            .unwrap();
        assert_eq!(idle.captured, 0);
        assert!(
            reservation.source_bytes_read() >= b"Longer synthetic history".len() as u64,
            "ordinary attachments are hashed even when the database is idle"
        );
    }
    let branches = archive
        .chat_branches(&serde_json::from_value(json!({"id":chat.id})).unwrap(), &Default::default())
        .unwrap();
    let list = archive.chat_list(&Default::default()).unwrap();
    let card = list["items"].as_array().unwrap().iter().find(|row| row["id"] == chat.id).unwrap();
    assert_eq!(card["childCount"], 1);
    assert_eq!(branches["children"], json!([]));
    assert!(branches["childrenAfter"].is_null());
    let child = &branches["inSessionSubagents"][0];
    assert_eq!(child["agentId"], "worker");
    assert_eq!(child["target"]["id"], chat.id);
    assert_eq!(child["target"]["branch"], chat.source_id);
    let window = archive
        .chat_window(&serde_json::from_value(child["target"].clone()).unwrap(), &Default::default())
        .unwrap();
    let rows = window["rows"].as_array().unwrap();
    let task = rows
        .iter()
        .find(|r| {
            r["parts"].as_array().is_some_and(|p| p.iter().any(|v| v["text"] == "Count trees"))
        })
        .unwrap();
    assert_eq!(task["sender"], "program");
    assert!(rows.iter().any(|r| {
        r["parts"].as_array().is_some_and(|p| p.iter().any(|v| v["text"] == "Seven trees"))
    }));
    assert!(!rows.iter().any(|r| {
        r["parts"].as_array().is_some_and(|p| p.iter().any(|v| v["text"] == "Current answer"))
    }));
    let h = archive.reader_header(&chat.id).unwrap();
    drop(db);
    fs::remove_dir_all(&root.root).unwrap();
    let attachment=serde_json::from_value(json!({"id":chat.id,"publication":h.publication,"sourceId":chat.source_id,"ordinal":0,"key":"inline-0","offset":0,"limit":64})).unwrap();
    assert_eq!(
        archive.chat_attachment(&attachment, &Default::default()).unwrap()["bytes"],
        json!(b"example")
    );
}

#[test]
fn a_concurrent_commit_is_visible_only_to_the_next_census() {
    let tmp = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: tmp.path().join("cli") };
    let _writer = store(&root.root);
    let file = root.root.join("sessions.db");
    let mut o = options();
    let once = std::sync::Once::new();
    o.progress = Some(Arc::new(move |e| {
        if e.phase == "member_found" {
            once.call_once(|| {
                let db = Connection::open(&file).unwrap();
                db.busy_timeout(std::time::Duration::ZERO).unwrap();
                db.execute("UPDATE sessions SET title='New survey' WHERE id='orchard'", [])
                    .unwrap();
            })
        }
    }));
    let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    archive.backup(std::slice::from_ref(&root), &o).unwrap();
    let survey = || {
        archive
            .list_sessions(&Default::default())
            .unwrap()
            .items
            .into_iter()
            .find(|s| s.native_id == "orchard")
            .unwrap()
    };
    assert_eq!(survey().title.as_deref(), Some("Survey"));
    archive.backup(&[root], &options()).unwrap();
    assert_eq!(survey().title.as_deref(), Some("New survey"));
}

#[test]
fn a_bad_creation_row_keeps_its_raw_member_without_stopping_other_tools() {
    let tmp = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: tmp.path().join("cli") };
    let db = store(&root.root);
    db.execute("UPDATE sessions SET created_at='invalid' WHERE id='nursery'", []).unwrap();
    let pi = SourceRoot { harness: Harness::Pi, root: tmp.path().join("pi") };
    fs::create_dir_all(pi.root.join("sessions")).unwrap();
    fs::write(pi.root.join("sessions/other.jsonl"),br#"{"type":"session","version":3,"id":"independent","cwd":"/synthetic"}
{"type":"message","id":"question","parentId":null,"message":{"role":"user","content":"An independent question"}}
"#).unwrap();
    let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let report = archive.backup(&[root, pi], &options()).unwrap();
    assert!(report.issues.iter().any(|d| d.code == "session_metadata_unavailable"));
    let sessions = archive.list_sessions(&Default::default()).unwrap().items;
    assert!(sessions.iter().any(|s| s.native_id == "orchard"));
    assert!(sessions.iter().any(|s| s.native_id == "independent"));
    let raw = archive.list_sources(&Default::default()).unwrap().items;
    assert!(
        raw.iter()
            .any(|s| s.relative_path == "sessions.db#nursery" && s.latest_revision_id.is_some())
    );
}

#[test]
fn tools_keep_the_result_and_recorded_file_under_the_producing_call() {
    let tmp = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: tmp.path().join("cli") };
    let db = store(&root.root);
    let call = json!({"role":"assistant","message_id":"same","content":"Save the map.",
        "thinking":{"thinking":"Choose the file location.","signature":"synthetic"},
        "tool_calls":[{"id":"make-map","name":"write_file","kind":"function","index":0,"arguments":{"path":"map.txt","content":"map body"}}],
        "metadata":{"telemetry":{"source":"assistant"}}});
    let result = json!({"role":"tool","message_id":"same","tool_call_id":"make-map","content":"Saved.",
        "metadata":{"telemetry":{"source":"tool_result"},"extensions":{"chisel/tool_result_meta":{"kind":"write","success":true},
        "chisel/file_operations":[{"operation":"create","file_path":"map.txt","contents":"map body"}]}}});
    db.execute(
        "UPDATE message_nodes SET chat_message=? WHERE session_id='orchard' AND node_id=2",
        [call.to_string()],
    )
    .unwrap();
    db.execute("INSERT INTO message_nodes(session_id,node_id,parent_node_id,chat_message,created_at) VALUES('orchard',6,2,?,1700000002)",[result.to_string()]).unwrap();
    db.execute("UPDATE sessions SET main_chain_id=6 WHERE id='orchard'", []).unwrap();
    let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    archive.backup(std::slice::from_ref(&root), &options()).unwrap();
    let chat = archive
        .list_sessions(&Default::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| s.native_id == "orchard")
        .unwrap();
    drop(db);
    fs::remove_dir_all(&root.root).unwrap();
    let window = archive
        .chat_window(
            &serde_json::from_value(json!({"id":chat.id,"view":"visible"})).unwrap(),
            &Default::default(),
        )
        .unwrap();
    let rows = window["rows"].as_array().unwrap();
    let made = rows.iter().find(|r| r["role"] == "tool").unwrap();
    let call = rows
        .iter()
        .find(|r| r["parts"].as_array().is_some_and(|p| p.iter().any(|v| v["kind"] == "thinking")))
        .unwrap();
    let operation =
        call["operations"].as_array().unwrap().iter().find(|v| v["callId"] == "make-map").unwrap();
    assert_eq!(operation["resultOrdinal"], made["ordinal"]);
    assert!(
        made["parts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["text"].as_str().is_some_and(|s| s.lines().any(|l| l == "map body")))
    );
}

#[path = "devin_adapter/review.rs"]
mod review;

#[path = "devin_adapter/screens.rs"]
mod screens;

mod support;
#[path = "devin_adapter/workers.rs"]
mod workers;
