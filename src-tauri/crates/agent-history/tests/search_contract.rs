//! Cross-surface acceptance cases. All searches read real native transcripts.
#[path = "support/search_cases.rs"]
mod cases;
#[allow(dead_code)]
#[path = "support/size_store.rs"]
mod size_store;
#[allow(dead_code)]
mod support;
use agent_history::{Archive, Harness, SearchQuery, SourceRoot, search::ScreenQuery};
use cases::*;
use serde_json::{Value, json};
use std::{fs, sync::Arc};
use support::native::*;
#[test]
fn operators() {
    let f = Fixture::table();
    check(
        &f,
        &[
            ("tauri OR backups", "en1 op1"),
            ("tauri OR backups today", "en1:2 op1:2"),
            ("today -tauri", "en1 op2"),
            ("today -\"plain day\"", "en1 op1"),
            ("rm \"-rf\"", "op3:2"),
            ("commit -m", "op4:2"),
            ("--force", "op5"),
            ("rm -rf", ""),
        ],
    );
    assert_eq!(f.search("rm -rf").started["understood"]["excluded"], json!(["rf"]));
}
#[test]
fn no_positive_unit() {
    for text in ["-tauri", "after:2020-01-01"] {
        assert_eq!(ScreenQuery::all(text.into()).validate().unwrap_err().code(), "nothing_to_find");
    }
}
#[test]
fn effective_title_and_activity_clock() {
    let f = Fixture::new();
    f.write("old", &["daily"]);
    f.save();
    let id = f.search("daily").cards["old"]["id"].as_str().unwrap().to_string();
    f.archive
        .mark_conversation(
            &id,
            &agent_history::archive::ConversationMark {
                title: Some(Some("Release release".into())),
                ..Default::default()
            },
            true,
        )
        .unwrap();
    let a = f.search("intitle:release");
    let c = &a.cards["Release release"];
    assert_eq!(c["titleHighlights"], json!([[0, 7], [8, 15]]));
    assert_eq!(c["shownHits"], 2);
    assert!(f.search("title:old").cards.is_empty());
    assert_eq!(run(&f.archive, Some(&id), json!({"query":"intitle:release"})).end["hits"], 0);
    for (zone, day, n) in [
        ("Pacific/Kiritimati", "11", 1),
        ("America/Phoenix", "11", 0),
        ("America/Phoenix", "10", 1),
    ] {
        let q = format!("daily intitle:release after:2026-11-{day} before:2026-11-{day}");
        let a = run(&f.archive, None, json!({"query":q,"filters":{"timeZone":zone}}));
        assert_eq!(a.cards.len(), n);
        assert_eq!(a.started["understood"]["title"], json!(["release"]));
    }
}
#[test]
fn same_record_and_original_regex() {
    let f = Fixture::new();
    f.write("apart", &["說", "話"]);
    f.write("hair", &["髮"]);
    f.write("send", &["發"]);
    f.write("simple", &["发"]);
    f.save();
    check(&f, &[("說 話", ""), ("/髮/", "hair")]);
}
#[test]
fn real_passage_and_preview_at_the_tail() {
    let f = Fixture::new();
    f.write("long", &[&format!("說說說{}話，終於說話了", "再想一想。".repeat(230))]);
    f.save();
    let a = f.search("說話");
    assert_eq!(a.end["hits"], 1);
    let s = &a.cards["long"]["snippets"][0];
    let h = &s["highlight"];
    assert_eq!(
        &s["text"].as_str().unwrap()
            [h[0].as_u64().unwrap() as usize..h[1].as_u64().unwrap() as usize],
        "說話"
    );
    let page = f
        .archive
        .search(&SearchQuery {
            text: "\"說話\"".into(),
            limit: 10,
            harness: None,
            project_path: None,
        })
        .unwrap();
    assert!(page.items[0].text.contains("說話"));
}
#[test]
fn best_previews_and_all_highlights() {
    let f = Fixture::new();
    f.write("mixed", &["backups", "backups", "backups", "backup"]);
    f.write("both", &["tauri 簽名"]);
    f.save();
    let a = f.search("backup");
    let c = &a.cards["mixed"];
    assert_eq!(c["hits"], 4);
    assert_eq!(c["snippets"][0]["text"], "backup");
    assert_eq!(c["shownHits"], 3);
    let a = f.search("tauri 簽名");
    let c = &a.cards["both"];
    assert_eq!(c["snippets"][0]["highlights"], json!([[0, 5], [6, 12]]));
    assert_eq!(c["shownHits"], 2);
    assert_eq!(c["snippets"][0]["recordOccurrence"], 0);
}
#[test]
fn elected_tool_in_all_four_surfaces() {
    let f = Fixture::new();
    let claude = f.dir.path().join("claude");
    let codex = f.dir.path().join("codex");
    for (id, entry) in [
        ("terminal", "cli"),
        ("desktop", "claude-desktop"),
        ("one", "local-agent"),
        ("two", "local-agent"),
    ] {
        let mut msg = claude_user(id, id, None, "/test", "keyword");
        msg["entrypoint"] = entry.into();
        let root = if entry == "local-agent" {
            let body =
                claude.join(format!("local-agent-mode-sessions/account/workspace/local_{id}"));
            fs::create_dir_all(&body).unwrap();
            if id == "one" {
                fs::write(body.with_extension("json"), r#"{"userSelectedFolders":["/test"]}"#)
                    .unwrap();
            }
            body.join(".claude")
        } else {
            claude.clone()
        };
        claude_main(&root, id, &[claude_title(id, id), msg]);
    }
    codex_rollout(
        &codex,
        "2026-11-10T12-00-00",
        "codex",
        &[codex_meta("codex", "/test"), codex_user("keyword")],
    );
    let a = &f.archive;
    a.backup(
        &[
            SourceRoot { harness: Harness::ClaudeCode, root: claude },
            SourceRoot { harness: Harness::Codex, root: codex },
        ],
        &Default::default(),
    )
    .unwrap();
    let mut cursor = Default::default();
    let mut addresses = vec![];
    loop {
        let batch = a.embedding_rows(&mut cursor).unwrap();
        if batch.is_empty() {
            break;
        }
        addresses.extend(batch.into_iter().map(|row| (row.record, 0)));
    }
    for (tools, mut wanted) in [
        (json!(["cowork"]), vec!["one", "two"]),
        (json!(["claude-code"]), vec!["desktop", "terminal"]),
        (json!(["cowork", "claude-code"]), vec!["desktop", "one", "terminal", "two"]),
        (json!([]), vec!["desktop", "keyword", "one", "terminal", "two"]),
    ] {
        wanted.sort();
        let filters = json!({"harnesses":tools});
        let q = serde_json::from_value(filters.clone()).unwrap();
        assert_eq!(a.chat_counts(&q).unwrap()["matchingRoots"], wanted.len());
        let request = json!({"query":"keyword","filters":filters});
        let rows = a.chat_list(&q).unwrap();
        let search = run(a, None, request.clone());
        let passages =
            a.semantic_page(&addresses, &serde_json::from_value(request).unwrap()).unwrap();
        for items in [
            rows["items"].as_array().unwrap().clone(),
            search.cards.into_values().collect(),
            passages.into_iter().map(|(_, p)| p).collect(),
        ] {
            let mut titles = vec![];
            for item in &items {
                let name = item["title"].as_str().unwrap();
                let expected = match name {
                    "one" | "two" => "cowork",
                    "keyword" => "codex",
                    _ => "claude-code",
                };
                assert_eq!(item["tool"], expected);
                titles.push(name);
            }
            titles.sort();
            assert_eq!(titles, wanted);
        }
    }
}

#[test]
fn relevance() {
    let f = Fixture::new();
    f.write("backup plan", &["backup"]);
    f.write("second", &["backup"]);
    f.write("third", &[&"backups ".repeat(500)]);
    f.save();
    assert_eq!(
        run(&f.archive, None, json!({"query":"backup","order":"relevance"})).order,
        ["backup plan", "second", "third"]
    );
}

// Publish a v4 commit with no documents. An opener which merely accepts the old
// postings would return zero. Keep the actual derived key and watermark.
fn old_commit(root: &std::path::Path, encrypted: bool) {
    let role = vault_layout::ArtifactId::AgentHistorySearch;
    let dir = vault_layout::path(root, role);
    let index = if encrypted {
        let key = size_store::key(root).derive(vault_layout::spec(role).file_key.unwrap());
        tantivy::Index::open(
            vault_crypto::EncryptedDirectory::open_with_subkey(&dir, Arc::new(key), 1 << 20)
                .unwrap(),
        )
        .unwrap()
    } else {
        tantivy::Index::open_in_dir(&dir).unwrap()
    };
    let mut payload: Value =
        serde_json::from_str(&index.load_metas().unwrap().payload.unwrap()).unwrap();
    payload["version"] = json!(4);
    let mut writer =
        index.writer_with_num_threads::<tantivy::TantivyDocument>(1, 32 << 20).unwrap();
    writer.delete_all_documents().unwrap();
    let mut commit = writer.prepare_commit().unwrap();
    commit.set_payload(&payload.to_string());
    commit.commit().unwrap();
    writer.wait_merging_threads().unwrap();
}
#[test]
fn automatic_upgrade() {
    for encrypted in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("archive");
        let native = tmp.path().join("claude");
        let password: &[u8] = if encrypted { b"fixture" } else { b"" };
        let a = if encrypted {
            Archive::create_with_params(
                &root,
                password,
                vault_crypto::KdfParams { memory_kib: 32, iterations: 1, lanes: 1 },
            )
            .unwrap()
        } else {
            Archive::create_unencrypted(&root).unwrap()
        };
        claude_main(
            &native,
            "saved",
            &[
                claude_title("saved", "label"),
                claude_user("saved", "a", None, "/test", "说话"),
                claude_user("saved", "b", Some("a"), "/test", &"padding ".repeat(32768)),
            ],
        );
        a.backup(&[SourceRoot { harness: Harness::ClaudeCode, root: native }], &Default::default())
            .unwrap();
        drop(a);
        let semantic = root.join("derived/agent-history-search/semantic");
        fs::create_dir_all(&semantic).unwrap();
        fs::write(semantic.join("marker"), "kept").unwrap();
        for interrupted in [false, true] {
            old_commit(&root, encrypted);
            if interrupted {
                // Wait until the writer has started replacing the old files.
                // Cancellation at launch would leave a recognizable v4 commit.
                let retired = semantic.parent().unwrap().join("retiring");
                fs::write(&retired, []).unwrap();
                let (archive, store) = size_store::open(&root, encrypted);
                let a = Arc::new(archive);
                a.prepare_visible_search().unwrap();
                let started = std::time::Instant::now();
                while retired.exists() {
                    assert!(started.elapsed().as_secs() < 20, "upgrade never started");
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                a.cancel_visible_search();
                a.wait_for_search_preparation(&Default::default()).unwrap();
                let intent = store
                    .read(vault_store::Db::AgentHistoryReadModel, |tx| {
                        tx.query_one(
                            "SELECT count(*) FROM ah_meta WHERE key='initial_search_pending'",
                            (),
                            |r| Ok(r.get::<i64>(0)?),
                        )
                    })
                    .unwrap();
                assert_eq!(intent, 1);
                a.stop_jobs();
                store.close().unwrap();
            }
            let (archive, store) = size_store::open(&root, encrypted);
            let a = Arc::new(archive);
            a.prepare_visible_search().unwrap();
            let mut phases = vec![];
            let mut end = Value::Null;
            a.stream_conversations(
                None,
                &ScreenQuery::all("說話".into()),
                &Default::default(),
                |ty, p| {
                    if ty == "progress" {
                        phases.push(p["phase"].clone());
                    }
                    if ty == "finished" {
                        end = p;
                    }
                    Ok(())
                },
            )
            .unwrap();
            assert!(phases.contains(&json!("preparingIndex")), "{phases:?}");
            assert_eq!(end["hits"], 1);
            assert_eq!(end["complete"], true);
            assert_eq!(fs::read(semantic.join("marker")).unwrap(), b"kept");
            // The rebuild's thread can still hold the store for a moment after it has
            // answered its waiters and `stop_jobs`. Close the store itself, as the app
            // does, or the next open can find the archive still owned.
            a.stop_jobs();
            store.close().unwrap();
        }
    }
}
