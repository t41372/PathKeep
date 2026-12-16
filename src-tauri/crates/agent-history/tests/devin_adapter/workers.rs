//! A worker Devin keeps inside the conversation that sent it is one more agent at work: its
//! time counts once more in the agent-hours and it is a subagent in the range it worked in,
//! while the person's turns stay the person's (features/agent-history.md §1.4, §1.5).
use super::*;
use agent_history::insights::{Preferences, Query};
use serde_json::Value;

/// 2026-11-09T00:00:00Z and the next day.
const DAY_ONE: i64 = 1_794_182_400;
const DAY_TWO: i64 = DAY_ONE + 86_400;

/// The orchard conversation over two days. Day one: the person asks, the agent works for
/// 100 seconds. Day two: the person asks again, the agent works for 100 seconds, and from
/// 20 to 150 seconds a worker counts trees, past the agent's last reply. Devin writes the
/// worker's rows after the agent's, and the agent's last row in its own chain is not its last
/// physical row.
fn orchard(root: &Path) -> Connection {
    let db = store(root);
    db.execute_batch(
        "DELETE FROM message_nodes WHERE session_id='orchard' AND node_id IN (4,5);
         UPDATE sessions SET main_chain_id=7 WHERE id='orchard';",
    )
    .unwrap();
    let node = |n: i64, parent: Option<i64>, role: &str, source: &str, text: &str, at: i64| {
        let message = json!({"message_id":format!("m{n}"),"role":role,"content":text,
            "metadata":{"telemetry":{"source":source},"is_user_input":role=="user"}});
        db.execute(
            "INSERT INTO message_nodes(session_id,node_id,parent_node_id,chat_message,created_at)
             VALUES('orchard',?,?,?,?)",
            params![n, parent, message.to_string(), at],
        )
        .unwrap();
    };
    node(6, Some(2), "user", "user", "Now count the trees", DAY_TWO);
    node(7, Some(6), "assistant", "assistant", "There are seven", DAY_TWO + 100);
    node(4, None, "user", "subagent_task", "Count trees", DAY_TWO + 20);
    node(5, Some(4), "assistant", "assistant", "Seven trees", DAY_TWO + 150);
    for (n, at) in [(0, DAY_ONE), (1, DAY_ONE + 10), (2, DAY_ONE + 100), (3, DAY_ONE + 5)] {
        db.execute(
            "UPDATE message_nodes SET created_at=? WHERE session_id='orchard' AND node_id=?",
            params![at, n],
        )
        .unwrap();
    }
    db
}

fn overview(a: &Archive, range: &str, now: i64) -> Value {
    let q: Query = serde_json::from_value(json!({ "range": range })).unwrap();
    let mut frames = json!({});
    a.agent_insights(
        &q,
        "UTC",
        now * 1000,
        &Preferences::default(),
        &Default::default(),
        |k, v| {
            frames[k] = v;
            Ok(())
        },
    )
    .unwrap();
    frames["overview"].clone()
}

#[test]
fn a_worker_is_one_more_agent_in_the_range_it_worked_in() {
    let t = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Devin, root: t.path().join("cli") };
    let _db = orchard(&root.root);
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    a.backup(&[root], &options()).unwrap();
    let chat = a
        .list_sessions(&Default::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| s.native_id == "orchard")
        .unwrap();

    let both = overview(&a, "all", DAY_TWO + 43_200);
    assert_eq!(
        (&both["agentBusyMs"], &both["agentSummedMs"], &both["subagentCount"]),
        (&json!(250_000), &json!(330_000), &json!(1)),
        "both days: each agent's own time, the worker beside the agent: {both}"
    );
    let first = overview(&a, "today", DAY_ONE + 43_200);
    assert_eq!(
        (&first["agentSummedMs"], &first["subagentCount"], &first["conversationCount"]),
        (&json!(100_000), &json!(0), &json!(1)),
        "the worker did not work on day one: {first}"
    );
    let second = overview(&a, "today", DAY_TWO + 43_200);
    assert_eq!(
        (&second["agentBusyMs"], &second["agentSummedMs"], &second["subagentCount"]),
        (&json!(150_000), &json!(230_000), &json!(1)),
        "day two: {second}"
    );

    // The conversation's own time is its agent's; the worker shows only in the totals, so the
    // Info panel can say how much of the time was the subagent's.
    let info = a.chat_info(&chat.id).unwrap();
    assert_eq!(
        (&info["own"]["turns"], &info["own"]["messages"], &info["own"]["agentMs"]),
        (&json!(2), &json!(2), &json!(200_000)),
        "the worker's task is no turn of the person's: {info}"
    );
    assert_eq!(
        (&info["own"]["summedAgentMs"], &info["total"]["agentMs"], &info["total"]["summedAgentMs"]),
        (&json!(200_000), &json!(250_000), &json!(330_000)),
        "{info}"
    );
}

/// Projects walk each family's rows when a subagent was put in the trash on its own, which an
/// undone import does. A worker Devin keeps inside the conversation has no row of its own: the
/// conversation carries the worker's work, and that walk adds it like a child's. The orchard is
/// backed up after the trash, so its project is counted by that walk; a second archive with the
/// orchard alone counts it from the conversation's totals.
#[test]
fn a_worker_stays_in_its_project_when_projects_walk_the_families() {
    use super::support::native::{claude_main, claude_reply, claude_subagent, claude_user};
    let orchard_card = |a: &Archive| {
        let page = a.project_list().unwrap();
        let cards = page["items"].as_array().cloned().unwrap_or_default();
        cards
            .into_iter()
            .find(|c| c["folderPaths"].to_string().contains("/synthetic/orchard"))
            .unwrap_or_else(|| panic!("the orchard project: {page}"))
    };
    let t = tempdir().unwrap();
    let devin = SourceRoot { harness: Harness::Devin, root: t.path().join("cli") };
    let _db = orchard(&devin.root);

    let alone = Archive::create_unencrypted(&t.path().join("alone")).unwrap();
    alone.backup(std::slice::from_ref(&devin), &options()).unwrap();

    let claude = SourceRoot { harness: Harness::ClaudeCode, root: t.path().join("claude") };
    let parent = "00000000-0000-4000-8000-000000000001";
    claude_main(
        &claude.root,
        parent,
        &[
            claude_user(parent, "u", None, "/synthetic/other", "split this up"),
            claude_reply(parent, "a", "u", "/synthetic/other", "done"),
        ],
    );
    claude_subagent(&claude.root, parent, "agent-a1.jsonl", "a1", "/synthetic/other", "part");
    let walked = Archive::create_unencrypted(&t.path().join("walked")).unwrap();
    walked.backup(&[claude], &options()).unwrap();
    let child = walked
        .list_sessions(&Default::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| s.harness == Harness::ClaudeCode && s.parent_id.is_some())
        .expect("the Claude subagent");
    walked
        .mark_conversation(
            &child.id,
            &agent_history::archive::ConversationMark { trash: Some(true), ..Default::default() },
            true,
        )
        .unwrap();
    walked.backup(&[devin], &options()).unwrap();

    for project in [orchard_card(&alone), orchard_card(&walked)] {
        assert_eq!(
            (&project["summedAgentMs"], &project["subagentCount"]),
            (&json!(330_000), &json!(1)),
            "{project}"
        );
    }
}
