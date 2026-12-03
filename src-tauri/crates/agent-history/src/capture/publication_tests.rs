//! Readers see independent families while a sibling family still awaits its parent.
use super::*;
use crate::Harness;
use serde_json::json;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    sync::Mutex,
};
use vault_store::Db;

#[test]
fn settled_families_are_listed_while_capture_continues() {
    for encrypted in [false, true] {
        for interrupt in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let archive_root = dir.path().join("archive");
            let archive = Arc::new(
                if encrypted {
                    Archive::create_with_params(
                        &archive_root,
                        b"fixture",
                        vault_crypto::KdfParams { memory_kib: 32, iterations: 1, lanes: 1 },
                    )
                } else {
                    Archive::create_unencrypted(&archive_root)
                }
                .unwrap(),
            );
            // Visit the children first. The three main conversations share one
            // root; their order inside that root is intentionally unspecified.
            let files = [
                ("family/subagents/agent-one.jsonl", "family", Some("one")),
                ("absent/subagents/agent-lost.jsonl", "absent", Some("lost")),
                ("standalone.jsonl", "standalone", None),
                ("family.jsonl", "family", None),
                ("last.jsonl", "last", None),
            ];
            let roots: Vec<_> = ["children", "families"]
                .into_iter()
                .map(|name| SourceRoot {
                    harness: Harness::ClaudeCode,
                    root: dir.path().join(name),
                })
                .collect();
            let mut titles = HashMap::new();
            for (i, (path, session, agent)) in files.iter().enumerate() {
                let source = &roots[usize::from(agent.is_none())];
                let root = &source.root;
                let file = root.join("projects/project").join(path);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                let mut row = json!({"type":"user","uuid":format!("id-{i}"),"sessionId":session,"message":{"role":"user","content":session}});
                if let Some(id) = agent {
                    row["agentId"] = json!(id);
                    row["isSidechain"] = json!(true);
                }
                fs::write(&file, format!("{row}\n")).unwrap();
                let file = Artifact {
                    path: file.clone(),
                    relative_path: format!("projects/project/{path}"),
                    kind: ArtifactKind::Transcript,
                    current: true,
                    generation: None,
                    project_hint: None,
                };
                if agent.is_none() {
                    titles.insert(source_identity(source, &file).unwrap(), session.to_string());
                }
            }
            let cancel = CancelToken::new();
            let reader = archive.clone();
            let stop = cancel.clone();
            let seen = Mutex::new(BTreeSet::new());
            let options = BackupOptions {
                cancel,
                read_git: false,
                progress: Some(Arc::new(move |event| {
                    if event.phase == "projection_published"
                        && let Some(title) = titles.get(&event.source_id)
                    {
                        seen.lock().unwrap().insert(title.clone());
                    }
                    if event.phase != "file_found" {
                        return;
                    }
                    let expected = seen.lock().unwrap();
                    // Hold the next file at admission: the timer must still publish the
                    // settled prefix while the producer is occupied with that file.
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
                    let page = loop {
                        let page = reader.chat_list(&Default::default()).unwrap();
                        if page["items"].as_array().unwrap().len() >= expected.len()
                            || std::time::Instant::now() >= deadline
                        {
                            break page;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    };
                    let visible = page["items"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|r| r["title"].as_str().unwrap().to_owned())
                        .collect::<BTreeSet<_>>();
                    assert_eq!(visible, *expected, "{page}");
                    let counts = reader.chat_counts(&Default::default()).unwrap();
                    assert_eq!(counts["savedChildren"], usize::from(expected.contains("family")));
                    if interrupt && expected.len() == 2 {
                        stop.cancel();
                    }
                })),
                ..Default::default()
            };
            let result = archive.backup(&roots, &options);
            if interrupt {
                assert!(matches!(result, Err(Error::Cancelled)));
            } else {
                result.unwrap();
            }
            let counts = archive.chat_counts(&Default::default()).unwrap();
            assert_eq!(counts["savedRoots"], if interrupt { 2 } else { 3 });
            assert_eq!(counts["savedChildren"], 2);
            // Every intermediate replacement would have enqueued a retired head,
            // even if its rows were already collected.
            let (heads,retired)=archive.store.read(Db::AgentHistoryReadModel,|s|s.query_one(
              "SELECT (SELECT count(*) FROM ah_reader_head),coalesce((SELECT seq FROM sqlite_sequence WHERE name='ah_reader_retired'),0)",(),
              |r|Ok((r.get::<i64>(0)?,r.get::<i64>(1)?)))).unwrap();
            assert_eq!((heads, retired), (if interrupt { 4 } else { 5 }, 0));
            assert!(
                archive.store.read(Db::AgentHistoryReadModel, |s| s.page_counts()).unwrap().1 <= 2
            );
        }
    }
}

