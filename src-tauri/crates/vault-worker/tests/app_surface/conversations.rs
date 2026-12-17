//! Drive the command DTOs through a real vault and the native four-harness fixture.
use super::*;
use serde_json::Value;
use vault_worker::data_kinds::chats;
#[test]
fn chat_screen_commands_deliver_native_rows_counts_and_edits() {
    let f = Fixture::new(true);
    let corpus = fixtures::Fixture::four_harnesses(f.temp.path());
    let roots = corpus
        .roots
        .iter()
        .map(|(h, r)| agent_history::SourceRoot { harness: h.parse().unwrap(), root: r.clone() })
        .collect::<Vec<_>>();
    f.vault().agent_history().unwrap().backup(&roots, &Default::default()).unwrap();
    let s = &f.session;
    let list = |v| chats::list(s, from_value(v).unwrap()).unwrap();
    let counts = |v| chats::counts(s, from_value(v).unwrap()).unwrap();
    let edit = |v| {
        chats::edit(
            s,
            from_value(v).unwrap(),
            std::sync::Arc::new(|name, _| {
                assert_eq!(name, "pathkeep://agent-conversations-changed")
            }),
        )
        .unwrap()
    };
    assert_eq!(counts(json!({}))["spaceRoots"], 4);
    let groups = list(json!({"group":"project"}));
    assert_eq!(groups["groups"][0]["count"], 4);
    assert_eq!(groups["groups"][0]["remaining"], 1);
    assert_eq!(groups["groups"][0]["items"].as_array().unwrap().len(), 3);
    let id = list(json!({"harnesses":["pi"]}))["items"][0]["id"].clone();
    let h = chats::header(s, from_value(json!({"id":id})).unwrap()).unwrap();
    let src = &h["currentSource"];
    let info = chats::info(s, from_value(json!({"id":id})).unwrap()).unwrap();
    assert_eq!(info["own"]["tokens"]["input"], 10);
    assert_eq!(info["own"]["recordedUsd"], 0.0);
    let win = |v| chats::window(s, from_value(v).unwrap()).unwrap();
    let tail =
        win(json!({"id":id,"publication":h["publication"],"limit":1,"anchor":{"kind":"end"}}));
    assert!(tail["next"].is_null());
    assert!(tail["previous"].is_number());
    let address = win(
        json!({"id":id,"anchor":{"kind":"native","sourceId":src,"nativeId":"00000002"},"before":0}),
    );
    assert_eq!(address["rows"][0]["ordinal"], 2);
    assert_eq!(address["rows"][0]["footer"]["facts"]["tokens"]["output"], 2);
    let raw = win(json!({"id":id,"view":"raw","limit":1}));
    let bytes=chats::raw(s,from_value(json!({"id":id,"publication":raw["publication"],"sourceId":src,"ordinal":0,"offset":0,"limit":4096})).unwrap()).unwrap();
    let bytes: Vec<u8> = from_value(bytes["bytes"].clone()).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap()["type"], "session");
    let branches = chats::branches(s, from_value(json!({"id":id})).unwrap()).unwrap();
    assert_eq!(branches["sources"].as_array().unwrap().len(), 1);
    assert_eq!(branches["leaves"]["total"], 1);
    let prompts = win(json!({"id":id,"view":"prompts"}));
    assert_eq!(prompts["total"], 1);
    assert!(prompts["rows"][0]["preview"].as_str().unwrap().contains("uniquepineedle"));
    for (action, key) in [("star", "starred"), ("archive", "archived")] {
        assert_eq!(edit(json!({"action":action,"id":id,"on":true}))["summary"][key], true);
    }
    assert_eq!(counts(json!({"flags":["archived","starred"]}))["matchingRoots"], 1);
    assert_eq!(
        edit(json!({"action":"rename","id":id,"title":"New name"}))["summary"]["title"],
        "New name"
    );
    assert_eq!(edit(json!({"action":"trash","id":id}))["summary"]["trashed"], true);
    assert_eq!(counts(json!({}))["spaceRoots"], 3);
    assert_eq!(list(json!({"flags":["trash"]}))["items"][0]["id"], id);
    let restored = edit(json!({"action":"restore","id":id}));
    assert_eq!(restored["summary"]["archived"], true);
    assert_eq!(restored["summary"]["title"], "New name");
    assert_ne!(
        edit(json!({"action":"rename","id":id,"title":""}))["summary"]["titleSource"],
        "user"
    );
}

