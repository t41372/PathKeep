//! A physical backup must keep divergent evidence while publishing one cascade. The reader must
//! survive removal of the native roots, including a first-ever encrypted body and its recording.
use agent_history::{
    Archive, Harness, SourceRoot,
    capture::BackupOptions,
    chats::ConversationExport,
    query::{EventQuery, SessionQuery, SourceQuery},
};
use rusqlite::Connection;
use std::{fs, path::Path};
use tempfile::tempdir;

const MAIN: &str = "10000000-0000-4000-8000-000000000001";
const CHILD: &str = "10000000-0000-4000-8000-000000000002";
const LEGACY: &str = "10000000-0000-4000-8000-000000000003";
const SCHEMA: &str = include_str!("fixtures/antigravity/body.sql");

fn write(root: &Path, relative: &str, data: &[u8]) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn body(root: &Path, id: &str, sql: &str) -> Connection {
    fs::create_dir_all(root.join("conversations")).unwrap();
    let db = Connection::open(root.join(format!("conversations/{id}.db"))).unwrap();
    db.execute_batch(SCHEMA).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;").unwrap();
    db.execute_batch(sql).unwrap();
    db
}

#[test]
fn retained_steps_survive_native_deletion_and_win_over_migration_copies() {
    let tmp = tempdir().unwrap();
    let cli = tmp.path().join("antigravity-cli");
    let backup = tmp.path().join("antigravity-backup");
    let open_writer = body(&cli, MAIN, include_str!("fixtures/antigravity/coordinator.sql"));
    body(&cli, CHILD, include_str!("fixtures/antigravity/worker.sql"));
    Connection::open(cli.join("conversation_summaries.db"))
        .unwrap()
        .execute_batch(include_str!("fixtures/antigravity/catalogue.sql"))
        .unwrap();
    write(&cli, &format!("annotations/{MAIN}.pbtxt"), b"title: \"Orchard atlas\"\n");
    write(&cli, &format!("brain/{MAIN}/map.png"), b"synthetic picture");
    write(
        &cli,
        &format!("brain/{MAIN}/.system_generated/logs/transcript.jsonl"),
        br#"{"step_index":9,"content":"obsolete mirror-only step"}"#,
    );
    write(&cli, "implicit/excluded.pb", b"excluded");
    write(&cli, "history.jsonl", b"excluded");
    write(&backup, &format!("conversations/{MAIN}.pb"), b"synthetic opaque body");
    write(&backup, &format!("conversations/{LEGACY}.pb"), b"another synthetic opaque body");
    write(
        &backup,
        &format!("browser_recordings/{LEGACY}/1000000000000000000.jpg"),
        b"synthetic recording frame",
    );
    let roots = [cli.clone(), backup.clone()]
        .map(|root| SourceRoot { harness: Harness::Antigravity, root });
    let archive_dir = tmp.path().join("archive");
    drop(Archive::create_unencrypted(&archive_dir).unwrap());
    let model = vault_layout::path(&archive_dir, vault_layout::ArtifactId::AgentHistoryReadModel);
    let empty_model = fs::read(&model).unwrap();
    let archive = Archive::open(&archive_dir, b"").unwrap();
    let options = BackupOptions { read_git: false, ..Default::default() };
    archive.backup(&roots, &options).unwrap();
    drop(open_writer);
    fs::remove_dir_all(cli).unwrap();
    fs::remove_dir_all(backup).unwrap();
    let sessions = archive.list_sessions(&SessionQuery::default()).unwrap().items;
    assert_eq!(sessions.len(), 3);
    let main = sessions.iter().find(|s| s.native_id == MAIN).unwrap();
    let child = sessions.iter().find(|s| s.native_id == CHILD).unwrap();
    let legacy = sessions.iter().find(|s| s.native_id == LEGACY).unwrap();
    assert_eq!(main.sources.len(), 2);
    assert_eq!(main.origin, "cli");
    assert_eq!(main.project_path.as_deref(), Some("/synthetic/orchard"));
    assert_eq!(main.title.as_deref(), Some("Orchard atlas"));
    assert_eq!(child.parent_id.as_ref(), Some(&main.id));
    assert!(main.forked_from_id.is_none());
    assert!(!legacy.complete);
    assert_eq!(
        archive.reader_header(&legacy.id).unwrap().coverage_reason.as_deref(),
        Some("tool_encrypted_body")
    );
    assert_eq!(legacy.title.as_deref(), Some("Previous survey"));
    assert_eq!(legacy.updated_at, Some(1_767_312_000_000));
    let info = archive.chat_info(&legacy.id).unwrap();
    assert_eq!(info["unreadableReason"], "tool_encrypted_body");
    assert_eq!(info["reportedStepCount"], 12);
    assert!(info["resumeCommand"].is_null());
    let info = archive.chat_info(&main.id).unwrap();
    assert!(info["resumeCommand"].is_null(), "a cascade does not record a verified CLI release");
    assert_eq!(info["additionalProjectPaths"], serde_json::json!(["/synthetic/maps"]));
    archive.reparse_source(&main.source_id, &options).unwrap();
    let steps = archive.events(&EventQuery::new(&main.id)).unwrap().items;
    assert_eq!(steps.len(), 5);
    assert_eq!(steps[0].timestamp, Some(1_767_225_600_123));
    assert_eq!(steps[0].text, "Map the orchard.");
    assert_eq!(steps[1].role.as_deref(), Some("assistant"));
    assert_eq!(steps[4].kind, "CHECKPOINT");
    let header = archive.reader_header(&main.id).unwrap();
    let link = serde_json::json!({"id":main.id,"publication":header.publication,"view":"visible"});
    let rows =
        archive.chat_window(&serde_json::from_value(link).unwrap(), &Default::default()).unwrap();
    assert!(
        rows["rows"].as_array().unwrap().iter().any(|row| row.to_string().contains("call-map"))
    );
    let user = &rows["rows"].as_array().unwrap().iter().find(|row| row["ordinal"] == 0).unwrap();
    let chip = &user["attachments"][0];
    assert_eq!(chip["availability"], "retained");
    let request=serde_json::from_value(serde_json::json!({"id":main.id,"publication":header.publication,
        "sourceId":chip["sourceId"],"ordinal":chip["ordinal"],"key":chip["key"],"offset":0,"limit":128})).unwrap();
    assert_eq!(
        archive.chat_attachment(&request, &Default::default()).unwrap()["bytes"],
        serde_json::json!(b"synthetic picture")
    );
    let child_window =
        serde_json::from_value(serde_json::json!({"id":child.id,"view":"visible"})).unwrap();
    assert_eq!(
        archive.chat_window(&child_window, &Default::default()).unwrap()["rows"][0]["sender"],
        "program"
    );
    let inventory = archive.list_sources(&SourceQuery::default()).unwrap().items;
    assert!(inventory.iter().any(|s| s.relative_path.ends_with("transcript.jsonl")));
    assert!(!inventory.iter().any(|s| s.relative_path.starts_with("implicit/") || s.relative_path == "history.jsonl"));
    let query: ConversationExport =
        serde_json::from_value(serde_json::json!({"id":legacy.id,"format":"originals"})).unwrap();
    let mut original = vec![];
    archive.export_conversation(&query, &mut original, false, false).unwrap();
    let mut entries = tar::Archive::new(original.as_slice());
    assert!(
        entries.entries().unwrap().any(|e| e
            .unwrap()
            .path()
            .unwrap()
            .ends_with("1000000000000000000.jpg"))
    );
    let main_id = main.id.clone();
    let legacy_id = legacy.id.clone();
    drop(archive);
    fs::write(model, empty_model).unwrap();
    let rebuilt = Archive::open(&archive_dir, b"").unwrap();
    rebuilt.rebuild_from_retained_evidence(&options).unwrap();
    let rebuilt_steps = rebuilt.events(&EventQuery::new(main_id)).unwrap().items;
    assert_eq!(
        rebuilt_steps.iter().map(|e| &e.event).collect::<Vec<_>>(),
        steps.iter().map(|e| &e.event).collect::<Vec<_>>()
    );
    let info = rebuilt.chat_info(&legacy_id).unwrap();
    assert_eq!(info["reportedStepCount"], 12);
    assert_eq!(info["unreadableReason"], "tool_encrypted_body");
}

