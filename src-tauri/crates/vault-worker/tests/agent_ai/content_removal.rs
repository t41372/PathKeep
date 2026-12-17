//! Exercise the content-copy deletion condition through one synthetic archive.
use super::*;
use agent_history::search::ScreenQuery;
use vault_core::maintenance::{preview_conversation_repair, repair_conversations};
use vault_store::Db;

#[test]
fn backup_reads_move_and_evidence_only_repair_share_the_same_saved_conversation() {
    let f = support::Fixture::new(true);
    let provider = provider::Provider::new();
    let root = prepare_source(&f, &provider, "");
    // Detect a physical native-record copy even if its table is renamed.
    let copies = f
        .vault()
        .store()
        .read(Db::AgentHistoryReadModel, |s| {
            let tables = s.query("SELECT name FROM sqlite_schema WHERE type='table'", (), |r| {
                Ok(r.get::<String>(0)?)
            })?;
            let mut copies = Vec::new();
            for name in tables {
                let columns = s.table_columns(&name)?;
                if ["projection_id", "ordinal", "text", "payload"]
                    .iter()
                    .all(|c| columns.iter().any(|name| name == c))
                {
                    copies.push(name);
                }
            }
            Ok(copies)
        })
        .unwrap();
    assert!(copies.is_empty(), "{copies:?}");
    let native = root.root.clone();
    save_reviewed_pi(&f, &native);
    let archive = f.vault().agent_history().unwrap();
    let again = archive.backup(&[root], &Default::default()).unwrap();
    assert!(again.unchanged >= 2);
    let conversation = archive
        .list_sessions(&Default::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| s.native_id == "one")
        .unwrap();
    let id = conversation.id;
    std::fs::remove_dir_all(native).unwrap();
    archive.reparse_source(&conversation.source_id, &Default::default()).unwrap();
    assert!(
        archive
            .chat_window(
                &from_value(json!({"id":id,"fromEvidence":true})).unwrap(),
                &Default::default()
            )
            .unwrap()
            .to_string()
            .contains("tooloutputonlyword")
    );
    for (scope, word) in [(None, "kitten"), (Some(id.as_str()), "tooloutputonlyword")] {
        let mut total = 0;
        archive
            .stream_conversations(
                scope,
                &ScreenQuery::all(word.into()),
                &Default::default(),
                |kind, p| {
                    if kind == "finished" {
                        total = p["hits"].as_u64().unwrap();
                    }
                    Ok(())
                },
            )
            .unwrap();
        assert!(total > 0, "{word}");
    }
    let mut bytes = Vec::new();
    archive
        .export_conversation(
            &from_value(json!({"id":id,"format":"jsonl"})).unwrap(),
            &mut bytes,
            false,
            true,
        )
        .unwrap();
    assert!(String::from_utf8(bytes).unwrap().contains("tooloutputonlyword"));
    assert_eq!(archive.verify().unwrap().status, "complete");

    prefs(&f, json!({"buildSemanticIndex":true,"mcpMayRead":true}));
    let start = Instant::now();
    loop {
        let status = semantic::status(&f.session, from_value(json!({})).unwrap()).unwrap();
        if status["job"]["state"] == "ready" {
            break;
        }
        assert_ne!(status["job"]["state"], "failed", "{status}");
        assert!(start.elapsed() < Duration::from_secs(45), "{status}");
        std::thread::sleep(Duration::from_millis(30));
    }
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let mut stream = kinds::chats::search(
        &f.session,
        from_value(json!({"mode":"semantic","query":"kitten"})).unwrap(),
    )
    .unwrap();
    rt.block_on(async {
        let mut found = false;
        while let Some(frame) = stream.next_frame().await {
            assert_ne!(frame["type"], "error", "{frame}");
            if frame["type"] == "passages" {
                found |= frame.to_string().contains("CITED_MARKER");
            }
        }
        assert!(found);
    });
    drop(stream);
    let session = f.session.clone();
    let owner = vault_owner_ipc::Server::start(&f.root, move |q, p| {
        vault_worker::owner_requests::dispatch_with_session(q, p, &session)
    })
    .unwrap();
    let client = vault_owner_ipc::Client::new(&f.root);
    let read = rt
        .block_on(client.request(
            vault_owner_ipc::Request::new(
                "mcp",
                json!({"tool":"read-conversation","arguments":{"id":id,"limit":20}}),
            ),
            |_| {},
        ))
        .unwrap();
    assert!(read.to_string().contains("tooloutputonlyword"));
    drop(owner);
    drop(archive);

    let moved = f.temp.path().join("saved.pathkeep");
    vault_worker::export_app_data(f.vault(), moved.clone(), support::PASSWORD).unwrap();
    let destination = f.temp.path().join("moved");
    std::fs::create_dir(&destination).unwrap();
    let (_, installed) = vault_core::migration::native::import(
        &vault_core::project_paths_with_root(&destination),
        None,
        None,
        &moved,
        &vault_core::ApplyImportOptions {
            confirm_overwrite: true,
            source_archive_key: Some(support::PASSWORD.into()),
        },
        Default::default(),
    )
    .unwrap();
    let moved_reader = installed.vault.agent_history().unwrap();
    assert_eq!(moved_reader.session(&id).unwrap().native_id, "one");
    let mut moved_bytes = Vec::new();
    moved_reader
        .export_conversation(
            &from_value(json!({"id":id,"format":"jsonl"})).unwrap(),
            &mut moved_bytes,
            false,
            true,
        )
        .unwrap();
    assert!(String::from_utf8(moved_bytes).unwrap().contains("tooloutputonlyword"));
    drop(moved_reader);
    drop(installed);

    // Discard only the test's derived reader. The tools' own files are gone.
    f.session.close_vault().unwrap();
    std::fs::write(
        f.root.join(vault_layout::database_path(Db::AgentHistoryReadModel)),
        b"unreadable synthetic reader",
    )
    .unwrap();
    let damaged = f.session.background_vault().unwrap();
    let preview = preview_conversation_repair(&damaged, None, None).unwrap();
    assert_eq!(preview.action, "rebuild");
    let repaired =
        repair_conversations(&damaged, None, None, &preview.token, Default::default()).unwrap();
    let rebuilt = repaired.vault.agent_history().unwrap();
    assert_eq!(rebuilt.verify().unwrap().status, "complete");
    assert!(
        rebuilt
            .chat_window(
                &from_value(json!({"id":id,"fromEvidence":true})).unwrap(),
                &Default::default()
            )
            .unwrap()
            .to_string()
            .contains("tooloutputonlyword")
    );
}
