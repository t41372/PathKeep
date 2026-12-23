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

/// A one-word search takes its counts from the index and reads only the records its snippets
/// show; a one-word phrase reads every record that holds the word. Both must give the same cards
/// and totals. Ways they could differ: the word several times in one record, or in another case;
/// in two roles of one record, with one role left out; only in a tool call; in the card's title
/// and a subagent's; in more than three records, where the snippets are the first three in
/// reading order (root before subagent, records in order, a continuation after what it
/// inherits); a re-capture that replaced a conversation's records; the Kelvin sign; a word long
/// enough that the index hashes it; a trashed conversation; the harness filter.
#[test]
fn one_word_counts_from_the_index_equal_reading_every_record() {
    use agent_history::archive::ConversationMark;
    use std::collections::HashMap;
    let t = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    let claude = t.path().join("claude");
    let codex = t.path().join("codex");
    let cwd = "/p";
    let long = "w".repeat(140);
    let main = "00000000-0000-4000-8000-000000000001";
    let mut rows = vec![
        claude_user(main, "u1", None, cwd, "alpha beta"),
        claude_reply(main, "a1", "u1", cwd, "**alpha** and"),
        claude_tool_call(main, "t1", "a1", cwd, json!({"command":"alpha in a tool"})),
        json!({"type":"assistant","uuid":"r1","parentUuid":"t1","sessionId":main,"timestamp":TIME,
            "message":{"role":"assistant","content":[{"type":"thinking","thinking":"alpha thought"},
            {"type":"text","text":"alpha said gamma"}]}}),
        claude_title(main, "Alpha plan"),
    ];
    let mut parent = "r1".to_owned();
    for i in 0..4 {
        let uuid = format!("u{}", i + 2);
        rows.push(claude_user(
            main,
            &uuid,
            Some(&parent),
            cwd,
            &format!("alpha again {i} Alpha ALPHA `alpha` \u{212A}appa {long}"),
        ));
        parent = uuid;
    }
    claude_main(&claude, main, &rows);
    claude_subagent(&claude, main, "agent-child.jsonl", "child", cwd, "alpha from the child kappa");
    let trashed = "00000000-0000-4000-8000-000000000002";
    claude_main(&claude, trashed, &[claude_user(trashed, "u", None, cwd, "alpha rubbishbin")]);
    let grown = "00000000-0000-4000-8000-000000000003";
    let mut grown_rows = vec![
        claude_user(grown, "u", None, cwd, "alpha before"),
        claude_reply(grown, "a", "u", cwd, "gamma"),
    ];
    claude_main(&claude, grown, &grown_rows);
    let thread = support::fixtures::SHARED_ID;
    let base = [
        codex_meta(thread, cwd),
        codex_user("visible alpha"),
        codex_user("abandoned alpha"),
        codex_user("alpha alpha after"),
    ];
    let mut meta = codex_meta_at(thread, cwd, "2026-11-10T13:00:00Z");
    meta["payload"]["history_base"] = json!({"thread_id":thread,"end_ordinal_exclusive":2,
        "end_byte_offset":support::fixtures::jsonl(&base[..2]).len()});
    codex_rollout(&codex, "2026-11-10T12-00-00", thread, &base);
    codex_rollout(
        &codex,
        "2026-11-10T13-00-00",
        &format!("{thread}_22222222-2222-4222-8222-222222222222"),
        &[meta, codex_user_at("2026-11-10T13:00:01Z", "replacement alpha kappa")],
    );
    codex_rollout(
        &codex,
        "2026-11-10T14-00-00",
        "33333333-3333-4333-8333-333333333333",
        &[codex_meta("33333333-3333-4333-8333-333333333333", cwd), codex_user("nothing here")],
    );
    let roots = [
        SourceRoot { harness: Harness::ClaudeCode, root: claude.clone() },
        SourceRoot { harness: Harness::Codex, root: codex },
    ];
    a.backup(&roots, &BackupOptions::default()).unwrap();
    grown_rows.push(claude_user(grown, "u2", Some("a"), cwd, "alpha after alpha"));
    grown_rows[0] = claude_user(grown, "u", None, cwd, "replaced before");
    claude_main(&claude, grown, &grown_rows);
    a.backup(&roots, &BackupOptions::default()).unwrap();

    let run = |q: Value| {
        let request: ScreenQuery = serde_json::from_value(q).unwrap();
        let (mut order, mut cards, mut end) = (Vec::new(), HashMap::new(), None);
        a.stream_conversations(None, &request, &CancelToken::new(), |ty, p| {
            match ty {
                "groups" => {
                    for card in p["items"].as_array().unwrap() {
                        let id = card["id"].as_str().unwrap().to_owned();
                        if !cards.contains_key(&id) {
                            order.push(id.clone());
                        }
                        cards.insert(id, card.clone());
                    }
                }
                "finished" => end = Some(p),
                _ => {}
            }
            Ok(())
        })
        .unwrap();
        (order, cards, end.unwrap())
    };
    let trash_id = run(json!({"query":"rubbishbin"})).0.remove(0);
    a.mark_conversation(
        &trash_id,
        &ConversationMark { trash: Some(true), ..Default::default() },
        true,
    )
    .unwrap();

    let all = json!(["user", "agent", "thinking"]);
    let (_, cards, end) = run(json!({"query":"alpha","roles":all}));
    // The fixture holds what the list above names.
    let first = &cards[&run(json!({"query":"plan"})).0[0]];
    let snippets = first["snippets"].as_array().unwrap();
    let ordinals: Vec<_> = snippets.iter().map(|s| &s["address"]["ordinal"]).collect();
    assert_eq!(snippets.len(), 3);
    assert!(ordinals[0] != ordinals[1] && ordinals[1] != ordinals[2], "{snippets:?}");
    assert!(first["titleHit"].as_bool().unwrap());
    assert!(first["hits"].as_u64().unwrap() > 10);
    assert_eq!(end["conversations"], 3);
    for word in ["alpha", "kappa", long.as_str(), "gamma", "child", "plan", "before", "absentword"]
    {
        for roles in
            [all.clone(), json!(["user"]), json!(["agent", "thinking"]), json!(["thinking"])]
        {
            for filters in [json!({}), json!({"harnesses":["codex"]}), json!({"flags":["trash"]})] {
                let mut one = run(json!({"query":word,"roles":roles,"filters":filters}));
                let mut phrase =
                    run(json!({"query":format!("\"{word}\""),"roles":roles,"filters":filters}));
                // Only an unquoted dictionary word can start a spelling retry.
                // On this corpus it finds no neighbours. Counts and cards still agree.
                let retried = one.0.is_empty() && word != long;
                assert_eq!(
                    one.2.as_object_mut().unwrap().remove("similarSpellings"),
                    Some(json!(retried))
                );
                assert_eq!(
                    phrase.2.as_object_mut().unwrap().remove("similarSpellings"),
                    Some(json!(false))
                );
                assert_eq!(one, phrase, "{word} {roles} {filters}");
            }
        }
    }
}

