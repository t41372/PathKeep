//! Change real source bytes between their digest and their ordered copy.
use super::*;
use serde_json::json;
use std::{fs, io::Write, sync::Mutex};

/// Run details read the note ledger independently of the terminal report.
fn assert_stored_deferrals(archive: &Archive, report: &BackupReport) {
    let run = report.run_id;
    let rows = archive
        .store
        .read(vault_store::Db::AgentHistoryEvidence, move |tx| {
            tx.query(
                "SELECT o.path, o.detail FROM ah_run_notes o
             JOIN ah_capture_notes n ON n.id = o.note_id
             WHERE o.run_id = ?1 AND n.code = 'source_changed_during_capture'",
                [run],
                |row| Ok((row.get::<Option<String>>(0)?, row.get::<String>(1)?)),
            )
        })
        .unwrap();
    let mut stored: Vec<_> = rows
        .into_iter()
        .map(|(path, text)| {
            let detail: serde_json::Value = serde_json::from_str(&text).unwrap();
            (
                path,
                detail["subject"].as_str().unwrap().to_owned(),
                detail["earlierCopyKept"].as_bool().unwrap(),
            )
        })
        .collect();
    let outcome = report.capture_outcome.as_ref().unwrap();
    let mut expected: Vec<_> = outcome
        .deferred
        .iter()
        .map(|item| (item.path.clone(), item.subject.to_owned(), item.earlier_copy_kept))
        .collect();
    stored.sort_unstable();
    expected.sort_unstable();
    assert_eq!(stored, expected);
}

#[test]
fn changing_files_and_references_get_one_root_end_attempt() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("pi");
    let sessions = root.join("sessions");
    fs::create_dir_all(&sessions).unwrap();
    let source = SourceRoot { harness: crate::Harness::Pi, root: root.clone() };
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let seeds = |label: &str| {
        let output = root.join(format!("output-{label}"));
        let parent = root.join(format!("parent-{label}"));
        fs::write(&output, b"original output").unwrap();
        fs::write(&parent, format!("{}\n", json!({"type":"session","version":3,"id":label})))
            .unwrap();
        let head = json!({"type":"session","version":3,"id":format!("refs-{label}"),"parentSession":parent});
        let result = json!({"type":"message","id":"s","message":{"role":"bashExecution","command":"cmd",
            "output":"short","truncated":true,"fullOutputPath":output}});
        fs::write(sessions.join(format!("refs-{label}.jsonl")), format!("{head}\n{result}\n"))
            .unwrap();
    };
    let transcript = |name: &str, message: &str| {
        let header = json!({"type":"session","version":3,"id":name});
        let turn = json!({"type":"message","id":"u","message":{"role":"user","content":message}});
        fs::write(sessions.join(format!("{name}.jsonl")), format!("{header}\n{turn}\n")).unwrap();
    };
    seeds("kept");
    transcript("c-kept", "before");
    archive.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
    seeds("new");
    transcript("a-settles", "live");
    transcript("b-new", "live");
    transcript("c-kept", "after");
    for name in ["parent-kept", "output-kept"] {
        fs::OpenOptions::new()
            .append(true)
            .open(root.join(name))
            .unwrap()
            .write_all(b"\n")
            .unwrap();
    }
    let copies = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = copies.clone();
    let options = BackupOptions {
        read_git: false,
        after_inspection: Some(Arc::new(move |path| {
            let name = path.file_name().unwrap().to_str().unwrap();
            if name.starts_with("refs-") {
                return;
            }
            let mut seen = seen.lock().unwrap();
            if name != "a-settles.jsonl" || !seen.iter().any(|v| v == name) {
                fs::OpenOptions::new().append(true).open(path).unwrap().write_all(b"\n").unwrap();
            }
            seen.push(name.into());
        })),
        ..Default::default()
    };
    let report = archive.backup(&[source], &options).unwrap();
    assert_stored_deferrals(&archive, &report);
    let seen = copies.lock().unwrap();
    for name in [
        "a-settles.jsonl",
        "b-new.jsonl",
        "c-kept.jsonl",
        "output-kept",
        "parent-kept",
        "output-new",
        "parent-new",
    ] {
        assert_eq!(seen.iter().filter(|n| n.as_str() == name).count(), 2, "{name}: {seen:?}");
    }
    let last_first = seen
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .iter()
        .map(|name| seen.iter().position(|n| n == *name).unwrap())
        .max()
        .unwrap();
    assert!(seen.iter().rposition(|n| n == "a-settles.jsonl").unwrap() > last_first);
    let outcome = serde_json::to_value(report.capture_outcome.unwrap()).unwrap();
    assert_eq!(report.status, "complete");
    assert_eq!(outcome["warningCount"], 0);
    assert_eq!(outcome["deferredCount"], 6);
    let deferred = outcome["deferred"].as_array().unwrap();
    for subject in ["file", "attachment", "lineage"] {
        let mut copies = deferred
            .iter()
            .filter(|d| d["subject"] == subject)
            .map(|d| d["earlierCopyKept"].as_bool().unwrap())
            .collect::<Vec<_>>();
        copies.sort();
        assert_eq!(copies, [false, true], "{subject}");
    }
    let run = report.run_id;
    let visited = archive
        .store
        .read(vault_store::Db::AgentHistoryEvidence, move |s| {
            s.query_one(
                "SELECT SUM(quantity) FROM ah_run_totals WHERE run_id=?1 AND metric='filesVisited'",
                [run],
                |r| Ok(r.get::<i64>(0)?),
            )
        })
        .unwrap();
    assert_eq!(visited, 9);
}

