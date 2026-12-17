//! A persistent derived-row fault in one transcript must leave its peers usable.
use super::*;
use std::fs;

#[test]
fn a_rejected_chat_summary_does_not_roll_back_healthy_conversations() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("archive");
    drop(Archive::create_unencrypted(&path).unwrap());
    let db = rusqlite::Connection::open(path.join("derived/agent-history-read-model.db")).unwrap();
    db.execute_batch("CREATE TRIGGER reject_summary BEFORE INSERT ON ah_chat_summary WHEN NEW.title='blocked' BEGIN SELECT RAISE(ABORT,'rejected summary'); END;").unwrap();
    drop(db);
    let a = Archive::open(&path, b"").unwrap();
    let root = SourceRoot { harness: crate::Harness::ClaudeCode, root: tmp.path().join("claude") };
    let project = root.root.join("projects/test");
    fs::create_dir_all(&project).unwrap();
    for id in ["one", "two", "three", "blocked", "four", "five", "six", "seven"] {
        let row = serde_json::json!({"type":"user","sessionId":id,"uuid":id,"message":{"role":"user","content":id}});
        fs::write(project.join(format!("{id}.jsonl")), format!("{row}\n")).unwrap();
    }
    for _ in 0..2 {
        let result = a.backup(std::slice::from_ref(&root), &BackupOptions::default());
        let list = a.chat_list(&Default::default()).unwrap();
        assert_eq!(list["items"].as_array().unwrap().len(), 7, "{result:?}");
        for row in list["items"].as_array().unwrap() {
            assert_ne!(row["title"], "blocked");
            a.reader_header(row["id"].as_str().unwrap()).unwrap();
        }
        assert_eq!(result.unwrap().status, "complete");
    }
}

#[test]
fn a_rejected_source_switch_never_creates_an_evidence_membership() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("archive");
    drop(Archive::create_unencrypted(&path).unwrap());
    let db = rusqlite::Connection::open(path.join("derived/agent-history-read-model.db")).unwrap();
    db.execute_batch("CREATE TRIGGER reject_switch BEFORE INSERT ON ah_sessions WHEN NEW.native_id='unpublished' BEGIN SELECT RAISE(ABORT,'rejected source switch'); END;").unwrap();
    drop(db);
    let archive = Archive::open(&path, b"").unwrap();
    let root = SourceRoot { harness: crate::Harness::ClaudeCode, root: tmp.path().join("claude") };
    let folder = root.root.join("projects/test");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("unpublished.jsonl");
    let row = serde_json::json!({"type":"user","sessionId":"unpublished","uuid":"msg",
        "message":{"role":"user","content":"source switch must precede membership"}});
    let expected = format!("{row}\n");
    fs::write(file, &expected).unwrap();
    let result = archive.backup(&[root], &BackupOptions::default());
    assert!(result.is_err(), "{result:?}");
    let revision = archive
        .store
        .read(vault_store::Db::AgentHistoryEvidence, |tx| {
            tx.query_one(
                "SELECT latest_revision_id FROM ah_sources WHERE kind='transcript'",
                (),
                |r| Ok(r.get::<i64>(0)?),
            )
        })
        .unwrap();
    let mut raw = String::new();
    std::io::Read::read_to_string(&mut archive.raw_reader(revision).unwrap(), &mut raw).unwrap();
    assert_eq!(raw, expected, "{result:?}");

    let memberships =
        archive
            .store
            .read(vault_store::Db::AgentHistoryEvidence, |s| {
                s.query_one("SELECT count(*) FROM ah_source_conversations", (), |r| {
                    Ok(r.get::<i64>(0)?)
                })
            })
            .unwrap();
    assert_eq!(memberships, 0);
}

#[test]
fn stopping_after_a_large_lane_read_discards_its_private_rows() {
    stop_with_private_revision(false);
}

#[test]
fn cleanup_error_preserves_stop_and_reopen_finishes_cleanup() {
    stop_with_private_revision(true);
}