#[test]
fn a_new_database_recovers_an_encrypted_chat_without_losing_its_title_or_raw_copy() {
    use agent_history::archive::ConversationMark;
    let tmp = tempdir().unwrap();
    let root =
        SourceRoot { harness: Harness::Antigravity, root: tmp.path().join("antigravity-ide") };
    let legacy = format!("conversations/{MAIN}.pb");
    write(&root.root, &legacy, b"synthetic ciphertext");
    let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let options = BackupOptions { read_git: false, ..Default::default() };
    let backup = || archive.backup(std::slice::from_ref(&root), &options).unwrap();
    backup();
    let initial = archive.list_sessions(&SessionQuery::default()).unwrap().items.remove(0);
    let marked = ConversationMark {
        title: Some(Some("My survey".into())),
        starred: Some(true),
        ..Default::default()
    };
    archive.mark_conversation(&initial.id, &marked, true).unwrap();
    let db = body(&root.root, MAIN, include_str!("fixtures/antigravity/coordinator.sql"));
    // A future discriminator between two readable steps must leave both surrounding steps usable.
    db.execute_batch(
        "UPDATE steps SET idx=5 WHERE idx=4;
        INSERT INTO steps(idx,step_type,status,step_payload) VALUES(4,999,3,x'08e7072003');",
    )
    .unwrap();
    drop(db);
    let precompact = root.root.join("conversations_precompact");
    fs::create_dir(&precompact).unwrap();
    let older = precompact.join(format!("{MAIN}.db"));
    fs::copy(root.root.join(format!("conversations/{MAIN}.db")), &older).unwrap();
    Connection::open(older).unwrap().execute("DELETE FROM steps WHERE idx>=4", []).unwrap();

    write(&root.root, &format!("annotations/{MAIN}.pbtxt"), b"title: \"Different native title\"");
    backup();
    let current = archive.session(&initial.id).unwrap();
    assert_eq!(current.sources.len(), 3);
    assert!(current.starred);
    assert_eq!(current.title.as_deref(), Some("My survey"));
    assert_eq!(archive.chat_header(&initial.id).unwrap()["unparsedRecords"], 1);
    let rows = archive.events(&EventQuery::new(&initial.id)).unwrap().items;
    assert_eq!(rows[4].kind, "unknown_step_999");
    assert_eq!(rows[5].kind, "CHECKPOINT");
    let mut original = vec![];
    archive.write_raw(initial.revision_id, &mut original).unwrap();
    assert_eq!(original, b"synthetic ciphertext");
}