#[test]
fn a_catalogue_still_changing_on_its_second_read_is_deferred() {
    use std::{
        fs::OpenOptions,
        io::Write,
        sync::atomic::{AtomicUsize, Ordering},
    };
    let directory = tempfile::tempdir().unwrap();
    let source = SourceRoot {
        harness: crate::Harness::Antigravity,
        root: directory.path().join("antigravity"),
    };
    fs::create_dir(&source.root).unwrap();
    let archive = Archive::create_unencrypted(&directory.path().join("archive")).unwrap();
    let known = "agyhub_summaries_proto.pb";
    let fresh = "jetbox_summaries_proto.pb";
    let map = hex::decode(include_str!("../../tests/fixtures/antigravity/summary-map.hex").trim())
        .unwrap();
    fs::write(source.root.join(known), &map).unwrap();
    archive.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
    fs::write(source.root.join(fresh), &map).unwrap();
    OpenOptions::new()
        .append(true)
        .open(source.root.join(known))
        .unwrap()
        .write_all(&[0x18, 1])
        .unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    let attempts = reads.clone();
    let options = BackupOptions {
        after_inspection: Some(Arc::new(move |path| {
            attempts.fetch_add(1, Ordering::Relaxed);
            OpenOptions::new().append(true).open(path).unwrap().write_all(&[0x18, 1]).unwrap();
        })),
        ..Default::default()
    };
    let report = archive.backup(&[source], &options).unwrap();
    assert_stored_deferrals(&archive, &report);
    assert_eq!(reads.load(Ordering::Relaxed), 4);
    let outcome = report.capture_outcome.unwrap();
    assert_eq!(outcome.deferred_count, 2);
    for (name, kept) in [(known, true), (fresh, false)] {
        let item = outcome.deferred.iter().find(|item| item.path.as_deref() == Some(name)).unwrap();
        assert_eq!(item.earlier_copy_kept, kept);
        assert_eq!(item.subject, "file");
    }
    let run = report.run_id;
    let state = archive
        .store
        .read(vault_store::Db::AgentHistoryEvidence, move |s| {
            s.query_one("SELECT state FROM ah_run_roots WHERE run_id=?1", [run], |r| {
                Ok(r.get::<String>(0)?)
            })
        })
        .unwrap();
    assert_eq!(state, "changing");
    assert_eq!(report.status, "complete");
    assert_eq!((outcome.warning_count, outcome.note_count), (0, 0));
}