#[test]
fn move_import_counts_one_root_and_undo_trashes_all_three_subagents_with_it() {
    use agent_history::{Harness, SourceRoot};
    use vault_core::migration::conversations::{imports, undo};

    let transfer = tempfile::tempdir().unwrap();
    let bundle = transfer.path().join("family.pathkeep");
    {
        let donor = Fixture::new(true);
        let root = donor.temp.path().join("claude");
        let user = native::claude_user("parent", "message", None, "/project", "delegate work");
        native::claude_main(&root, "parent", &[user]);
        for child in ["a", "b", "c"] {
            native::claude_subagent(
                &root,
                "parent",
                &format!("agent-{child}.jsonl"),
                child,
                "/project",
                "delegated work",
            );
        }
        let source = SourceRoot { harness: Harness::ClaudeCode, root };
        donor.vault().agent_history().unwrap().backup(&[source], &Default::default()).unwrap();
        vault_worker::export_app_data(donor.vault(), bundle.clone(), support::PASSWORD).unwrap();
    }

    let destination = Fixture::new(true);
    let (_, installed) = vault_worker::apply_import(
        &destination.paths(),
        Some(destination.vault()),
        destination.session.owner(),
        bundle,
        vault_core::ApplyImportOptions {
            confirm_overwrite: true,
            source_archive_key: Some(support::PASSWORD.into()),
        },
    )
    .unwrap();
    let vault = installed.vault;
    let archive = vault.agent_history().unwrap();
    let family = archive.list_sessions(&Default::default()).unwrap().items;
    assert_eq!(family.len(), 4);
    let root = family.iter().find(|row| row.parent_id.is_none()).unwrap();
    assert_eq!(family.iter().filter(|row| row.parent_id.as_ref() == Some(&root.id)).count(), 3);

    // The listing looks up each imported conversation by ID. Compared without a type,
    // the IDs from json_each reached no index, so every ID read all the published heads
    // or members: an import of thousands of conversations cost the square of them.
    let db = vault_store::Db::AgentHistoryReadModel;
    vault.store().capture_query_plans(db, true).unwrap();
    let receipts = imports(&vault).unwrap();
    vault.store().capture_query_plans(db, false).unwrap();
    let plans = vault.store().take_query_plans(db).unwrap();
    let lookups: Vec<_> = plans.iter().filter(|p| p.sql.contains("json_each")).collect();
    assert!(lookups.iter().any(|p| p.sql.contains("WITH RECURSIVE family")), "{plans:?}");
    for plan in lookups {
        assert!(
            plan.steps.iter().all(|s| !s.starts_with("SCAN ")
                || s.contains("json_each")
                || s.starts_with("SCAN family")),
            "{plan:?}"
        );
        if plan.sql.contains("WITH RECURSIVE family") {
            assert!(plan.steps.iter().any(|s| s.contains("(conversation=?)")), "{plan:?}");
        }
    }
    assert_eq!(receipts.len(), 1);
    let receipt = &receipts[0];
    assert_eq!(receipt["added"], 1);
    assert_eq!(receipt["eligible"], 1);
    let result = undo(&vault, receipt["id"].as_str().unwrap().into()).unwrap();
    assert_eq!(result["moved"], 1);
    let copy = std::path::Path::new(result["copyPath"].as_str().unwrap());
    let saved = agent_history::Archive::open(copy, support::PASSWORD.as_bytes()).unwrap();
    for row in family {
        assert!(archive.session(&row.id).unwrap().trashed);
        assert!(!saved.session(&row.id).unwrap().trashed);
    }
    let after = imports(&vault).unwrap();
    assert_eq!(after[0]["added"], 1);
    assert_eq!(after[0]["eligible"], 0);
}

