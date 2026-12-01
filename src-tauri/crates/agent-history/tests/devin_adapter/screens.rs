//! Compare the enable preview, the durable run outcome, and the paths shown by the reader.
use super::*;
use agent_history::capture::{BackupReport, inventory_root, root_identity};

fn assert_partial(
    archive: &Archive,
    root: &SourceRoot,
    run: &BackupReport,
    code: &str,
    path: &str,
) {
    let saved = archive.backup_run(run.run_id).unwrap();
    assert_eq!(saved.status, "partial");
    let report = saved.report.unwrap();
    let outcome = &report["captureOutcome"];
    assert_eq!(outcome["warningCount"], 1);
    assert_eq!(outcome["noteCount"], 0);
    let warnings = outcome["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0]["code"], code);
    assert_eq!(warnings[0]["path"], path);
    assert_eq!(warnings[0]["tool"], "devin");
    let id = root_identity(root).unwrap();
    assert_eq!(warnings[0]["rootId"], id);
    let evidence = Connection::open_with_flags(
        vault_layout::path(archive.root(), vault_layout::ArtifactId::AgentHistoryEvidence),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let state: String = evidence
        .query_row(
            "SELECT state FROM ah_run_roots WHERE run_id=?1 AND root_id=?2",
            params![run.run_id, id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(state, "unreadable");
}

#[test]
fn an_unsupported_database_is_excluded_in_preview_and_keeps_its_previous_revisions() {
    let dir = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: dir.path().join("cli") };
    let writer = store(&root.root);
    let archive = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    let save = || archive.backup(std::slice::from_ref(&root), &options()).unwrap();
    save();
    let before = archive.list_sessions(&Default::default()).unwrap().items;
    for (sql, reason) in [
        ("PRAGMA journal_mode=DELETE", "rollback-journal"),
        (
            "PRAGMA journal_mode=WAL; DROP TABLE message_nodes; CREATE TABLE messages(session_id TEXT)",
            "linear-messages",
        ),
        ("DROP TABLE messages", "unknown-schema"),
    ] {
        writer.execute_batch(sql).unwrap();
        let preview = inventory_root(&root, &Default::default(), |_| {}).unwrap();
        let expected = match reason {
            "rollback-journal" => "devin-unsupported-rollback-journal",
            "linear-messages" => "devin-unsupported-linear-messages",
            _ => "unsupported-format",
        };
        assert_eq!(preview.reason, Some(expected), "{reason}");
        assert_eq!((preview.counts.files, preview.counts.source_bytes), (0, 0));
        let run = save();
        assert_eq!(run.captured, 0);
        assert_partial(
            &archive,
            &root,
            &run,
            &format!("devin-unsupported-{reason}"),
            "sessions.db",
        );
        for chat in &before {
            assert_eq!(archive.session(&chat.id).unwrap().revision_id, chat.revision_id);
        }
    }
    drop(writer);
    fs::write(root.root.join("sessions.db"), b"synthetic unrecognized database header").unwrap();
    assert_eq!(
        inventory_root(&root, &Default::default(), |_| {}).unwrap().reason,
        Some("unsupported-format")
    );
    assert_partial(&archive, &root, &save(), "devin-unsupported-unknown-schema", "sessions.db");
}

#[test]
fn a_folder_store_warns_under_its_directory_and_a_readable_database_still_counts() {
    let dir = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: dir.path().join("cli") };
    fs::create_dir_all(root.root.join("sessions")).unwrap();
    let archive = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    let capture = |files, members| {
        let preview = inventory_root(&root, &Default::default(), |_| {}).unwrap();
        assert_eq!(preview.reason, Some("devin-unsupported-folder-store"));
        assert_eq!(preview.counts.files, files);
        let run = archive.backup(std::slice::from_ref(&root), &options()).unwrap();
        assert_eq!(run.captured, members);
        assert_partial(&archive, &root, &run, "devin-unsupported-folder-store", "sessions");
    };
    capture(0, 0);
    let writer = store(&root.root);
    capture(1, 2);
    writer.execute_batch("DROP TABLE session_window_tools").unwrap();
    let mixed =
        serde_json::to_value(inventory_root(&root, &Default::default(), |_| {}).unwrap()).unwrap();
    assert_eq!(mixed["reason"], "unsupported-format");
    assert_eq!(mixed["additionalReasons"], json!(["devin-unsupported-folder-store"]));
    let run = archive.backup(std::slice::from_ref(&root), &options()).unwrap();
    assert_eq!(run.status, "partial");
    let outcome = run.capture_outcome.unwrap();
    let subjects: std::collections::BTreeSet<_> = outcome
        .warnings
        .iter()
        .map(|w| (w.diagnostic.code.as_str(), w.diagnostic.path.as_deref()))
        .collect();
    assert_eq!(
        subjects,
        [
            ("devin-unsupported-folder-store", Some("sessions")),
            ("devin-unsupported-unknown-schema", Some("sessions.db")),
        ]
        .into_iter()
        .collect()
    );
}

#[test]
fn an_unreadable_member_id_warns_under_the_database_and_its_siblings_are_saved() {
    let dir = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: dir.path().join("cli") };
    let writer = store(&root.root);
    let archive = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    for invalid in ["NULL", "X'0102'", "CAST(X'80' AS TEXT)"] {
        writer.execute_batch(&format!("INSERT INTO sessions(id,working_directory,backend_type,model,agent_mode,created_at,last_activity_at)
            VALUES({invalid},'/fixture','test','test','test',1,1)")).unwrap();
        let preview = inventory_root(&root, &Default::default(), |_| {}).unwrap();
        assert_eq!(preview.reason, Some("devin-invalid-session-id"));
        assert_eq!(preview.counts.files, 1);
        let run = archive.backup(std::slice::from_ref(&root), &options()).unwrap();
        assert_partial(&archive, &root, &run, "invalid_session_id", "sessions.db");
        assert_eq!(archive.list_sessions(&Default::default()).unwrap().items.len(), 2);
        writer.execute("DELETE FROM sessions WHERE created_at=1", []).unwrap();
    }
}

#[test]
fn info_and_branch_source_paths_reveal_each_physical_store() {
    let dir = tempdir().unwrap();
    let roots = ["first#copy", "second"].map(|name| SourceRoot {
        harness: Harness::Devin,
        root: dir.path().join(name).join("cli"),
    });
    let archive = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    for root in &roots {
        drop(store(&root.root));
        let preview = inventory_root(root, &Default::default(), |_| {}).unwrap();
        assert_eq!((preview.reason, preview.counts.files), (None, 1));
    }
    archive.backup(&roots, &options()).unwrap();
    let chat = &archive.list_sessions(&Default::default()).unwrap().items[0];
    let info = archive.chat_info(&chat.id).unwrap();
    let branches = archive
        .chat_branches(&serde_json::from_value(json!({"id":chat.id})).unwrap(), &Default::default())
        .unwrap();
    let mut files = std::collections::BTreeSet::new();
    for member in branches["sources"].as_array().unwrap() {
        let file = Path::new(member["path"].as_str().unwrap());
        assert!(file.is_file(), "a reader source must reveal a real file");
        if member["current"] == true {
            assert_eq!(member["path"], info["sourcePath"]);
        }
        files.insert(file.canonicalize().unwrap());
    }
    assert_eq!(
        files,
        roots
            .map(|root| root.root.join("sessions.db").canonicalize().unwrap())
            .into_iter()
            .collect()
    );
}
