//! Exercise both screen streams through a captured Claude transcript and its subagent.
#[allow(dead_code)]
mod support;
use agent_history::{Archive, Harness, SourceRoot, capture::BackupOptions, search::ScreenQuery};
use serde_json::{Value, json};
use support::native::*;
use vault_store::CancelToken;

#[path = "support/find_passes.rs"]
mod find_passes;
use find_passes::FindPasses;

#[test]
fn codex_find_addresses_each_displayed_reasoning_summary() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let root = tmp.path().join("codex");
    codex_rollout(
        &root,
        "2026-11-10T12-00-00",
        "thoughts",
        &[
            codex_meta("thoughts", "/project"),
            json!({"type":"response_item","payload":{"type":"reasoning","summary":[
            {"type":"summary_text","text":"first needle"},{"type":"future_summary"},
            {"type":"summary_text","text":"next needle"}],"content":[{"type":"reasoning_text","text":"raw needle"}]}}),
            json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"Reasoning",
            "summary_text":["completed needle",{"type":"summary_text","text":"last needle"}],
            "raw_content":["private needle"]}}}),
            json!({"type":"event_msg","payload":{"type":"agent_reasoning","text":"event needle"}}),
        ],
    );
    archive.backup(&[SourceRoot { harness: Harness::Codex, root }], &Default::default()).unwrap();
    let id = archive.list_sessions(&Default::default()).unwrap().items.remove(0).id;
    let window = archive
        .chat_window(&serde_json::from_value(json!({"id":id})).unwrap(), &Default::default())
        .unwrap();
    let passes = find(&archive, &id, "needle", None);
    let hits: Vec<_> = passes
        .evidence
        .iter()
        .map(|hit| {
            let ordinal = hit["address"]["ordinal"].as_u64().unwrap();
            let part = hit["part"].as_u64().unwrap() as usize;
            let row = window["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["ordinal"] == ordinal)
                .unwrap();
            assert_eq!(row["parts"][part]["kind"], "thinking");
            (ordinal, part, row["parts"][part]["text"].clone())
        })
        .collect();
    assert_eq!(passes.early, passes.evidence);
    assert_eq!(
        hits,
        [
            (1, 0, json!("first needle")),
            (1, 1, json!("next needle")),
            (2, 0, json!("completed needle")),
            (2, 1, json!("last needle")),
            (3, 0, json!("event needle")),
        ]
    );
}