#[test]
fn two_new_pi_files_with_different_names_publish_a_single_membership() {
    let temp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let source = SourceRoot { harness: Harness::Pi, root: temp.path().join("pi") };
    let folder = source.root.join("sessions");
    fs::create_dir_all(&folder).unwrap();
    for name in ["local", "copied"] {
        fs::write(
            folder.join(format!("{name}.jsonl")),
            b"{\"type\":\"session\",\"version\":3,\"id\":\"shared-header\"}\n",
        )
        .unwrap();
    }
    archive.backup(&[source], &Default::default()).unwrap();
    let sessions = archive.list_sessions(&Default::default()).unwrap().items;
    assert_eq!(sessions.len(), 1);
    let head = archive.reader_header(&sessions[0].id).unwrap();
    assert_eq!(archive.reader_sources(&head, None, 10).unwrap().len(), 2);
    let clock = archive.chat_view_token().unwrap();
    assert_eq!(clock.split_once(':').unwrap().0, "1");
}

#[cfg(unix)]
#[test]
fn missing_transcript_is_independent_of_unreadable_siblings() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("claude");
    let source = SourceRoot { harness: Harness::ClaudeCode, root: root.clone() };
    let archive = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    for project in ["linked", "denied", "removed"] {
        let project_dir = root.join("projects").join(project);
        fs::create_dir_all(&project_dir).unwrap();
        let row = json!({"sessionId":project,"type":"user","uuid":"turn","message":{"role":"user","content":project}});
        fs::write(project_dir.join(format!("{project}.jsonl")), format!("{row}\n")).unwrap();
    }
    let settings = BackupOptions { read_git: false, ..Default::default() };
    let backup = || archive.backup(std::slice::from_ref(&source), &settings).unwrap();
    backup();
    symlink(dir.path().join("unselected"), root.join("projects/linked/link")).unwrap();
    let locked = root.join("projects/denied");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    fs::remove_file(root.join("projects/removed/removed.jsonl")).unwrap();
    let report = backup();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    for code in ["symlink_skipped", "source_unavailable"] {
        assert!(report.issues.iter().any(|d| d.code == code), "{:?}", report.issues);
    }
    let absent = || {
        archive.store.read(Db::AgentHistoryEvidence,|s|s.query(
        "SELECT relative_path FROM ah_sources WHERE kind='transcript' AND missing_since IS NOT NULL ORDER BY id",
        (),|r|Ok(r.get::<String>(0)?))).unwrap()
    };
    assert_eq!(absent(), ["projects/removed/removed.jsonl"]);
    let pinned = directory_identity(&directory_handle(&root).unwrap()).unwrap();
    fs::rename(&root, dir.path().join("old")).unwrap();
    fs::create_dir(&root).unwrap();
    let reviewed =
        BackupOptions { approved_directories: Some([(root, pinned)].into()), ..settings };
    let replaced = archive.backup(&[source], &reviewed).unwrap();
    assert!(replaced.issues.iter().any(|d| d.code == "root_changed"));
    assert_eq!(absent(), ["projects/removed/removed.jsonl"]);
}
