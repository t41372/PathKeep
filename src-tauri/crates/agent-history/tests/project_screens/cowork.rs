//! Cowork project selections and sender attribution through backup and offline upgrade.
use super::*;

fn cowork_archive(base: &Path) -> Archive {
    use support::{fixtures::SHARED_ID, native::*};
    let a = Archive::create_unencrypted(&base.join("archive")).unwrap();
    a.set_project_grouping(Grouping { read_git: true, temporary: vec![], home: None });
    let repo = base.join("repo");
    git_repository(&repo, "main", &[]);
    let codex = base.join("codex");
    let rows = [
        codex_meta(SHARED_ID, repo.to_str().unwrap()),
        json!({"type":"event_msg","timestamp":TIME,"payload":{"type":"task_started"}}),
        codex_user("First"),
        codex_user_at("2026-11-10T12:10:00Z", "Second"),
        json!({"type":"event_msg","timestamp":"2026-11-10T12:20:01Z","payload":{"type":"task_complete","completed_at":EPOCH/1000+1200,"duration_ms":1200000}}),
    ];
    codex_rollout(&codex, "2026-11-10T12-00-00", SHARED_ID, &rows);
    let claude = base.join("local-agent-mode-sessions");
    let parent = claude.join("account/workspace");
    for (id, folders) in [
        ("one", json!([repo.join("sub")])),
        ("two", json!([base.join("plain"), repo])),
        ("scheduled", json!([])),
        ("missing", Value::Null),
    ] {
        let body = parent.join(format!("local_{id}"));
        let cwd = body.join("outputs");
        let cwd = cwd.to_str().unwrap();
        let mut reply = claude_reply(id, "a", "u", cwd, "Answer");
        reply["timestamp"] = json!("2026-11-10T12:01:00Z");
        reply["message"]["stop_reason"] = json!("end_turn");
        claude_main(&body.join(".claude"), id, &[claude_user(id, "u", None, cwd, id), reply]);
        if !folders.is_null() {
            fs::write(body.with_extension("json"),json!({"userSelectedFolders":folders,"sessionType":if id=="scheduled"{"scheduled"}else{"interactive"}}).to_string()).unwrap();
        }
    }
    a.backup(
        &[
            SourceRoot { harness: Harness::ClaudeCode, root: claude },
            SourceRoot { harness: Harness::Codex, root: codex },
        ],
        &Default::default(),
    )
    .unwrap();
    a
}