/// Several words without quotes count from the index too: a record matches when its parts in the
/// selected roles hold every word, and its matches are those words' occurrences there (the title
/// counts the same way). Only the records the snippets show are read. Ways the index could
/// differ from reading every record: a record holding only some of the words; the words in two
/// records of one conversation; in two roles of one record (the reasoning and the reply), with
/// one of the roles left out; one of them only in a tool's arguments, which aren't searched, or
/// both in a shell command, which is what the agent said; a word several times, in another
/// case; more than three records holding them, where the snippets are the first in reading order
/// (root before subagent); the title holding them all, or only one; a re-capture that replaced a
/// record, and a record appended, the second backup's records in another index segment; a word
/// long enough that
/// the index hashes it; the words in another order or one of them twice; a trashed
/// conversation; the harness filter. A phrase of the same words reads the records holding all
/// of them and keeps only those where they stand side by side in one part.
#[test]
fn several_words_count_from_the_index_like_reading_every_record() {
    let t = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    let claude = t.path().join("claude");
    let codex = t.path().join("codex");
    let cwd = "/p";
    let long = "w".repeat(140);
    let main = "00000000-0000-4000-8000-000000000001";
    let mut rows = vec![
        claude_title(main, "Alpha gamma plan"),
        claude_user(main, "u1", None, cwd, "alpha beta"),
        claude_reply(main, "a1", "u1", cwd, "gamma alone"),
        json!({"type":"assistant","uuid":"g1","parentUuid":"a1","sessionId":main,"timestamp":TIME,
            "message":{"role":"assistant","content":[{"type":"tool_use","id":"call-g1",
            "name":"Grep","input":{"pattern":"alpha gamma grep"}}]}}),
        claude_tool_call(main, "t1", "g1", cwd, json!({"command":"alpha gamma tool"})),
        json!({"type":"assistant","uuid":"r1","parentUuid":"t1","sessionId":main,"timestamp":TIME,
            "message":{"role":"assistant","content":[{"type":"thinking","thinking":"alpha thought"},
            {"type":"text","text":"gamma said"}]}}),
    ];
    let mut parent = "r1".to_owned();
    let last = format!("Gamma alpha {long}");
    for (i, text) in ["alpha gamma Alpha", "gamma ALPHA alpha", "alpha, gamma.", last.as_str()]
        .iter()
        .enumerate()
    {
        let uuid = format!("u{}", i + 2);
        rows.push(claude_user(main, &uuid, Some(&parent), cwd, text));
        parent = uuid;
    }
    claude_main(&claude, main, &rows);
    claude_subagent(&claude, main, "agent-child.jsonl", "child", cwd, "alpha gamma from the child");
    let trashed = "00000000-0000-4000-8000-000000000002";
    claude_main(
        &claude,
        trashed,
        &[claude_user(trashed, "u", None, cwd, "rubbishbin alpha gamma")],
    );
    let grown = "00000000-0000-4000-8000-000000000003";
    let mut grown_rows = vec![
        claude_user(grown, "u", None, cwd, "grown alpha gamma before"),
        claude_reply(grown, "a", "u", cwd, "gamma"),
    ];
    claude_main(&claude, grown, &grown_rows);
    let thread = "33333333-3333-4333-8333-333333333333";
    codex_rollout(
        &codex,
        "2026-11-10T14-00-00",
        thread,
        &[
            codex_meta(thread, cwd),
            codex_user("codex alpha only"),
            codex_user("gamma only"),
            codex_user("gamma and alpha"),
        ],
    );
    let roots = [
        SourceRoot { harness: Harness::ClaudeCode, root: claude.clone() },
        SourceRoot { harness: Harness::Codex, root: codex },
    ];
    a.backup(&roots, &BackupOptions::default()).unwrap();
    grown_rows[0] = claude_user(grown, "u", None, cwd, "grown before");
    grown_rows.push(claude_user(grown, "u2", Some("a"), cwd, "gamma after alpha"));
    claude_main(&claude, grown, &grown_rows);
    rows.push(claude_reply(main, "a6", "u5", cwd, "the end"));
    claude_main(&claude, main, &rows);
    a.backup(&roots, &BackupOptions::default()).unwrap();

    let run = |query: &str, roles: Value, filters: Value| cards(&a, query, roles, filters);
    trash_first(&a, "rubbishbin");

    let all = json!(["user", "agent", "thinking"]);
    let s =
        |role: &str, text: &str, occurrence: u64| (role.to_owned(), text.to_owned(), occurrence);
    // The title's two words come first, then the shell command's; the reasoning and the reply
    // of one record together hold both words; the subagent's title (its prompt) holds both; the
    // tool's arguments, the first two records and the replaced record don't count.
    let main_card = (
        "Alpha gamma plan".to_owned(),
        18,
        true,
        vec![
            s("agent", "alpha gamma tool", 3),
            s("thinking", "alpha thought", 5),
            s("user", "alpha gamma Alpha", 7),
        ],
    );
    let codex_card =
        ("codex alpha only".to_owned(), 2, false, vec![s("user", "gamma and alpha", 1)]);
    let grown_card = ("grown before".to_owned(), 2, false, vec![s("user", "gamma after alpha", 1)]);
    let expected = (vec![main_card, codex_card.clone(), grown_card], 3, 22);
    for query in ["alpha gamma", "gamma alpha", "gamma alpha alpha"] {
        assert_eq!(run(query, all.clone(), json!({})), expected, "{query}");
    }
    let user_only = run("alpha gamma", json!(["user"]), json!({}));
    assert_eq!(user_only.0[0].1, 14, "{user_only:?}");
    assert_eq!(
        user_only.0[0].3,
        vec![
            s("user", "alpha gamma Alpha", 3),
            s("user", "gamma ALPHA alpha", 6),
            s("user", "alpha, gamma.", 9)
        ],
    );
    assert_eq!((user_only.1, user_only.2), (3, 18));
    // One record's words in two roles: with one left out, that record doesn't match.
    let command = vec![s("agent", "alpha gamma tool", 3)];
    assert_eq!(
        run("alpha gamma", json!(["agent"]), json!({})),
        (vec![("Alpha gamma plan".to_owned(), 6, true, command.clone())], 1, 6),
    );
    assert_eq!(
        run("alpha gamma", json!(["thinking"]), json!({})),
        (vec![("Alpha gamma plan".to_owned(), 4, true, vec![])], 1, 4),
    );
    let mut both = command;
    both.push(s("thinking", "alpha thought", 5));
    assert_eq!(
        run("alpha gamma", json!(["agent", "thinking"]), json!({})),
        (vec![("Alpha gamma plan".to_owned(), 8, true, both)], 1, 8),
    );
    // Words in two records only, or in the title and a record: nothing.
    assert_eq!(run("beta gamma", all.clone(), json!({})), (vec![], 0, 0));
    assert_eq!(run("plan alone", all.clone(), json!({})), (vec![], 0, 0));
    assert_eq!(run("gamma grep", all.clone(), json!({})), (vec![], 0, 0));
    let hashed = run(&format!("alpha {long}"), all.clone(), json!({}));
    assert_eq!(
        (hashed.0.len(), hashed.0[0].1, hashed.0[0].2, hashed.1, hashed.2),
        (1, 2, false, 1, 2)
    );
    assert_eq!(
        run("alpha gamma", all.clone(), json!({"harnesses":["codex"]})),
        (vec![codex_card], 1, 2)
    );
    let trash = run("alpha gamma", all.clone(), json!({"flags":["trash"]}));
    assert_eq!((trash.0.len(), trash.0[0].1, trash.1, trash.2), (1, 4, 1, 4), "{trash:?}");
    // The phrase: side by side in the two titles, the shell command and two records.
    let phrase = run("\"alpha gamma\"", all.clone(), json!({}));
    let shown = vec![
        s("agent", "alpha gamma tool", 2),
        s("user", "alpha gamma Alpha", 3),
        s("user", "alpha, gamma.", 4),
    ];
    assert_eq!(phrase, (vec![("Alpha gamma plan".to_owned(), 5, true, shown)], 1, 5));
}