fn stop_with_private_revision(reject_cleanup: bool) {
    use std::io::Write;
    let tmp = tempfile::tempdir().unwrap();
    let root = SourceRoot { harness: crate::Harness::Codex, root: tmp.path().join("codex") };
    let folder = root.root.join("sessions/2026/11/01");
    fs::create_dir_all(&folder).unwrap();
    let id = "12345678-1234-4234-8234-123456789abc";
    let mut file =
        fs::File::create(folder.join(format!("rollout-2026-11-01T00-00-00-{id}.jsonl.zst")))
            .unwrap();
    let header = serde_json::json!({"type":"session_meta","payload":{"id":id,"cwd":"/project"}});
    zstd::stream::copy_encode(format!("{header}\n").as_bytes(), &mut file, 1).unwrap();
    // A skippable zstd frame is valid native evidence and needs no giant decoded fixture.
    let size = 40 * 1024 * 1024_u32;
    file.write_all(&0x184D2A50_u32.to_le_bytes()).unwrap();
    file.write_all(&size.to_le_bytes()).unwrap();
    std::io::copy(&mut std::io::Read::take(std::io::repeat(0), u64::from(size)), &mut file)
        .unwrap();
    drop(file);
    let a = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let cancel = CancelToken::new();
    let stop = cancel.clone();
    let options = BackupOptions {
        cancel,
        after_inspection: Some(Arc::new(move |_| stop.cancel())),
        ..Default::default()
    };
    let inject = |sql: &str| {
        rusqlite::Connection::open(tmp.path().join("archive/archive/agent-history.db"))
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    };
    let a = if reject_cleanup {
        drop(a);
        inject(
            "CREATE TRIGGER fail_cleanup BEFORE DELETE ON ah_sources BEGIN SELECT RAISE(ABORT,'cleanup failed'); END;",
        );
        Archive::open(&tmp.path().join("archive"), b"").unwrap()
    } else {
        a
    };
    assert!(matches!(a.backup(&[root], &options), Err(Error::Cancelled)));
    if reject_cleanup {
        let run = a.backup_run(1).unwrap();
        assert_eq!(run.status, "interrupted");
        assert!(
            run.report.unwrap()["issues"]
                .as_array()
                .unwrap()
                .iter()
                .any(|issue| issue["code"] == "private_source_cleanup_deferred")
        );
    }
    let a = if reject_cleanup {
        drop(a);
        inject("DROP TRIGGER fail_cleanup");
        Archive::open(&tmp.path().join("archive"), b"").unwrap()
    } else {
        a
    };
    let rows = a
        .store
        .read(vault_store::Db::AgentHistoryEvidence, |tx| {
            tx.query_one(
        "SELECT (SELECT count(*) FROM ah_sources s WHERE s.latest_revision_id IS NULL AND NOT EXISTS
                (SELECT 1 FROM ah_source_observations o WHERE o.source_id=s.id)),
            (SELECT count(*) FROM ah_revisions WHERE state IN ('staged','sealing'))",
        (), |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
    )
        })
        .unwrap();
    assert_eq!(rows, (0, 0), "a discarded lane left a private owner or revision");
}

#[test]
fn stopped_children_keep_their_turns_through_collection_and_reopen() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use vault_store::Db;

    const CHILDREN: usize = 48;
    const TURNS: usize = 72;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("archive");
    let archive = Arc::new(Archive::create_unencrypted(&path).unwrap());
    let roots = ["children", "parent"].map(|name| SourceRoot {
        harness: crate::Harness::ClaudeCode,
        root: tmp.path().join(name),
    });
    let project = roots[0].root.join("projects/test/family/subagents");
    fs::create_dir_all(&project).unwrap();
    for n in 0..CHILDREN {
        let mut body = String::new();
        for turn in 0..TURNS {
            for role in ["user", "assistant"] {
                let mut row = serde_json::json!({"sessionId":"family","agentId":format!("child-{n}"),
                    "isSidechain":true,"type":role,"uuid":format!("{n}-{turn}-{role}"),
                    "timestamp":"2026-11-11T12:00:00Z",
                    "message":{"role":role,"content":format!("Child {n}, turn {turn}, {role}")}});
                if role == "assistant" {
                    row["message"]["content"] = serde_json::json!([{
                        "type":"tool_use","id":format!("call-{n}-{turn}"),"name":"Bash",
                        "input":{"command":"echo test"}
                    }]);
                }
                body.push_str(&row.to_string());
                body.push('\n');
            }
        }
        fs::write(project.join(format!("agent-child-{n}.jsonl")), body).unwrap();
    }
    let parent = roots[1].root.join("projects/test");
    fs::create_dir_all(&parent).unwrap();
    fs::write(parent.join("family.jsonl"), b"{\"type\":\"user\",\"sessionId\":\"family\",\"uuid\":\"parent\",\"message\":{\"role\":\"user\",\"content\":\"parent\"}}\n").unwrap();
    let cancel = CancelToken::new();
    let stop = cancel.clone();
    let seen = AtomicUsize::new(0);
    let collector = archive.clone();
    let progress = Arc::new(move |p: BackupProgress| {
        if p.phase == "file_found" && seen.fetch_add(1, Ordering::Relaxed) == CHILDREN {
            // A live collector must not erase even one row of a private summary.
            let private = collector
                .store
                .read(Db::AgentHistoryReadModel, |s| {
                    s.query_one("SELECT count(*) FROM ah_reader_retired", (), |r| {
                        Ok(r.get::<i64>(0)?)
                    })
                })
                .unwrap();
            assert_eq!(private, 0, "deferred summaries must stay in memory");
            assert_eq!(collector.prune_reader_pages(1).unwrap(), 0);
            stop.cancel();
        }
    });
    let status = archive
        .backup(&roots, &BackupOptions { cancel, progress: Some(progress), ..Default::default() });
    assert!(matches!(status, Err(Error::Cancelled)));
    let check = |a: &Archive| {
        let (heads, turns, calls, retired) = a.store.read(Db::AgentHistoryReadModel, |s| s.query_one(
            "SELECT (SELECT count(*) FROM ah_reader_head),
                (SELECT count(*) FROM ah_reader_head h JOIN ah_reader_pub pv ON pv.publication=h.publication
                    JOIN ah_chat_turn t ON t.chain=pv.chain AND t.born<=pv.version AND (t.died IS NULL OR t.died>pv.version)),
                (SELECT count(*) FROM ah_reader_head h JOIN ah_reader_pub pv ON pv.publication=h.publication
                    JOIN ah_chat_call c ON c.chain=pv.chain AND c.born<=pv.version AND (c.died IS NULL OR c.died>pv.version)),
                (SELECT count(*) FROM ah_reader_retired r JOIN ah_reader_head h ON h.publication=r.publication)",
            (), |r| Ok((r.get::<i64>(0)?,r.get::<i64>(1)?,r.get::<i64>(2)?,r.get::<i64>(3)?)))).unwrap();
        assert_eq!(
            (heads, turns, calls, retired),
            (CHILDREN as i64, CHILDREN as i64, (CHILDREN * TURNS) as i64, 0)
        );
    };
    check(&archive);
    archive.collect_reader_garbage(&CancelToken::new()).unwrap();
    check(&archive);
    drop(archive);
    check(&Archive::open(&path, b"").unwrap());
}