/// Backing the same folder up again after a move import gives each conversation a second
/// source: the import names its sources after the archive that exported them. Both hold the
/// same launching calls, and the cards still sit under the calls the reader draws. Undoing
/// the import marks the conversation and each subagent as trashed; putting the conversation
/// back brings its subagents back too, so search finds what they wrote again.
#[test]
fn subagents_of_an_imported_conversation_stay_placed_and_come_back_with_it() {
    use agent_history::{Harness, SourceRoot, archive::ConversationMark, search::ScreenQuery};
    use std::io::Write;
    use vault_core::migration::conversations::{imports, undo};

    let transfer = tempfile::tempdir().unwrap();
    let bundle = transfer.path().join("family.pathkeep");
    // The tool folder outlives the donor: this computer backs it up again after the import.
    let root = transfer.path().join("claude");
    let mut rows = vec![native::claude_user("parent", "u", None, "/project", "delegate work")];
    let mut previous = "u".to_owned();
    for child in ["a", "b", "c"] {
        let launch = format!("launch-{child}");
        let input = json!({"description":format!("Task {child}"),"prompt":"delegated work"});
        let mut task = native::claude_tool_call("parent", &launch, &previous, "/project", input);
        task["message"]["content"][0]["name"] = json!("Task");
        rows.push(task);
        previous = launch;
        let path = native::claude_subagent(
            &root,
            "parent",
            &format!("agent-{child}.jsonl"),
            child,
            "/project",
            "delegated work",
        );
        // Search finds what a subagent wrote. The task it was handed came from the parent
        // agent, so like any message a program sent it is never indexed.
        let mut reply = native::claude_reply(
            "parent",
            &format!("{child}-r"),
            &format!("{child}-a"),
            "/project",
            &format!("orchard{child}needle"),
        );
        reply["agentId"] = json!(child);
        reply["isSidechain"] = json!(true);
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "{reply}").unwrap();
        let meta = json!({"toolUseId":format!("call-launch-{child}")});
        write(&path.with_extension("meta.json"), &serde_json::to_vec(&meta).unwrap());
    }
    native::claude_main(&root, "parent", &rows);
    let source = SourceRoot { harness: Harness::ClaudeCode, root };
    {
        let donor = Fixture::new(true);
        let archive = donor.vault().agent_history().unwrap();
        archive.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
        vault_worker::export_app_data(donor.vault(), bundle.clone(), support::PASSWORD).unwrap();
    }

    let destination = Fixture::new(true);
    let (_, installed) = vault_worker::apply_import(
        &destination.paths(),
        Some(destination.vault()),
        destination.session.owner(),
        bundle,
        vault_core::ApplyImportOptions {
            confirm_overwrite: true,
            source_archive_key: Some(support::PASSWORD.into()),
        },
    )
    .unwrap();
    let vault = installed.vault;
    let archive = vault.agent_history().unwrap();
    archive.backup(&[source], &Default::default()).unwrap();

    let family = archive.list_sessions(&Default::default()).unwrap().items;
    let parent = family.iter().find(|row| row.parent_id.is_none()).unwrap().id.clone();
    let children = family
        .iter()
        .filter(|row| row.parent_id.as_ref() == Some(&parent))
        .map(|row| row.id.clone())
        .collect::<Vec<_>>();
    assert_eq!(children.len(), 3);
    let current = archive.chat_header(&parent).unwrap()["currentSource"].clone();
    let branches = archive
        .chat_branches(&from_value(json!({"id":parent})).unwrap(), &Default::default())
        .unwrap();
    assert_eq!(branches["sources"].as_array().unwrap().len(), 2, "imported and backed up here");
    let cards = branches["children"].as_array().unwrap();
    assert_eq!(cards.len(), 3);
    for card in cards {
        assert_eq!(card["launch"]["sourceId"], current, "placed on the drawn line: {card}");
    }
    archive.synchronize_search().unwrap();
    // Whether search finds each subagent's word; its reply counts in the parent's group.
    let found = || {
        ["a", "b", "c"].map(|child| {
            let query: ScreenQuery =
                from_value(json!({"query":format!("orchard{child}needle")})).unwrap();
            let mut last = Value::Null;
            let cancel = vault_store::CancelToken::new();
            archive
                .stream_conversations(None, &query, &cancel, |_, frame| {
                    last = frame;
                    Ok(())
                })
                .unwrap();
            last["hits"].as_u64().unwrap() > 0
        })
    };
    assert_eq!(found(), [true; 3], "search finds each subagent before the undo");

    let receipt = imports(&vault).unwrap().remove(0);
    assert_eq!(undo(&vault, receipt["id"].as_str().unwrap().into()).unwrap()["moved"], 1);
    for id in children.iter().chain([&parent]) {
        assert!(archive.session(id).unwrap().trashed, "{id}");
    }
    assert_eq!(found(), [false; 3], "the trash hides them");
    let put_back = ConversationMark { trash: Some(false), ..Default::default() };
    archive.mark_conversation(&parent, &put_back, true).unwrap();
    for id in children.iter().chain([&parent]) {
        assert_eq!(archive.chat_header(id).unwrap()["summary"]["trashed"], false, "{id}");
    }
    assert_eq!(found(), [true; 3], "putting the parent back brings its subagents back");
}