/// A phrase counts from the words' positions in the index: its words stand at consecutive
/// positions of one role's field, and the index leaves a gap between two parts in one field.
/// The first three records holding it in a source are read for the snippets, so the cases below
/// come after three records that hold every phrase searched, where only the index counts them.
/// Ways the index could differ from reading every record, where a phrase is its words side by
/// side in one part: the words at the end of one text block and the start of the next block of
/// the same reply; in the reasoning and the reply of one record, where a count over both fields
/// would put them side by side; a record holding the phrase in both, with one of the roles left
/// out; a phrase twice in a part, and overlapping itself (`alpha alpha` in three alphas, and
/// `alpha gamma alpha` once in `alpha gamma alpha gamma`, where its first two words stand
/// twice); the words in the other order, or with a word between them; punctuation and case
/// around them; a Markdown reply, and a paragraph break between the words; one of them only in
/// a tool's arguments, which aren't searched, or both in a shell command, which is what the
/// agent said; Chinese characters, each its own word; the Kelvin sign; a word the index hashes;
/// a re-capture that replaced a record holding the phrase and appended another in a new index
/// segment. Read the usual way: the title, a phrase only the title holds, the subagent's title,
/// a trashed conversation, the harness filter.
#[test]
fn phrases_count_from_the_index_like_reading_every_record() {
    let t = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    let claude = t.path().join("claude");
    let codex = t.path().join("codex");
    let cwd = "/p";
    let long = "w".repeat(140);
    // Holds `alpha gamma` twice and each other phrase searched below once.
    let filler = "alpha gamma alpha 搜尋中文 kelvin gamma block alpha gamma grep alpha alpha";
    let hashed = format!("alpha {long}");
    let prompts = |session: &str, parent: Option<&str>, texts: &[&str]| -> Vec<Value> {
        let mut parent = parent.map(str::to_owned);
        let mut rows = vec![];
        for (i, text) in texts.iter().enumerate() {
            let uuid = format!("{}-p{i}", &session[..8]);
            rows.push(claude_user(session, &uuid, parent.as_deref(), cwd, text));
            parent = Some(uuid);
        }
        rows
    };

    let main = "00000000-0000-4000-8000-000000000001";
    let mut rows = vec![claude_title(main, "Alpha gamma plan")];
    rows.extend(prompts(main, None, &["alpha gamma alpha gamma"]));
    rows.push(claude_tool_call(
        main,
        "t1",
        "00000000-p0",
        cwd,
        json!({"command":"alpha gamma tool"}),
    ));
    claude_main(&claude, main, &rows);
    claude_subagent(&claude, main, "agent-child.jsonl", "child", cwd, "alpha gamma from the child");

    let counted = "00000000-0000-4000-8000-000000000004";
    let blocks = |uuid: &str, parent: &str, content: Value| {
        json!({"type":"assistant","uuid":uuid,"parentUuid":parent,"sessionId":counted,
            "timestamp":TIME,"message":{"role":"assistant","content":content}})
    };
    let mut rows = vec![claude_title(counted, "Counted")];
    rows.extend(prompts(counted, None, &[filler, filler, filler, &hashed, &hashed, &hashed]));
    let mut more = vec![
        blocks(
            "a1",
            "00000000-p5",
            json!([{"type":"text","text":"first block alpha"},
                {"type":"text","text":"gamma second block"}]),
        ),
        blocks(
            "r1",
            "a1",
            json!([{"type":"thinking","thinking":"alpha"},{"type":"text","text":"said gamma"}]),
        ),
        blocks(
            "g1",
            "r1",
            json!([{"type":"tool_use","id":"call-g1","name":"Grep",
                "input":{"pattern":"alpha gamma grep"}}]),
        ),
        claude_tool_call(counted, "t1", "g1", cwd, json!({"command":"alpha gamma tool"})),
        claude_reply(counted, "a2", "t1", cwd, "**alpha** gamma"),
        claude_reply(counted, "a3", "a2", cwd, "ends alpha\n\ngamma begins"),
        blocks(
            "th",
            "a3",
            json!([{"type":"thinking","thinking":"alpha gamma thought"},
                {"type":"text","text":"and alpha gamma"}]),
        ),
    ];
    let mut parent = "th".to_owned();
    for (i, text) in [
        "Alpha, GAMMA.",
        "alpha beta gamma",
        "gamma alpha",
        "alpha alpha alpha",
        hashed.as_str(),
        "我們來搜尋中文詞",
        "\u{212A}elvin gamma",
        "alpha gamma alpha gamma",
    ]
    .iter()
    .enumerate()
    {
        let uuid = format!("u{}", i + 2);
        more.push(claude_user(counted, &uuid, Some(&parent), cwd, text));
        parent = uuid;
    }
    rows.extend(more);
    claude_main(&claude, counted, &rows);

    let grown = "00000000-0000-4000-8000-000000000003";
    let mut grown_rows = vec![claude_title(grown, "Grown")];
    grown_rows.extend(prompts(grown, None, &[filler, filler, filler, "grown alpha gamma before"]));
    grown_rows.push(claude_reply(grown, "a", "00000000-p3", cwd, "gamma"));
    claude_main(&claude, grown, &grown_rows);
    let trashed = "00000000-0000-4000-8000-000000000002";
    claude_main(
        &claude,
        trashed,
        &[claude_user(trashed, "u", None, cwd, "rubbishbin alpha gamma")],
    );
    let thread = "33333333-3333-4333-8333-333333333333";
    codex_rollout(
        &codex,
        "2026-11-10T14-00-00",
        thread,
        &[codex_meta(thread, cwd), codex_user("gamma and alpha"), codex_user("alpha gamma codex")],
    );
    let roots = [
        SourceRoot { harness: Harness::ClaudeCode, root: claude.clone() },
        SourceRoot { harness: Harness::Codex, root: codex },
    ];
    a.backup(&roots, &BackupOptions::default()).unwrap();
    grown_rows[4] = claude_user(grown, "00000000-p3", Some("00000000-p2"), cwd, "grown before");
    grown_rows.push(claude_user(grown, "u2", Some("a"), cwd, "alpha gamma after"));
    claude_main(&claude, grown, &grown_rows);
    a.backup(&roots, &BackupOptions::default()).unwrap();
    trash_first(&a, "rubbishbin");

    let all = json!(["user", "agent", "thinking"]);
    // Each card's title and hits, then the conversations and hits.
    let tally = |query: &str, roles: Value| {
        let (cards, conversations, hits) = cards(&a, query, roles, json!({}));
        let cards: Vec<_> = cards.into_iter().map(|c| (c.0, c.1)).collect();
        (cards, conversations, hits)
    };
    let per = |cards: &[(&str, u64)]| {
        let hits = cards.iter().map(|(_, n)| n).sum();
        let cards: Vec<_> = cards.iter().map(|(t, n)| (t.to_string(), *n)).collect();
        let conversations = cards.len() as u64;
        (cards, conversations, hits)
    };
    // Main: the title, the first prompt twice, the shell command, the subagent's title. Counted:
    // the fillers twice each, the shell command, both replies, the reasoning and the reply of
    // one record, the punctuated prompt, the last prompt twice. Grown: the fillers and the
    // appended prompt, not the replaced one.
    assert_eq!(
        tally("\"alpha gamma\"", all.clone()),
        per(&[("Alpha gamma plan", 5), ("Counted", 14), ("Grown", 7), ("gamma and alpha", 1)]),
    );
    assert_eq!(
        tally("\"alpha gamma\"", json!(["user", "agent"])),
        per(&[("Alpha gamma plan", 5), ("Counted", 13), ("Grown", 7), ("gamma and alpha", 1)]),
    );
    assert_eq!(
        tally("\"alpha gamma\"", json!(["user"])),
        per(&[("Alpha gamma plan", 4), ("Counted", 9), ("Grown", 7), ("gamma and alpha", 1)]),
    );
    assert_eq!(
        tally("\"alpha gamma\"", json!(["thinking"])),
        per(&[("Alpha gamma plan", 2), ("Counted", 1)]),
    );
    assert_eq!(tally("\"alpha alpha\"", all.clone()), per(&[("Counted", 5), ("Grown", 3)]));
    assert_eq!(
        tally("\"alpha gamma alpha\"", all.clone()),
        per(&[("Alpha gamma plan", 1), ("Counted", 4), ("Grown", 3)]),
    );
    assert_eq!(
        tally("\"gamma alpha\"", all.clone()),
        per(&[("Alpha gamma plan", 1), ("Counted", 5), ("Grown", 3)]),
    );
    assert_eq!(tally("\"block alpha gamma\"", all.clone()), per(&[("Counted", 3), ("Grown", 3)]));
    assert_eq!(tally("\"alpha gamma grep\"", all.clone()), per(&[("Counted", 3), ("Grown", 3)]));
    assert_eq!(tally("\"搜尋中文\"", all.clone()), per(&[("Counted", 4), ("Grown", 3)]));
    assert_eq!(tally("\"kelvin gamma\"", all.clone()), per(&[("Counted", 4), ("Grown", 3)]));
    assert_eq!(tally(&format!("\"{hashed}\""), all.clone()), per(&[("Counted", 4)]));
    assert_eq!(tally("\"alpha beta gamma\"", all.clone()), per(&[("Counted", 1)]));

    // Cards, titles and snippets.
    let run = |query: &str, roles: Value, filters: Value| cards(&a, query, roles, filters);
    let s =
        |role: &str, text: &str, occurrence: u64| (role.to_owned(), text.to_owned(), occurrence);
    let first = "alpha gamma alpha gamma";
    let main_card = (
        "Alpha gamma plan".to_owned(),
        5,
        true,
        vec![s("user", first, 2), s("agent", "alpha gamma tool", 4)],
    );
    let codex_card =
        ("gamma and alpha".to_owned(), 1, false, vec![s("user", "alpha gamma codex", 1)]);
    let found = run("\"alpha gamma\"", all.clone(), json!({}));
    assert_eq!((found.0.len(), found.1, found.2), (4, 4, 27));
    assert_eq!((&found.0[0], &found.0[3]), (&main_card, &codex_card));
    // Two hits per filler. A single preview marks both and the next starts at 3.
    for (card, (title, hits)) in found.0[1..3].iter().zip([("Counted", 14), ("Grown", 7)]) {
        let shown: Vec<_> = card
            .3
            .iter()
            .map(|(role, text, n)| (role.as_str(), text.contains("gamma"), *n))
            .collect();
        assert_eq!(
            (card.0.as_str(), card.1, card.2, shown),
            (title, hits, false, vec![("user", true, 1), ("user", true, 3), ("user", true, 5)]),
        );
    }
    let only_title =
        |hits: u64| (vec![("Alpha gamma plan".to_owned(), hits, true, vec![])], 1, hits);
    assert_eq!(run("\"gamma plan\"", all.clone(), json!({})), only_title(1));
    assert_eq!(run("\"gamma from the child\"", all.clone(), json!({})), only_title(1));
    assert_eq!(
        run("\"alpha gamma\"", all.clone(), json!({"harnesses":["codex"]})),
        (vec![codex_card], 1, 1),
    );
    let trash = run("\"alpha gamma\"", all, json!({"flags":["trash"]}));
    assert_eq!((trash.0.len(), trash.0[0].1, trash.1, trash.2), (1, 2, 1, 2), "{trash:?}");
}