#[test]
fn open_removes_interrupted_private_source_reservations() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive");
    let archive = Archive::create_unencrypted(&path).unwrap();
    let root = SourceRoot { harness: crate::Harness::Codex, root: dir.path().join("codex") };
    let artifact = Artifact {
        path: root.root.join("gone"),
        relative_path: "gone".into(),
        kind: ArtifactKind::Attachment,
        generation: None,
        current: true,
        project_hint: None,
    };
    archive.reserve_staging_source("reserved", &root, &artifact).unwrap();
    drop(archive);
    let reopened = Archive::open(&path, b"").unwrap();
    assert!(reopened.list_sources(&Default::default()).unwrap().items.is_empty());
}

#[test]
fn root_clock_follows_the_last_file() {
    let temp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let source =
        SourceRoot { harness: crate::Harness::ClaudeCode, root: temp.path().join("claude") };
    let project = source.root.join("projects/test");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("clock.jsonl"), b"{\"type\":\"user\",\"sessionId\":\"clock\",\"message\":{\"role\":\"user\",\"content\":\"clock\"}}\n").unwrap();
    let boundary = Arc::new(std::sync::atomic::AtomicI64::new(i64::MAX));
    let observed = boundary.clone();
    let options = BackupOptions {
        progress: Some(Arc::new(move |p| {
            if p.phase == "raw_committed" {
                std::thread::sleep(std::time::Duration::from_millis(10));
                observed.store(
                    chrono::Utc::now().timestamp_millis(),
                    std::sync::atomic::Ordering::SeqCst,
                );
            }
        })),
        ..Default::default()
    };
    archive.backup(&[source], &options).unwrap();
    let listed = archive
        .store
        .read(vault_store::Db::AgentHistoryEvidence, |s| {
            s.query_one("SELECT listed_at FROM ah_root_state", (), |r| Ok(r.get::<i64>(0)?))
        })
        .unwrap();
    assert!(listed >= boundary.load(std::sync::atomic::Ordering::SeqCst));
}

#[cfg(unix)]
#[test]
fn linked_root_notes_match_the_source_card() {
    let temp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let target = temp.path().join("dotfiles/claude");
    let project = target.join("projects/test");
    fs::create_dir_all(&project).unwrap();
    let source =
        SourceRoot { harness: crate::Harness::ClaudeCode, root: temp.path().join("claude") };
    std::os::unix::fs::symlink(&target, &source.root).unwrap();
    fs::write(project.join("note.jsonl"), b"{\"type\":\"user\",\"sessionId\":\"note\",\"message\":{\"role\":\"user\",\"content\":\"hello\"}}\n{\"type\":\"unknown-record\"}\n").unwrap();
    let rejected = archive.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
    let warning = rejected
        .issues
        .iter()
        .position(|d| d.code == "root_unreadable")
        .expect("linked root warning");
    assert_eq!(rejected.warning_sources[&warning].root_id, root_identity(&source).unwrap());
    assert_eq!(rejected.captured, 0);
    let alias = temp.path().join("alias");
    std::os::unix::fs::symlink(target.parent().unwrap(), &alias).unwrap();
    let source = SourceRoot { root: alias.join("claude"), ..source };
    let root_id = root_identity(&source).unwrap();
    for _ in 0..2 {
        let roots = std::slice::from_ref(&source);
        let report = archive
            .execute_run(
                archive.start_backup_run().unwrap(),
                roots,
                roots,
                &Default::default(),
                vec![],
            )
            .unwrap();
        let run = report.run_id;
        let notes = archive.store.read(vault_store::Db::AgentHistoryEvidence, move |tx| tx.query(
            "SELECT n.root_id FROM ah_capture_notes n JOIN ah_run_notes r ON r.note_id=n.id WHERE r.run_id=?1 AND r.path='projects/test/note.jsonl' AND n.code='record-unrecognized'", [run], |r| Ok(r.get::<String>(0)?)
        )).unwrap();
        assert_eq!(notes.as_slice(), std::slice::from_ref(&root_id), "{:?}", report.issues);
    }
}