fn imported_copy(before_export: bool, local_mark: bool) {
    use agent_history::{Harness, SourceRoot};
    use vault_store::{Db, Priority};
    let transfer = tempfile::tempdir().unwrap();
    let bundle = transfer.path().join("changed.pathkeep");
    let y;
    {
        let f = Fixture::new(true);
        let root = f.temp.path().join("claude");
        native::claude_main(
            &root,
            "modern",
            &[native::claude_user("modern", "m", None, "/project", "original")],
        );
        let a = f.vault().agent_history().unwrap();
        a.backup(&[SourceRoot { harness: Harness::ClaudeCode, root }], &Default::default())
            .unwrap();
        let src = a.list_sources(&Default::default()).unwrap().items.remove(0).id;
        y = a.list_sessions(&Default::default()).unwrap().items.remove(0).id;
        f.vault()
            .store()
            .write(Db::AgentHistoryEvidence, Priority::Batch, |s| {
                s.execute("UPDATE ah_source_conversations SET conversation_id='legacy'", ())?;
                s.execute("INSERT INTO ah_user_state VALUES('legacy',1,1,NULL,'Saved title')", ())?;
                Ok(())
            })
            .unwrap();
        if before_export {
            a.reparse_source(&src, &Default::default()).unwrap();
            assert!(a.session(&y).unwrap().starred);
        }
        vault_worker::export_app_data(f.vault(), bundle.clone(), support::PASSWORD).unwrap();
    }
    let d = Fixture::new(true);
    if local_mark {
        // This computer still has a user's mark under the former ID, even
        // though it no longer has a source publishing that conversation.
        d.vault()
            .store()
            .write(Db::AgentHistoryEvidence, Priority::Batch, |s| {
                s.execute("INSERT INTO ah_user_state VALUES('legacy',1,0,NULL,'Local title')", ())?;
                Ok(())
            })
            .unwrap();
    }

    let (_, installed) = vault_worker::apply_import(
        &d.paths(),
        Some(d.vault()),
        d.session.owner(),
        bundle,
        vault_core::ApplyImportOptions {
            confirm_overwrite: true,
            source_archive_key: Some(support::PASSWORD.into()),
        },
    )
    .unwrap();
    let v = installed.vault;
    let a = v.agent_history().unwrap();
    assert!(a.session(&y).unwrap().starred);
    let receipt = vault_core::migration::conversations::imports(&v).unwrap().remove(0);
    assert_eq!(receipt["eligible"], 1);
    let count = |s: &vault_store::Session<'_>| {
        s.query_one("SELECT COUNT(*) FROM ah_identity_copies WHERE from_id='legacy'", (), |r| {
            Ok(r.get::<i64>(0)?)
        })
    };
    assert_eq!(v.store().read(Db::AgentHistoryEvidence, count).unwrap(), 1);
    // Undo takes both the copied marks and any subsequent local edits into Trash.
    if before_export {
        a.mark_conversation(
            &y,
            &agent_history::archive::ConversationMark {
                title: Some(Some("Edited here".into())),
                ..Default::default()
            },
            true,
        )
        .unwrap();
    }
    let key = vault_core::Vault::unlock_data_key(v.paths(), support::PASSWORD).unwrap();
    let inspect = |root: &std::path::Path| {
        let role = Db::AgentHistoryEvidence;
        let mut cfg = vault_store::Config::new(root);
        cfg.keys[role as usize] =
            Some(*key.derive(vault_layout::database_spec(role).key).expose_bytes());
        vault_store::Store::inspect_existing(&cfg, role, count).unwrap()
    };
    let snap = transfer.path().join("safety");
    vault_core::maintenance::snapshot(&v, &snap).unwrap();
    assert_eq!(inspect(&snap), 1);
    let result =
        vault_core::migration::conversations::undo(&v, receipt["id"].as_str().unwrap().into())
            .unwrap();
    assert_eq!(result["moved"], 1);
    let copy = std::path::Path::new(result["copyPath"].as_str().unwrap());
    assert_eq!(inspect(copy), 1);
    let saved = agent_history::Archive::open(copy, support::PASSWORD.as_bytes()).unwrap();
    assert!(saved.session(&y).unwrap().starred);
    let live = a.session(&y).unwrap();
    assert!(live.trashed);
    assert!(live.starred);
    assert_eq!(live.put_away, !local_mark);
    if local_mark {
        assert_eq!(live.title.as_deref(), Some("Local title"));
    } else if before_export {
        assert_eq!(live.title.as_deref(), Some("Edited here"));
    } else {
        assert_eq!(live.title.as_deref(), Some("Saved title"));
    }
    assert_eq!(v.store().read(Db::AgentHistoryEvidence, count).unwrap(), 1);
}
#[test]
fn undo_follows_a_parser_change_during_move_import() {
    imported_copy(false, false);
}
#[test]
fn move_and_undo_copy_carry_the_mark_copy_record() {
    imported_copy(true, false);
}

