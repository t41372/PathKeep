//! Existing renderers distinguish a child's first assignment from later input supplied by the tool.
#[allow(dead_code)]
mod support;
use agent_history::{Archive, Harness, SourceRoot};
use serde_json::{Value, json};
use support::{fixtures::jsonl, native::*};

#[test]
fn codex_exec_and_claude_sdk_children_keep_their_tool_sender() {
    let t = tempfile::tempdir().unwrap();
    let parent = "11111111-1111-4111-8111-111111111111";
    let child = "22222222-2222-4222-8222-222222222222";
    let claude = t.path().join("claude");
    claude_main(
        &claude,
        parent,
        &[claude_user(parent, "root", None, "/synthetic", "Delegate this work")],
    );
    let file = claude_subagent(
        &claude,
        parent,
        "agent-worker.jsonl",
        "worker",
        "/synthetic",
        "Initial assignment",
    );
    let mut rows: Vec<Value> = std::fs::read_to_string(&file)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let mut extra = claude_user(parent, "later", Some("worker-a"), "/synthetic", "Later input");
    extra["agentId"] = json!("worker");
    extra["isSidechain"] = json!(true);
    rows.push(extra);
    for r in &mut rows {
        r["entrypoint"] = json!("sdk-cli");
    }
    std::fs::write(file, jsonl(&rows)).unwrap();

    let codex = t.path().join("codex");
    codex_rollout(
        &codex,
        "2026-11-10T12-00-00",
        parent,
        &[codex_meta(parent, "/synthetic"), codex_user("Delegate this work")],
    );
    let mut meta = codex_meta(child, "/synthetic");
    meta["payload"]["originator"] = json!("codex_exec");
    meta["payload"]["source"] = json!({"subagent":{"thread_spawn":{"parent_thread_id":parent}}});
    meta["payload"]["parent_thread_id"] = json!(parent);
    codex_rollout(
        &codex,
        "2026-11-10T13-00-00",
        child,
        &[meta, codex_user("Initial assignment"), codex_user("Later input")],
    );

    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    a.backup(
        &[
            SourceRoot { harness: Harness::ClaudeCode, root: claude },
            SourceRoot { harness: Harness::Codex, root: codex },
        ],
        &Default::default(),
    )
    .unwrap();
    for harness in [Harness::Codex, Harness::ClaudeCode] {
        let children = a.list_sessions(&Default::default()).unwrap().items;
        let c = children
            .iter()
            .find(|s| s.harness == harness && s.parent_id.is_some())
            .expect("fixture has a resolved child");
        let family = a
            .chat_branches(
                &serde_json::from_value(
                    json!({"id":c.parent_id.as_ref().unwrap(),"inSessionSubagentsAfter":"worker"}),
                )
                .unwrap(),
                &Default::default(),
            )
            .unwrap();
        assert!(family["children"].as_array().unwrap().iter().any(|v| v["id"] == c.id));
        assert_eq!(family["inSessionSubagents"], json!([]));
        let page = a
            .chat_window(
                &serde_json::from_value(json!({"id":c.id,"view":"visible"})).unwrap(),
                &Default::default(),
            )
            .unwrap();
        let user = page["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["role"] == "user")
            .collect::<Vec<_>>();
        assert_eq!(user.len(), 2, "{harness}");
        assert_eq!(user[0]["sender"], "program", "first assignment for {harness}");
        assert_eq!(user[1]["sender"], "tool", "later machine input for {harness}");
    }
}