fn check_cowork(a: &Archive) {
    let rows = list(a);
    let cards = rows["items"].as_array().unwrap();
    let repo = cards.iter().find(|p| p["defaultName"] == "repo").unwrap();
    assert_eq!(repo["conversationCount"], 3);
    assert_eq!(cards.iter().find(|p| p["kind"] == "scratch").unwrap()["conversationCount"], 2);
    let suggestions = a.project_suggestions(Some(repo["id"].as_str().unwrap())).unwrap();
    let item = &suggestions["items"][0];
    assert_eq!(item["kind"], "coworkSelectedFolders");
    assert_eq!(item["evidence"]["sessionCount"], 1);
    assert!(Path::new(item["fromFolder"].as_str().unwrap()).ends_with("plain"));
}
#[test]
fn presence_cowork_projects() {
    let t = tempfile::tempdir().unwrap();
    let a = cowork_archive(&dunce::canonicalize(t.path()).unwrap());
    check_cowork(&a);
    let suggestion = a.project_suggestions(None).unwrap()["items"][0].clone();
    edit(&a, json!({"kind":"answer","id":suggestion["id"],"decision":"later"}));

    // Only the sibling metadata changes. The next backup must refresh the existing head.
    let base = dunce::canonicalize(t.path()).unwrap();
    let root = base.join("local-agent-mode-sessions");
    let metadata = root.join("account/workspace/local_missing.json");
    let selection = json!({"userSelectedFolders":[base.join("plain"),base.join("repo")]});
    // The surviving route must invalidate the head even if its dependency row was lost.
    let model = rusqlite::Connection::open(vault_layout::path(
        a.root(),
        vault_layout::ArtifactId::AgentHistoryReadModel,
    ))
    .unwrap();
    // Named under the source root as capture stores it: std's canonical form (`\\?\` on Windows).
    let stored = fs::canonicalize(&root).unwrap();
    let target = format!("cowork/{}/account/workspace/local_missing.json", stored.display());
    assert_eq!(
        model.execute("DELETE FROM ah_reader_dependency WHERE target=?1", [&target]).unwrap(),
        1
    );
    drop(model);
    fs::write(&metadata, selection.to_string()).unwrap();
    let source = SourceRoot { harness: Harness::ClaudeCode, root };
    a.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
    let updated = a.project_suggestions(None).unwrap()["items"][0].clone();
    assert_eq!(updated["id"], suggestion["id"]);
    assert_eq!(updated["decision"], "later");
    assert_eq!(updated["evidence"]["sessionCount"], 2);
    assert_eq!(project(&list(&a), &base.join("repo"))["conversationCount"], 4);

    edit(&a, json!({"kind":"answer","id":updated["id"],"decision":"added"}));
    let detail = a.project_detail(updated["intoProjectId"].as_str().unwrap()).unwrap();
    assert!(
        detail["folders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["path"] == json!(base.join("plain")) && f["ruleOwner"] == "user")
    );

    fs::write(metadata, b"{").unwrap();
    a.backup(&[source], &Default::default()).unwrap();
    let projects = list(&a);
    assert_eq!(project(&projects, &base.join("repo"))["conversationCount"], 3);
    assert_eq!(a.project_suggestions(None).unwrap()["items"][0]["decision"], "added");
}
#[test]
fn presence_scheduled_cowork() {
    let t = tempfile::tempdir().unwrap();
    let a = cowork_archive(&dunce::canonicalize(t.path()).unwrap());
    let chats = a.chat_list(&Default::default()).unwrap();
    let chat =
        chats["items"].as_array().unwrap().iter().find(|p| p["title"] == "scheduled").unwrap();
    let q = serde_json::from_value(json!({"id":chat["id"]})).unwrap();
    let page = a.chat_window(&q, &Default::default()).unwrap();
    assert_eq!(page["rows"][0]["sender"], "program");
    assert_eq!(a.chat_header(chat["id"].as_str().unwrap()).unwrap()["promptCount"], 0);
    let own = &a.chat_info(chat["id"].as_str().unwrap()).unwrap()["own"];
    assert_eq!(own["messages"], 0);
    assert_eq!(own["turns"], 1);
    assert_eq!(own["agentMs"], 60_000);
    assert_eq!(own["tokens"]["output"], 2);
    for other in chats["items"].as_array().unwrap().iter().filter(|c| c["id"] != chat["id"]) {
        a.mark_conversation(
            other["id"].as_str().unwrap(),
            &agent_history::archive::ConversationMark { trash: Some(true), ..Default::default() },
            true,
        )
        .unwrap();
    }
    let k = overview(&a);
    assert_eq!(k["conversationCount"], 1);
    assert_eq!(k["timedHumanMessages"], 0);
    assert_eq!(k["presentMs"], 0);
    assert_eq!(k["agentSummedMs"], 60_000);
    assert_eq!(k["tokens"]["output"], 2);
}

#[test]
fn presence_reopen_previous_archive() {
    let t = tempfile::tempdir().unwrap();
    let archive = t.path().join("archive");
    let bytes = include_bytes!("../fixtures/cowork-renderer-8.tar.zst");
    tar::Archive::new(zstd::Decoder::new(bytes.as_slice()).unwrap()).unpack(&archive).unwrap();
    let a = Archive::open(&archive, b"").unwrap();
    a.set_project_grouping(Grouping { read_git: true, temporary: vec![], home: None });
    check_cowork(&a);
    let chats = a.chat_list(&Default::default()).unwrap();
    let id =
        chats["items"].as_array().unwrap().iter().find(|p| p["title"] == "First").unwrap()["id"]
            .as_str()
            .unwrap();
    assert_eq!(a.chat_info(id).unwrap()["own"]["turns"], 1);
    let overview = overview(&a);
    assert_eq!(overview["timedHumanMessages"], 5);
    assert_eq!(overview["presentMs"], 1_200_000);
}

fn overview(a: &Archive) -> Value {
    let mut overview = Value::Null;
    a.agent_insights(
        &Default::default(),
        "UTC",
        support::native::EPOCH + 3600000,
        &Default::default(),
        &Default::default(),
        |kind, v| {
            if kind == "overview" {
                overview = v;
            }
            Ok(())
        },
    )
    .unwrap();
    overview
}