#[test]
fn records_match_authored_spans_and_find_addresses_display_parts() {
    let tmp = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let root = tmp.path().join("claude");
    let cwd = "/project";
    claude_main(
        &root,
        "parent",
        &[
            claude_user("parent", "u", None, cwd, "go away go"),
            claude_reply("parent", "a", "u", cwd, "甲🙂 **NEEDLE** go go"),
            claude_tool_call("parent", "t", "a", cwd, json!({"command":"needle argument"})),
            json!({"type":"assistant","uuid":"reason","parentUuid":"t","sessionId":"parent","timestamp":TIME,
                "message":{"role":"assistant","content":[{"type":"thinking","thinking":"bluecipher"},{"type":"text","text":"redcipher"}]}}),
            claude_title("parent", "Custom umbrella"),
        ],
    );
    claude_subagent(&root, "parent", "agent-child.jsonl", "child", cwd, "descendant needle");
    a.backup(&[SourceRoot { harness: Harness::ClaudeCode, root }], &BackupOptions::default())
        .unwrap();
    let search = |q: Value, scope: Option<&str>| {
        let request: ScreenQuery = serde_json::from_value(q).unwrap();
        let mut frames = Vec::new();
        a.stream_conversations(scope, &request, &CancelToken::new(), |ty, p| {
            frames.push((ty.to_owned(), p));
            Ok(())
        })
        .unwrap();
        frames
    };
    let frames = search(json!({"query":"needle"}), None);
    assert_eq!(frames.last().unwrap().1["hits"], 3);
    assert_eq!(frames.last().unwrap().1["conversations"], 1);
    let group = &frames.iter().rev().find(|(ty, _)| ty == "groups").unwrap().1["items"][0];
    let id = group["id"].as_str().unwrap();
    let hits = search(json!({"query":"/nEe[d]+le/"}), Some(id));
    let mut passes = FindPasses::default();
    for (kind, frame) in &hits {
        passes.frame(kind, frame);
    }
    passes.verify();
    let matches = &passes.evidence;
    assert!(passes.early.iter().any(|hit| hit["role"] == "title"));
    assert!(passes.early.iter().any(|hit| hit["role"] == "agent"));
    assert_eq!(matches.len(), 4);
    let child_title = matches.iter().find(|hit| hit["role"] == "title").unwrap();
    assert!(child_title["subagentId"].is_string());
    assert_eq!(child_title["range"], json!([11, 17]));
    assert!(matches.iter().any(|m| m["subagentId"].is_string() && m["role"] == "user"));
    let assistant = matches.iter().find(|m| m["role"] == "agent").unwrap();
    assert_eq!(assistant["range"], json!([8, 14]));
    assert_eq!(assistant["address"]["nativeId"], "a");
    for (query, early, all) in [
        ("needle", 2, 4),
        ("argument", 0, 1),
        ("go", 4, 4),
        ("\"go go\"", 1, 1),
        ("bluecipher redcipher", 2, 2),
        ("/NEEDLE$/", 1, 2),
    ] {
        let passes = find(&a, id, query, None);
        assert_eq!((passes.early.len(), passes.evidence.len()), (early, all), "{query}");
    }
    for (q, count) in [
        (json!({"query":"\"go go\""}), 1),
        (json!({"query":"argument","roles":["agent"]}), 1),
        (json!({"query":"umbrella","roles":["thinking"]}), 1),
        (json!({"query":"go absent"}), 0),
        (json!({"query":"bluecipher redcipher"}), 2),
        (json!({"query":"redcipher bluecipher","roles":["agent"]}), 0),
        (json!({"query":"bluecipher","roles":["thinking"]}), 1),
        (
            json!({"query":"needle","filters":{"projectId":"/project","day":"2026-11-10","timeZone":"UTC"}}),
            3,
        ),
        (json!({"query":"needle","filters":{"day":"2026-11-09","timeZone":"UTC"}}), 0),
    ] {
        assert_eq!(search(q, None).last().unwrap().1["hits"], count);
    }
    use agent_history::archive::ConversationMark;
    a.mark_conversation(
        id,
        &ConversationMark {
            title: Some(Some("Renamed cloud".into())),
            put_away: Some(true),
            ..Default::default()
        },
        true,
    )
    .unwrap();
    let renamed = search(json!({"query":"cloud","roles":["thinking"]}), None);
    let card = &renamed.iter().find(|(ty, _)| ty == "groups").unwrap().1["items"][0];
    assert_eq!(card["id"], id);
    assert_eq!(card["archived"], true);
    assert_eq!(card["titleHit"], true);
    assert_eq!(card["snippets"], json!([]));
    assert_eq!(
        search(json!({"query":"cloud","filters":{"harnesses":["pi"]}}), None).last().unwrap().1["searchedCount"],
        0
    );
    let token = CancelToken::new();
    let re = serde_json::from_value(json!({"query":"/.*/"})).unwrap();
    let mut terminal = false;
    let err = a
        .stream_conversations(None, &re, &token, |ty, _| {
            assert_ne!(ty, "finished");
            terminal = true;
            token.cancel();
            Ok(())
        })
        .unwrap_err();
    assert!(terminal);
    assert_eq!(err.code(), "cancelled");
    let bad = serde_json::from_value(json!({"query":"/[/"})).unwrap();
    assert_eq!(
        a.stream_conversations(None, &bad, &CancelToken::new(), |_, _| Ok(())).unwrap_err().code(),
        "invalid_regex"
    );
}