#[test]
fn undo_keeps_a_copy_of_the_receiving_computers_own_marks() {
    imported_copy(false, true);
}

struct ImportedRollout {
    native: agent_history::SourceRoot,
    source: String,
    x: String,
    y: String,
}

/// Codex rollouts can include inherited session_meta records. With a smaller
/// record limit the first readable header is X. A later interpretation of the
/// very same bytes reads the long first header and identifies Y.
fn seed_legacy_import(f: &Fixture) -> ImportedRollout {
    use agent_history::{Harness, SourceRoot, archive::move_import, capture::BackupOptions};
    use vault_store::{Db, Priority};

    let native = SourceRoot { harness: Harness::Codex, root: f.temp.path().join("codex") };
    let archive = f.vault().agent_history().unwrap();
    let register = |id: &'static str, date: &'static str| {
        f.vault()
            .store()
            .write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
                move_import::record_new(tx, id, date, true)
            })
            .unwrap();
    };

    // B once supplied Y. Replacing that rollout without a byte-prefix proof
    // leaves B's historical Y receipt behind when the source becomes X.
    let header = native::codex_meta("modern", "/project");
    let file = native::codex_rollout(
        &native.root,
        "now",
        "rollout",
        &[header.clone(), native::codex_user("earlier import")],
    );
    archive.backup(std::slice::from_ref(&native), &Default::default()).unwrap();
    let y = archive.list_sessions(&Default::default()).unwrap().items.remove(0).id;
    register("B", "2026-11-22");

    let mut first = header;
    first["payload"]["base_instructions"] = json!({"text": "x".repeat(2048)});
    let rows = [
        first,
        native::codex_meta("legacy", "/project"),
        native::codex_user("imported conversation"),
    ];
    std::fs::write(file, fixtures::jsonl(&rows)).unwrap();
    let limited = BackupOptions { max_record_bytes: 512, ..Default::default() };
    archive.backup(std::slice::from_ref(&native), &limited).unwrap();
    let x = archive.list_sessions(&Default::default()).unwrap().items.remove(0);
    assert_eq!(x.native_id, "legacy");
    assert_ne!(x.id, y);
    assert_eq!(evidence_membership(f.vault(), &x.source_id), (x.id.clone(), x.revision_id));
    register("A", "2026-11-23");
    ImportedRollout { native, source: x.source_id, x: x.id, y }
}

