//! Publication of copied native records, through the reader, own totals and Insights.
use super::*;
use agent_history::query::SessionView;

const CWD: &str = "/work/copies";
const ORIGIN: &str = "11111111-1111-4111-8111-111111111111";
const FORK: &str = "22222222-2222-4222-8222-222222222222";

fn capture(temp: &Path, harness: Harness) -> Archive {
    let a = Archive::create_unencrypted(&temp.join("archive")).unwrap();
    a.backup(&[SourceRoot { harness, root: temp.join("logs") }], &Default::default()).unwrap();
    a
}

fn session(a: &Archive, native: &str) -> SessionView {
    a.list_sessions(&Default::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| s.native_id == native)
        .unwrap()
}

fn rows(a: &Archive, id: &str) -> Vec<Value> {
    let q = serde_json::from_value(json!({"id":id,"limit":100})).unwrap();
    a.chat_window(&q, &Default::default()).unwrap()["rows"].as_array().unwrap().clone()
}

fn assert_insights(a: &Archive, prompts: i64, clock: i64, summed: i64, input: i64) -> Value {
    let data =
        report(a, json!({"range":"today"}), "UTC", "2026-11-10T23:00:00Z", Default::default());
    let k = &data["overview"];
    assert_eq!(k["timedHumanMessages"], prompts);
    assert_eq!(k["agentBusyMs"], clock);
    assert_eq!(k["agentSummedMs"], summed);
    assert_eq!(k["tokens"]["input"], input);
    let buckets = data["work"]["buckets"].as_array().unwrap();
    for (key, ms) in [("summedMs", summed), ("busyMs", clock)] {
        assert_eq!(buckets.iter().filter_map(|b| b[key].as_i64()).sum::<i64>(), ms);
    }
    data
}

fn stamped(mut row: Value, offset: i64) -> Value {
    row["timestamp"] =
        json!(chrono::DateTime::from_timestamp_millis(EPOCH + offset).unwrap().to_rfc3339());
    row
}

fn marker(kind: &str, at: i64) -> Value {
    let mut p = json!({"type":kind,"turn_id":"shared-turn"});
    if kind == "task_started" {
        p["started_at"] = json!((EPOCH + at) / 1000);
    } else {
        p["completed_at"] = json!((EPOCH + at) / 1000);
        p["duration_ms"] = json!(60_000);
    }
    stamped(json!({"type":"event_msg","payload":p}), at)
}

fn meter(at: i64, input: i64, writes: i64) -> Value {
    stamped(
        json!({"type":"event_msg","payload":{"type":"token_count","info":{
        "total_token_usage":{"input_tokens":input,"cache_write_input_tokens":writes},
        "last_token_usage":{"input_tokens":1}}}}),
        at,
    )
}

#[derive(PartialEq, Eq)]
enum Opening {
    /// CLI 0.151 on: a forked subagent repeats the origin's header, then its history.
    Fork,
    /// CLI 0.159 on: a subagent handed earlier history, without a fork link.
    HandedHistory,
}

/// The first header's `subagent_history_start_ordinal` points at the first own record.
fn codex_subagent(opening: Opening) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("logs");
    let call = json!({"type":"response_item","payload":{"type":"function_call","name":"lookup","call_id":"call","arguments":"{}"}});
    let mut origin = vec![
        codex_meta(ORIGIN, CWD),
        marker("task_started", 0),
        codex_user("Origin question"),
        stamped(call, 20_000),
        stamped(codex_reply(ORIGIN, "answer", "Origin answer"), 30_000),
        meter(50_000, 100, 4),
        marker("task_complete", 60_000),
    ];
    origin[2]["payload"]["id"] = json!("original-message");
    codex_rollout(&root, "2026-11-10T12-00-00", ORIGIN, &origin);
    let start = 3_600_000;
    let mut fork = vec![codex_meta_at(FORK, CWD, "2026-11-10T13:00:00Z")];
    fork[0]["payload"]["parent_thread_id"] = json!(ORIGIN);
    if opening == Opening::Fork {
        fork[0]["payload"]["forked_from_id"] = json!(ORIGIN);
        fork.push(origin[0].clone());
    } else {
        fork.push(stamped(json!({"type":"compacted","payload":{"message":"Earlier work"}}), start));
    }
    fork.extend(origin[2..5].iter().map(|row| stamped(row.clone(), start)));
    fork[0]["payload"]["subagent_history_start_ordinal"] = json!(fork.len());
    fork.extend([
        stamped(json!({"type":"event_msg","payload":{"type":"thread_settings_applied"}}), start),
        marker("task_started", start),
        stamped(codex_user("Own question"), start),
        meter(start + 30_000, 15, 2),
        marker("task_complete", start + 60_000),
    ]);
    codex_rollout(&root, "2026-11-10T13-00-00", FORK, &fork);
    let a = capture(temp.path(), Harness::Codex);
    let copy = session(&a, FORK);
    let own = &a.chat_info(&copy.id).unwrap()["own"];
    assert_eq!(own["agentMs"], 60_000);
    assert_eq!(own["calls"], 0);
    assert_eq!(own["turns"], 1);
    assert_eq!(own["messages"], 0);
    assert_eq!(own["tokens"], json!({"input":15,"cacheWrite":2,"cacheRead":0,"output":0}));
    assert_eq!(copy.parent_id, Some(session(&a, ORIGIN).id));
    assert!(rows(&a, &copy.id).iter().any(|r| r.to_string().contains("Origin question")));
    assert_insights(&a, 1, 120_000, 120_000, 115);
}