#[test]
fn global_search_reports_lag_during_the_first_save() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let tmp = tempfile::tempdir().unwrap();
    let archive = Arc::new(Archive::create_unencrypted(&tmp.path().join("archive")).unwrap());
    let source = SourceRoot { harness: Harness::ClaudeCode, root: tmp.path().join("claude") };
    for id in ["first", "second"] {
        claude_main(&source.root, id, &[claude_user(id, "u", None, "/project", "needle")]);
    }
    let search = |a: &Archive, lag: u64, conversations: u64| {
        let mut frames = Vec::new();
        a.stream_conversations(
            None,
            &ScreenQuery::all("needle".into()),
            &CancelToken::new(),
            |kind, p| {
                match kind {
                    "started" => frames.push(("started", p["indexLag"].clone())),
                    "finished" => frames.push(("finished", p["conversations"].clone())),
                    _ => {}
                }
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(frames, [("started", json!(lag)), ("finished", json!(conversations))]);
    };
    let reader = archive.clone();
    let files = Arc::new(AtomicUsize::new(0));
    let observed = files.clone();
    let options = BackupOptions {
        progress: Some(Arc::new(move |event| {
            // Hold the next file so the publication deadline expires during capture.
            if event.phase == "file_found" && observed.fetch_add(1, Ordering::Relaxed) == 1 {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
                while reader.chat_counts(&Default::default()).unwrap()["savedRoots"] != 1
                    && std::time::Instant::now() < deadline
                {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                search(&reader, 1, 0);
            }
        })),
        ..Default::default()
    };
    archive.backup(&[source], &options).unwrap();
    assert_eq!(files.load(Ordering::Relaxed), 2);
    search(&archive, 0, 2);
}

#[test]
fn global_search_keeps_the_last_commit_during_backup_and_invalidates_a_trashed_card() {
    use agent_history::archive::ConversationMark;
    use std::sync::Arc;
    let tmp = tempfile::tempdir().unwrap();
    let archive = Arc::new(Archive::create_unencrypted(&tmp.path().join("archive")).unwrap());
    let root = tmp.path().join("claude");
    let source = SourceRoot { harness: Harness::ClaudeCode, root: root.clone() };
    let add = |n| {
        let id = format!("00000000-0000-4000-8000-{n:012}");
        let title = if n == 130 { "amber needle" } else { "Experiment" };
        let text = if n < 128 || n == 131 { "amber needle" } else { "question" };
        let mut rows = vec![claude_user(&id, "u", None, "/bench", text), claude_title(&id, title)];
        if n == 128 {
            rows.push(claude_tool_call(&id, "t", "u", "/bench", json!({"command":"amber needle"})))
        }
        if n == 129 {
            claude_subagent(&root, &id, "agent-child.jsonl", "child", "/bench", "amber needle");
        }
        claude_main(&root, &id, &rows);
    };
    for n in 0..131 {
        add(n);
    }
    archive.backup(std::slice::from_ref(&source), &BackupOptions::default()).unwrap();
    fn count(a: &Archive, q: ScreenQuery) -> Value {
        let mut result = None;
        a.stream_conversations(None, &q, &CancelToken::new(), |ty, p| {
            if ty == "finished" {
                result = Some(p)
            }
            Ok(())
        })
        .unwrap();
        result.unwrap()
    }
    let query = || ScreenQuery::all("\"amber needle\"".into());
    let scoped = count(
        &archive,
        serde_json::from_value(
            json!({"query":"\"amber needle\"","roles":["agent","user","thinking"]}),
        )
        .unwrap(),
    );
    // The child assignment contributes only its title. The Bash command belongs to the agent.
    assert_eq!(scoped["hits"], 131);
    add(131);
    let previous = archive.clone();
    let observed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = observed.clone();
    archive
        .backup(
            &[source],
            &BackupOptions {
                progress: Some(Arc::new(move |p| {
                    if p.phase == "index" {
                        let end = count(&previous, query());
                        assert_eq!(end["hits"], 131);
                        assert_eq!(end["conversations"], 131);
                        assert_eq!(end["indexLag"], 1);
                        flag.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                })),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(observed.load(std::sync::atomic::Ordering::SeqCst));
    let end = count(&archive, query());
    assert_eq!(end["hits"], 132);
    assert_eq!(end["indexLag"], 0);
    let mut marked = false;
    let error = archive
        .stream_conversations(None, &query(), &CancelToken::new(), |ty, p| {
            if ty == "groups" && !marked {
                archive.mark_conversation(
                    p["items"][0]["id"].as_str().unwrap(),
                    &ConversationMark { trash: Some(true), ..Default::default() },
                    true,
                )?;
                marked = true;
            }
            assert_ne!(ty, "finished");
            Ok(())
        })
        .unwrap_err();
    assert_eq!(error.code(), "stale_cursor");
    assert_eq!(count(&archive, query())["conversations"], 131);
    assert_eq!(
        count(
            &archive,
            serde_json::from_value(
                json!({"query":"\"amber needle\"","filters":{"flags":["trash"]}})
            )
            .unwrap()
        )["hits"],
        1
    );
}

#[test]
fn records_searches_current_deepseek_generation_and_find_reads_codex_tool_output() {
    let t = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    let deep = t.path().join("deep");
    deepseek_generations(
        &deep,
        "11111111-1111-4111-8111-111111111111",
        "/bench",
        "generationneedle",
    );
    let codex = t.path().join("codex");
    let thread = "22222222-2222-4222-8222-222222222222";
    codex_rollout(
        &codex,
        "2026-11-10T12-00-00",
        thread,
        &[
            codex_meta(thread, "/bench"),
            codex_user("test command"),
            json!({"timestamp":TIME,"type":"response_item","payload":{"type":"function_call_output","call_id":"c","output":"a tool's ToolNeedle"}}),
        ],
    );
    a.backup(
        &[
            SourceRoot { harness: Harness::Deepseek, root: deep },
            SourceRoot { harness: Harness::Codex, root: codex },
        ],
        &Default::default(),
    )
    .unwrap();
    {
        let (word, role, harness) = ("generationneedle", "user", "deepseek");
        let q = serde_json::from_value(
            json!({"query":word,"roles":[role],"filters":{"harnesses":[harness]}}),
        )
        .unwrap();
        let mut body = None;
        a.stream_conversations(None, &q, &CancelToken::new(), |ty, p| {
            if ty == "groups" {
                let card = &p["items"][0];
                assert_eq!(card["harness"], harness);
                body = Some(card["snippets"].as_array().unwrap().len());
                assert_eq!(card["snippets"][0]["role"], role);
                assert_eq!(card["hits"].as_u64().unwrap(), 1 + u64::from(card["titleHit"] == true));
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(body, Some(1), "exactly one producing generation for {word}");
    }
    let id = a
        .list_sessions(&Default::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| s.harness == Harness::Codex)
        .unwrap()
        .id;
    for scope in [None, Some(id.as_str())] {
        let mut progress = false;
        a.stream_conversations(
            scope,
            &ScreenQuery::all("toolneedle".into()),
            &Default::default(),
            |ty, p| {
                if ty == "progress" {
                    progress = true;
                }
                if ty == "matches" {
                    assert!(progress);
                    assert_eq!(p["items"][0]["part"], 0);
                    assert_eq!(p["items"][0]["address"]["ordinal"], 2);
                }
                if ty == "finished" {
                    assert_eq!(p["hits"], u64::from(scope.is_some()));
                }
                Ok(())
            },
        )
        .unwrap();
    }
}

#[test]
fn an_open_stream_keeps_its_snippets_while_find_reads_the_new_revision() {
    use std::sync::Arc;
    let tmp = tempfile::tempdir().unwrap();
    let a = Arc::new(Archive::create_unencrypted(&tmp.path().join("archive")).unwrap());
    let source = SourceRoot { harness: Harness::ClaudeCode, root: tmp.path().join("claude") };
    let write = |body: &str| {
        claude_main(
            &source.root,
            "switch",
            &[
                claude_user("switch", "u", None, "/bench", "question"),
                claude_reply("switch", "a", "u", "/bench", body),
                claude_title("switch", "Pinned card"),
            ],
        )
    };
    write("beforecommit");
    a.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
    let id =
        a.chat_list(&Default::default()).unwrap()["items"][0]["id"].as_str().unwrap().to_owned();
    let mut checked = false;
    a.stream_conversations(
        None,
        &ScreenQuery::all("beforecommit".into()),
        &CancelToken::new(),
        |ty, p| {
            if ty == "started" {
                write("aftercommit");
                let owner = a.clone();
                let id = id.clone();
                a.backup(
                    std::slice::from_ref(&source),
                    &BackupOptions {
                        progress: Some(Arc::new(move |p| {
                            if p.phase == "index" {
                                let mut matched = false;
                                owner
                                    .stream_conversations(
                                        Some(&id),
                                        &ScreenQuery::all("aftercommit".into()),
                                        &Default::default(),
                                        |ty, p| {
                                            if ty == "finished" {
                                                assert_eq!(p["hits"], 1);
                                                matched = true
                                            }
                                            Ok(())
                                        },
                                    )
                                    .unwrap();
                                assert!(matched);
                            }
                        })),
                        ..Default::default()
                    },
                )?;
            } else if ty == "groups" {
                assert_eq!(p["items"][0]["snippets"][0]["text"], "beforecommit");
                checked = true;
            } else if ty == "finished" {
                assert_eq!(p["hits"], 1);
            }
            Ok(())
        },
    )
    .unwrap();
    assert!(checked);
}

#[test]
fn a_pi_hit_outside_the_default_leaf_opens_at_its_record() {
    use support::fixtures::{SHARED_ID, jsonl, pi_message};
    let t = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    let root = t.path().join("pi");
    let sessions = root.join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(
        sessions.join("tree.jsonl"),
        jsonl(&[
            json!({"type":"session","version":3,"id":SHARED_ID,"timestamp":TIME,"cwd":"/fixture"}),
            pi_message("prompt", None, "user", "question"),
            pi_message("old", Some("prompt"), "assistant", "earlierneedle"),
            pi_message("new", Some("prompt"), "assistant", "current answer"),
        ]),
    )
    .unwrap();
    a.backup(&[SourceRoot { harness: Harness::Pi, root }], &Default::default()).unwrap();
    let mut address = None;
    a.stream_conversations(
        None,
        &ScreenQuery::all("earlierneedle".into()),
        &Default::default(),
        |ty, p| {
            if ty == "groups" {
                address = Some(p["items"][0]["snippets"][0]["address"].clone());
            }
            Ok(())
        },
    )
    .unwrap();
    let address = address.unwrap();
    assert_eq!(address["ordinal"], 2);
    let window=serde_json::from_value(json!({"id":address["conversationId"],"publication":address["publication"],"branch":address["sourceId"],"leaf":address["ordinal"],
        "anchor":{"kind":"record","sourceId":address["sourceId"],"ordinal":address["ordinal"]},"before":0,"limit":1})).unwrap();
    let page = a.chat_window(&window, &Default::default()).unwrap();
    assert_eq!(page["rows"][0]["nativeId"], "old");
    assert_eq!(page["rows"][0]["parts"][0]["text"], "earlierneedle");
}

fn find(a: &Archive, id: &str, word: &str, leaf: Option<u64>) -> FindPasses {
    let mut passes = FindPasses::default();
    let mut q = ScreenQuery::all(word.into());
    q.find_leaf = leaf;
    a.stream_conversations(Some(id), &q, &Default::default(), |kind, p| {
        passes.frame(kind, &p);
        Ok(())
    })
    .unwrap();
    passes.verify();
    passes
}

#[test]
fn find_positions_agree_across_harnesses_and_query_modes() {
    use support::fixtures::{Fixture, PRIVATE_TEXT};
    let tmp = tempfile::tempdir().unwrap();
    let fixture = Fixture::four_harnesses(tmp.path());
    let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let roots = fixture
        .roots
        .into_iter()
        .map(|(name, root)| SourceRoot { harness: name.parse().unwrap(), root })
        .collect::<Vec<_>>();
    archive.backup(&roots, &Default::default()).unwrap();
    for session in archive.list_sessions(&Default::default()).unwrap().items {
        for query in [
            PRIVATE_TEXT,
            "sharedprojectneedle",
            "branchalphaneedle",
            "codexreplyneedle",
            "uniquedeepseekneedle",
            "/needle$/",
            &format!("\"{PRIVATE_TEXT} sharedprojectneedle\""),
        ] {
            let hits = find(&archive, &session.id, query, None);
            assert!(
                hits.evidence
                    .iter()
                    .filter(|v| v["role"] != "tool")
                    .all(|v| hits.early.contains(v)),
                "{:?} {query}",
                session.harness
            );
            if query == PRIVATE_TEXT {
                assert!(!hits.early.is_empty());
            }
        }
    }
}

#[test]
fn find_follows_mirrors_and_the_requested_pi_leaf_in_both_passes() {
    use support::fixtures::{jsonl, pi_message};
    let t = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    let pi = t.path().join("pi");
    std::fs::create_dir_all(pi.join("sessions")).unwrap();
    std::fs::write(
        pi.join("sessions/p.jsonl"),
        jsonl(&[
            json!({"type":"session","id":"p","version":3,"cwd":"/p"}),
            pi_message("q", None, "user", "shared shared"),
            pi_message("old", Some("q"), "assistant", "old shared"),
            pi_message("new", Some("q"), "assistant", "new shared"),
        ]),
    )
    .unwrap();
    let codex = t.path().join("codex");
    codex_rollout(
        &codex,
        "2026-11-10T12-00-00",
        "c",
        &[
            codex_meta("c", "/p"),
            codex_user("shared shared"),
            json!({"type":"event_msg","payload":{"type":"user_message","message":"shared shared"}}),
            json!({"type":"response_item","payload":{"type":"function_call_output","output":"cold shared"}}),
        ],
    );
    a.backup(
        &[
            SourceRoot { harness: Harness::Pi, root: pi },
            SourceRoot { harness: Harness::Codex, root: codex },
        ],
        &Default::default(),
    )
    .unwrap();
    for session in a.list_sessions(&Default::default()).unwrap().items {
        for q in ["shared", "/sh[a-z]+/", "\"shared shared\""] {
            for leaf in
                if session.harness == Harness::Pi { vec![None, Some(2)] } else { vec![None] }
            {
                let hits = find(&a, &session.id, q, leaf);
                assert!(!hits.early.is_empty());
                let said: Vec<_> = hits.evidence.iter().filter(|v| v["role"] != "tool").collect();
                assert!(hits.early.iter().eq(said));
                if q == "shared" {
                    if session.harness == Harness::Pi {
                        assert_eq!(hits.early.len(), 3);
                        assert_eq!(
                            hits.early[2]["address"]["nativeId"],
                            if leaf.is_some() { "old" } else { "new" }
                        );
                    } else {
                        assert_eq!(hits.early.len(), 2);
                        assert_eq!(hits.evidence.len(), 3);
                    }
                }
            }
        }
    }
}

#[test]
fn mixed_parts_emit_only_matches_with_provable_ranges_and_snippets() {
    let t = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    let root = t.path().join("claude");
    let prompt = format!(
        "<system-reminder>privatecontext</system-reminder>edge {} middle sound {} last",
        "界".repeat(45),
        "x".repeat(75)
    );
    let command = format!("echo {} shellword {}", "p".repeat(45), "s".repeat(70));
    claude_main(
        &root,
        "mixed",
        &[
            claude_user("mixed", "u", None, "/bench", &prompt),
            claude_tool_call(
                "mixed",
                "shell",
                "u",
                "/bench",
                json!({"command":command,"workdir":"colddirectory"}),
            ),
        ],
    );
    a.backup(&[SourceRoot { harness: Harness::ClaudeCode, root }], &Default::default()).unwrap();
    let id = a.list_sessions(&Default::default()).unwrap().items.remove(0).id;
    for (query, early, scan) in [
        ("middle", 1, 1),
        ("\"middle sound\"", 1, 1),
        ("edge", 0, 1),
        ("/^edge/", 0, 0),
        ("/middle/", 0, 1),
        ("middle privatecontext", 0, 2),
        ("privatecontext", 0, 1),
        ("shellword", 1, 1),
        ("colddirectory", 0, 1),
    ] {
        let passes = find(&a, &id, query, None);
        assert_eq!((passes.early.len(), passes.evidence.len()), (early, scan), "{query}");
    }
}

#[test]
fn inherited_prefixes_use_source_order_and_exclude_the_abandoned_suffix() {
    let t = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    let root = t.path().join("codex");
    let thread = support::fixtures::SHARED_ID;
    let base =
        [codex_meta(thread, "/p"), codex_user("visible common"), codex_user("abandoned common")];
    let mut meta = codex_meta_at(thread, "/p", "2026-11-10T13:00:00Z");
    meta["payload"]["history_base"] = json!({"thread_id":thread,"end_ordinal_exclusive":2,
        "end_byte_offset":support::fixtures::jsonl(&base[..2]).len()});
    codex_rollout(&root, "2026-11-10T12-00-00", thread, &base);
    codex_rollout(
        &root,
        "2026-11-10T13-00-00",
        &format!("{thread}_22222222-2222-4222-8222-222222222222"),
        &[meta, codex_user_at("2026-11-10T13:00:01Z", "replacement common")],
    );
    a.backup(&[SourceRoot { harness: Harness::Codex, root }], &Default::default()).unwrap();
    let id = a.list_sessions(&Default::default()).unwrap().items.remove(0).id;
    let hits = find(&a, &id, "common", None);
    assert_eq!(hits.early, hits.evidence);
    assert_eq!(hits.early.len(), 2);
    assert_eq!(hits.early[0]["text"], "visible common");
    assert_eq!(hits.early[1]["text"], "replacement common");
    assert_ne!(hits.early[0]["address"]["sourceId"], hits.early[1]["address"]["sourceId"]);
    assert!(find(&a, &id, "abandoned", None).evidence.is_empty());
}