/// Each card (by title: these were all active at the same time), its hits, whether the title
/// matched, and its snippets' role, text and occurrence.
type Card = (String, u64, bool, Vec<(String, String, u64)>);

/// The cards a whole-archive search finished with, then its conversations and hits.
fn cards(a: &Archive, query: &str, roles: Value, filters: Value) -> (Vec<Card>, u64, u64) {
    let request: ScreenQuery =
        serde_json::from_value(json!({"query":query,"roles":roles,"filters":filters})).unwrap();
    let (mut order, mut cards, mut end) = (Vec::new(), std::collections::HashMap::new(), None);
    a.stream_conversations(None, &request, &CancelToken::new(), |ty, p| {
        match ty {
            "groups" => {
                for card in p["items"].as_array().unwrap() {
                    let id = card["id"].as_str().unwrap().to_owned();
                    if !cards.contains_key(&id) {
                        order.push(id.clone());
                    }
                    cards.insert(id, card.clone());
                }
            }
            "finished" => end = Some(p),
            _ => {}
        }
        Ok(())
    })
    .unwrap();
    let end = end.unwrap();
    let mut cards: Vec<Card> = order
        .iter()
        .map(|id| {
            let c = &cards[id];
            let snippets = c["snippets"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| {
                    let role = s["role"].as_str().unwrap().to_owned();
                    let text = s["text"].as_str().unwrap().to_owned();
                    (role, text, s["occurrence"].as_u64().unwrap())
                })
                .collect();
            let title = c["title"].as_str().unwrap_or_default().to_owned();
            (title, c["hits"].as_u64().unwrap(), c["titleHit"].as_bool().unwrap(), snippets)
        })
        .collect();
    cards.sort_by(|a, b| a.0.cmp(&b.0));
    (cards, end["conversations"].as_u64().unwrap(), end["hits"].as_u64().unwrap())
}

/// Trashes the conversation of the first card a search for `query` shows.
fn trash_first(a: &Archive, query: &str) {
    use agent_history::archive::ConversationMark;
    let request: ScreenQuery = serde_json::from_value(json!({"query":query})).unwrap();
    let mut id = None;
    a.stream_conversations(None, &request, &CancelToken::new(), |ty, p| {
        if ty == "groups" {
            id = Some(p["items"][0]["id"].as_str().unwrap().to_owned());
        }
        Ok(())
    })
    .unwrap();
    a.mark_conversation(
        &id.unwrap(),
        &ConversationMark { trash: Some(true), ..Default::default() },
        true,
    )
    .unwrap();
}