#[test]
fn codex_forked_subagent_starts_at_its_ordinal() {
    codex_subagent(Opening::Fork);
}
#[test]
fn codex_subagent_handed_history_starts_at_its_ordinal() {
    codex_subagent(Opening::HandedHistory);
}

#[test]
fn pi_parent_session_predates_fork_header() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("logs/sessions");
    let prefix = [
        stamped(pi_message("u", None, "user", "Origin question"), 0),
        stamped(pi_message("a", Some("u"), "assistant", "Origin answer"), 60_000),
    ];
    pi_log(&temp.path().join("logs"), "origin", &prefix);
    let mut fork = vec![stamped(
        json!({"type":"session","version":3,"id":"fork","cwd":CWD,
        "parentSession":folder.join("origin.jsonl")}),
        180_000,
    )];
    fork.extend(prefix);
    fork.extend([
        stamped(pi_message("u2", Some("a"), "user", "Own question"), 240_000),
        stamped(pi_message("a2", Some("u2"), "assistant", "Own answer"), 270_000),
    ]);
    let mut bytes = vec![b'\n'];
    bytes.extend(jsonl(&fork));
    std::fs::write(folder.join("fork.jsonl"), bytes).unwrap();
    let a = capture(temp.path(), Harness::Pi);
    let copy = session(&a, "fork");
    let own = &a.chat_info(&copy.id).unwrap()["own"];
    assert_eq!(own["turns"], 1);
    assert_eq!(own["messages"], 1);
    assert_eq!(own["agentMs"], 30_000);
    assert_eq!(own["tokens"]["input"], 10);
    assert!(copy.forked_from_id.is_none());
    assert!(rows(&a, &copy.id).iter().any(|r| r.to_string().contains("Origin question")));
    assert_insights(&a, 2, 90_000, 90_000, 20);
}

#[test]
fn claude_resume_repeats_a_block_among_new_rows() {
    let temp = tempfile::tempdir().unwrap();
    let u = claude_user("c", "u", None, CWD, "First question");
    let a1 = stamped(claude_reply("c", "a", "u", CWD, "First answer"), 60_000);
    let mut repeat = u.clone();
    repeat["sessionId"] = json!("previous");
    repeat["cwd"] = json!("/elsewhere");
    // A resume under a newer CLI also rewrites fields such as `version` and `slug`.
    let mut replayed = a1.clone();
    replayed["version"] = json!("9.9.9");
    replayed["slug"] = json!("resumed");
    claude_main(
        &temp.path().join("logs"),
        "c",
        &[
            u,
            a1.clone(),
            stamped(claude_user("c", "v", Some("a"), CWD, "Second question"), 180_000),
            repeat,
            replayed,
            stamped(claude_reply("c", "b", "v", CWD, "Second answer"), 210_000),
        ],
    );
    let a = capture(temp.path(), Harness::ClaudeCode);
    let id = session(&a, "c").id;
    let ordinals: Vec<_> = rows(&a, &id).into_iter().map(|r| r["ordinal"].clone()).collect();
    assert_eq!(json!(ordinals), json!([0, 1, 2, 5]));
    let own = &a.chat_info(&id).unwrap()["own"];
    assert_eq!(own["turns"], 2);
    assert_eq!(own["messages"], 2);
    assert_eq!(own["agentMs"], 90_000);
    assert_eq!(own["tokens"]["input"], 20);
    assert_insights(&a, 2, 90_000, 90_000, 20);
}

#[test]
fn claude_subagent_file_copied_under_fork() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("logs");
    let opening = claude_user("origin", "u", None, CWD, "Start");
    claude_main(
        &root,
        "origin",
        &[
            opening.clone(),
            stamped(claude_reply("origin", "reply", "u", CWD, "Parent answer"), 30_000),
        ],
    );
    claude_main(
        &root,
        "fork",
        &[opening, stamped(claude_user("fork", "v", Some("u"), CWD, "Continue"), 180_000)],
    );
    let origin = claude_subagent(&root, "origin", "agent-x.jsonl", "x", CWD, "Assignment");
    let mut log: Vec<Value> = std::fs::read_to_string(&origin)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    log[1] = stamped(log[1].take(), 60_000);
    let copy = root.join(CLAUDE_PROJECT).join("fork/subagents/agent-x.jsonl");
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::write(origin, jsonl(&log)).unwrap();
    std::fs::write(copy, jsonl(&log)).unwrap();
    let a = capture(temp.path(), Harness::ClaudeCode);
    let id = session(&a, "fork/agent-x.jsonl").id;
    let own = &a.chat_info(&id).unwrap()["own"];
    assert_eq!(own["turns"], 0);
    assert_eq!(own["messages"], 0);
    assert!(own["agentMs"].is_null());
    assert!(own["tokens"].is_null());
    assert!(rows(&a, &id).iter().any(|r| r.to_string().contains("Assignment")));
    assert_insights(&a, 2, 60_000, 90_000, 15);
}

#[path = "copies/codex_forks.rs"]
mod codex_forks;