fn receipts(vault: &vault_core::Vault) -> Vec<Value> {
    vault_core::migration::conversations::imports(vault)
        .unwrap()
        .into_iter()
        .map(|r| json!([r["id"], r["added"], r["eligible"]]))
        .collect()
}

#[test]
fn a_reused_id_permanently_retires_the_older_imports_undo() {
    use vault_core::migration::conversations::undo;
    use vault_store::{Db, Priority};

    for a_previously_named_y in [false, true] {
        let f = Fixture::new(true);
        let ImportedRollout { native, source, y, .. } = seed_legacy_import(&f);
        let vault = f.vault();
        let archive = vault.agent_history().unwrap();
        if a_previously_named_y {
            let destination = y.clone();
            vault
                .store()
                .write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
                    // A's live X row supplies eligibility when A has both keys.
                    tx.execute(
                        "INSERT INTO ah_import_conversations(import_id,conversation_id,eligible)
                         VALUES('A',?1,0)",
                        [destination],
                    )?;
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(receipts(vault), [json!(["A", 1, 1])]);

        let backup = || archive.backup(std::slice::from_ref(&native), &Default::default()).unwrap();
        if a_previously_named_y {
            backup();
        } else {
            archive.reparse_source(&source, &Default::default()).unwrap();
        }
        let after = [json!(["A", 1, 1]), json!(["B", 1, 0])];
        assert_eq!(receipts(vault), after);
        backup();
        assert_eq!(receipts(vault), after);
        let stale = undo(vault, "B".into()).unwrap();
        assert_eq!(stale, json!({"moved":0,"copyPath":null}));
        assert!(!archive.session(&y).unwrap().trashed);
        assert_eq!(undo(vault, "A".into()).unwrap()["moved"], 1);
        assert!(archive.session(&y).unwrap().trashed);
    }
}

#[test]
fn undo_preserves_copied_marks_when_the_supplying_import_is_unknown() {
    use agent_history::archive::ConversationMark;
    let f = Fixture::new(true);
    let ImportedRollout { source, x, y, .. } = seed_legacy_import(&f);
    let vault = f.vault();
    let archive = vault.agent_history().unwrap();
    // An import receipt carries no per-field proof of who set these marks.
    let marks = ConversationMark {
        starred: Some(true),
        put_away: Some(true),
        trash: Some(true),
        title: Some(Some("Title of unknown origin".into())),
    };
    let original = archive.mark_conversation(&x, &marks, true).unwrap();
    let trashed_at = original.trashed_at.expect("original trash mark");
    archive.reparse_source(&source, &Default::default()).unwrap();
    let result = vault_core::migration::conversations::undo(vault, "A".into()).unwrap();
    assert_eq!(result["moved"], 1);
    let row = archive.session(&y).unwrap();
    assert!(row.trashed);
    assert_eq!(row.trashed_at, Some(trashed_at));
    assert!(row.starred && row.put_away);
    assert_eq!(row.title.as_deref(), Some("Title of unknown origin"));
}

/// Stop as soon as the reader publishes the new interpretation of the rollout.
fn stop_after_publication() -> agent_history::capture::BackupOptions {
    use std::sync::Arc;
    let cancel = vault_store::CancelToken::new();
    let stop = cancel.clone();
    agent_history::capture::BackupOptions {
        cancel,
        progress: Some(Arc::new(move |event| {
            if event.phase == "projection_published" {
                stop.cancel();
            }
        })),
        ..Default::default()
    }
}

fn published_membership(vault: &vault_core::Vault, source: &str) -> (String, i64) {
    let source = source.to_owned();
    vault
        .store()
        .read(vault_store::Db::AgentHistoryReadModel, move |tx| {
            tx.query_one(
                "SELECT h.conversation,v.revision FROM ah_reader_head h
                 JOIN ah_reader_member m ON m.publication=h.publication
                 JOIN ah_reader_version v ON v.token=m.version WHERE m.source=?1",
                [source],
                |row| Ok((row.get::<String>(0)?, row.get::<i64>(1)?)),
            )
        })
        .unwrap()
}

/// Undo of B (whose receipt names the reused ID) moves nothing; undo of A moves Y.
fn undo_follows_the_rename(live: &vault_core::Vault, y: &str) {
    use vault_core::migration::conversations::undo;
    let archive = live.agent_history().unwrap();
    assert_eq!(receipts(live), [json!(["A", 1, 1]), json!(["B", 1, 0])]);
    assert_eq!(undo(live, "B".into()).unwrap(), json!({"moved":0,"copyPath":null}));
    assert!(!archive.session(y).unwrap().trashed);
    let result = undo(live, "A".into()).unwrap();
    assert_eq!(result["moved"], 1);
    let copy = std::path::Path::new(result["copyPath"].as_str().unwrap());
    let saved = agent_history::Archive::open(copy, b"").unwrap();
    assert!(!saved.session(y).unwrap().trashed);
    assert!(archive.session(y).unwrap().trashed);
}

fn evidence_membership(vault: &vault_core::Vault, source: &str) -> (String, i64) {
    let source = source.to_owned();
    vault
        .store()
        .read(vault_store::Db::AgentHistoryEvidence, move |tx| {
            tx.query_one(
                "SELECT conversation_id,revision_id FROM ah_source_conversations WHERE source_id=?1",
                [source],
                |row| Ok((row.get::<String>(0)?, row.get::<i64>(1)?)),
            )
        })
        .unwrap()
}

/// A stop during a reparse lands after publication. The evidence still records the new ID
/// first, so the import that brought the conversation can undo it right away.
#[test]
fn a_reparse_stopped_after_publication_still_records_the_new_id() {
    let f = Fixture::new(true);
    let ImportedRollout { source, x, y, .. } = seed_legacy_import(&f);
    let vault = f.vault();
    let archive = vault.agent_history().unwrap();
    assert_eq!(receipts(vault), [json!(["A", 1, 1])]);
    assert_eq!(evidence_membership(vault, &source).0, x);

    let stopped = archive.reparse_source(&source, &stop_after_publication());
    assert!(matches!(stopped, Err(agent_history::Error::Cancelled)), "{stopped:?}");
    let published = published_membership(vault, &source);
    assert_eq!(published.0, y);
    assert_eq!(evidence_membership(vault, &source), published);
    undo_follows_the_rename(vault, &y);
}

/// A backup stopped after a source's publication never finishes its membership batch, and a
/// crash at that point is the same. The next open finds the rename from what both databases
/// retained, with the native folder gone.
#[test]
fn the_next_open_records_a_rename_that_a_stopped_backup_published() {
    let f = Fixture::new(true);
    let ImportedRollout { native, source, x, y } = seed_legacy_import(&f);
    let vault = f.vault();
    let archive = vault.agent_history().unwrap();
    let _ = archive.backup(std::slice::from_ref(&native), &stop_after_publication());
    let published = published_membership(vault, &source);
    assert_eq!(published.0, y);
    assert_eq!(evidence_membership(vault, &source).0, x);
    // Until the two agree, the conversation can't be undone: kept, not guessed at.
    assert_eq!(receipts(vault), [json!(["A", 1, 0])]);
    let undo = vault_core::migration::conversations::undo;
    assert_eq!(undo(vault, "A".into()).unwrap(), json!({"moved":0,"copyPath":null}));
    assert!(!archive.session(&y).unwrap().trashed);
    std::fs::remove_dir_all(native.root).unwrap();

    f.session.close_vault().unwrap();
    let live = f.session.background_vault().unwrap();
    f.session.wait_for_open_work();
    assert_eq!(evidence_membership(&live, &source), published);
    undo_follows_the_rename(&live, &y);
}

/// The reparse moves A's rollout onto an ID another source already holds. B's receipt for
/// that ID is stale, and A's receipt names an ID with no source left, so A drops out of the
/// list: neither undo may move the merged conversation.
#[test]
fn a_merge_lends_undo_to_neither_receipt() {
    use agent_history::{Harness, SourceRoot};
    use vault_core::migration::conversations::undo;

    let f = Fixture::new(true);
    let ImportedRollout { source, y, .. } = seed_legacy_import(&f);
    let vault = f.vault();
    let archive = vault.agent_history().unwrap();
    let other = SourceRoot { harness: Harness::Codex, root: f.temp.path().join("other") };
    native::codex_rollout(
        &other.root,
        "other",
        "rollout",
        &[native::codex_meta("modern", "/project"), native::codex_user("earlier import")],
    );
    archive.backup(&[other], &Default::default()).unwrap();
    assert_eq!(receipts(vault), [json!(["A", 1, 1]), json!(["B", 1, 1])]);

    let _ = archive.reparse_source(&source, &stop_after_publication());
    assert_eq!(archive.session(&y).unwrap().sources.len(), 2);
    assert_eq!(receipts(vault), [json!(["B", 1, 0])]);
    assert_eq!(undo(vault, "B".into()).unwrap(), json!({"moved":0,"copyPath":null}));
    assert_eq!(undo(vault, "A".into()).unwrap(), json!({"moved":0,"copyPath":null}));
    assert!(!archive.session(&y).unwrap().trashed);
}

/// A stopped backup publishes A's rollout under an ID another source already holds, and the
/// evidence never hears of it. B's receipt names that ID and still has a source there, so
/// before this guard B's undo moved the merged conversation, A's rollout with it, to Trash.
/// While the two disagree, neither import may move it.
#[test]
fn a_stopped_backups_merge_lends_undo_to_neither_receipt() {
    use agent_history::{Harness, SourceRoot};
    use vault_core::migration::conversations::undo;

    let f = Fixture::new(true);
    let ImportedRollout { native, source, x, y } = seed_legacy_import(&f);
    let vault = f.vault();
    let archive = vault.agent_history().unwrap();
    let other = SourceRoot { harness: Harness::Codex, root: f.temp.path().join("other") };
    native::codex_rollout(
        &other.root,
        "other",
        "rollout",
        &[native::codex_meta("modern", "/project"), native::codex_user("earlier import")],
    );
    archive.backup(&[other], &Default::default()).unwrap();
    assert_eq!(receipts(vault), [json!(["A", 1, 1]), json!(["B", 1, 1])]);

    let _ = archive.backup(std::slice::from_ref(&native), &stop_after_publication());
    assert_eq!(published_membership(vault, &source).0, y);
    assert_eq!(evidence_membership(vault, &source).0, x);
    assert_eq!(archive.session(&y).unwrap().sources.len(), 2);
    assert_eq!(receipts(vault), [json!(["A", 1, 0]), json!(["B", 1, 0])]);
    assert_eq!(undo(vault, "B".into()).unwrap(), json!({"moved":0,"copyPath":null}));
    assert_eq!(undo(vault, "A".into()).unwrap(), json!({"moved":0,"copyPath":null}));
    assert!(!archive.session(&y).unwrap().trashed);
}