#[test]
fn a_changing_devin_history_is_deferred_as_an_attachment() {
    let temp = tempfile::tempdir().unwrap();
    let source = SourceRoot { harness: crate::Harness::Devin, root: temp.path().join("cli") };
    let summaries = source.root.join("summaries");
    fs::create_dir_all(&summaries).unwrap();
    let name = "history_aaaaaaaaaaaaaaaa.md";
    let history = summaries.join(name);
    fs::write(&history, "Synthetic history").unwrap();
    let db = rusqlite::Connection::open(source.root.join("sessions.db")).unwrap();
    db.execute_batch(include_str!("../../tests/fixtures/devin/store.sql")).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL;
        INSERT INTO sessions(id,working_directory,backend_type,model,agent_mode,created_at,last_activity_at,main_chain_id)
        VALUES('session','/fixture','test','test','test',1700000000,1700000000,0)").unwrap();
    let summary = format!(
        "You are continuing work from a previous conversation thread. Below is a summary of the previous conversation thread:\nFull conversation history saved at /fixture/cli/summaries/{name}.\nSummary:\nSynthetic summary"
    );
    let node = json!({"message_id":"summary","role":"system","content":summary,"metadata":{"telemetry":{"source":"compaction"}}});
    db.execute("INSERT INTO message_nodes(session_id,node_id,chat_message,created_at) VALUES('session',0,?1,1700000000)",[node.to_string()]).unwrap();
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    archive.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
    fs::write(&history, "Updated synthetic history").unwrap();
    let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = attempts.clone();
    let history = history.canonicalize().unwrap();
    let options = BackupOptions {
        after_inspection: Some(Arc::new(move |path| {
            assert_eq!(path, history);
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            fs::OpenOptions::new().append(true).open(path).unwrap().write_all(b"\n").unwrap();
        })),
        ..Default::default()
    };
    let report = archive.backup(&[source], &options).unwrap();
    assert_eq!(attempts.load(std::sync::atomic::Ordering::Relaxed), 2);
    assert_stored_deferrals(&archive, &report);
    assert_eq!(report.status, "complete");
    let outcome = report.capture_outcome.unwrap();
    assert_eq!(outcome.deferred_count, 1);
    let item = &outcome.deferred[0];
    assert_eq!(item.subject, "attachment");
    assert!(item.path.is_none());
    assert!(item.earlier_copy_kept);
}

#[test]
fn deferring_a_rewrite_discards_the_previous_native_file_facts() {
    let temp = tempfile::tempdir().unwrap();
    let root = SourceRoot { harness: crate::Harness::Pi, root: temp.path().join("pi") };
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let dir = root.root.join("sessions");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("changing.jsonl");
    fs::write(&file, b"{\"type\":\"session\",\"version\":3,\"id\":\"changing\"}\n").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2100));
    archive.backup(std::slice::from_ref(&root), &Default::default()).unwrap();
    let facts = || {
        archive
            .store
            .read(vault_store::Db::AgentHistoryEvidence, |s| {
                s.query_one("SELECT count(*) FROM ah_file_facts", (), |r| Ok(r.get::<i64>(0)?))
            })
            .unwrap()
    };
    assert_eq!(facts(), 1);
    let append = |path: &std::path::Path| {
        fs::OpenOptions::new().append(true).open(path).unwrap().write_all(b"\n").unwrap();
    };
    append(&file);
    let options = BackupOptions { after_inspection: Some(Arc::new(append)), ..Default::default() };
    let report = archive.backup(&[root], &options).unwrap();
    assert_eq!(report.capture_outcome.unwrap().deferred.len(), 1);
    assert_eq!(facts(), 0);
}