#[test]
fn a_legacy_catalogue_supplies_metadata_before_an_annotation_is_written() {
    let tmp = tempdir().unwrap();
    let root =
        SourceRoot { harness: Harness::Antigravity, root: tmp.path().join("antigravity-backup") };
    write(&root.root, &format!("conversations/{LEGACY}.pb"), b"synthetic ciphertext");
    let map = hex::decode(include_str!("fixtures/antigravity/summary-map.hex").trim()).unwrap();
    write(&root.root, "agyhub_summaries_proto.pb", &map);
    let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let backup = || {
        archive
            .backup(
                std::slice::from_ref(&root),
                &BackupOptions { read_git: false, ..Default::default() },
            )
            .unwrap()
    };
    backup();
    let chat = archive.list_sessions(&SessionQuery::default()).unwrap().items.remove(0);
    assert_eq!(chat.origin, "ide");
    assert_eq!(chat.title.as_deref(), Some("Earlier orchard survey"));
    assert_eq!(archive.chat_info(&chat.id).unwrap()["reportedStepCount"], 12);
    write(
        &root.root,
        &format!("annotations/{LEGACY}.pbtxt"),
        br#"title: "Revised \"orchard\" survey""#,
    );
    backup();
    let updated = archive.session(&chat.id).unwrap();
    assert_eq!(updated.title.as_deref(), Some("Revised \"orchard\" survey"));
    assert_eq!(updated.revision_id, chat.revision_id);
}

#[path = "antigravity_adapter/isolation.rs"]
mod isolation;
#[path = "antigravity_adapter/owned_files.rs"]
mod owned_files;
#[path = "antigravity_adapter/parent.rs"]
mod parent;

#[test]
fn reopening_preserves_current_antigravity_publications() {
    let tmp = tempdir().unwrap();
    let source =
        SourceRoot { harness: Harness::Antigravity, root: tmp.path().join("antigravity-cli") };
    body(&source.root, MAIN, include_str!("fixtures/antigravity/coordinator.sql"));
    write(&source.root, &format!("conversations/{LEGACY}.pb"), b"synthetic ciphertext");
    let map = hex::decode(include_str!("fixtures/antigravity/summary-map.hex").trim()).unwrap();
    write(&source.root, "agyhub_summaries_proto.pb", &map);
    let folder = tmp.path().join("archive");
    let archive = Archive::create_unencrypted(&folder).unwrap();
    archive.backup(&[source], &Default::default()).unwrap();
    let before = archive.list_sessions(&Default::default()).unwrap().items;
    assert_eq!(before.len(), 2);
    drop(archive);
    for _ in 0..2 {
        let reopened = Archive::open(&folder, b"").unwrap();
        reopened.maintain_retained_heads().unwrap();
        for old in &before {
            assert_eq!(
                reopened.session(&old.id).unwrap().projection_id,
                old.projection_id,
                "reopening republished {}",
                old.native_id
            );
        }
    }
}
