//! Restamped Codex forks without an in-file start ordinal, through backup and publication.
use super::*;

const START: i64 = 3_600_000;
const ORIGINAL_TIME: &str = "2026-11-10T12-00-00";

fn header(child: bool) -> Value {
    let mut row = codex_meta_at(FORK, CWD, "2026-11-10T13:00:00Z");
    row["payload"]["forked_from_id"] = json!(ORIGIN);
    if child {
        row["payload"]["parent_thread_id"] = json!(ORIGIN);
    }
    row
}

fn call(id: &str, at: i64) -> Value {
    stamped(
        json!({"type":"response_item","payload":{"type":"function_call",
        "name":"lookup","call_id":id,"arguments":"{}"}}),
        at,
    )
}

fn question(text: &str, turn: &str, at: i64) -> Value {
    stamped(
        json!({"type":"event_msg","payload":{"type":"item_completed",
        "turn_id":turn,"item":{"type":"UserMessage","id":"message-1",
        "content":[{"type":"Text","text":text}]}}}),
        at,
    )
}

#[test]
fn root_keeps_the_repeated_prompt_and_reused_message_id_after_the_burst() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("logs");
    let result = stamped(
        json!({"type":"event_msg","payload":{"type":"item_completed",
        "thread_id":ORIGIN,"completed_at_ms":EPOCH,"item":{"type":"CommandExecution",
        "exit_code":1,"aggregated_output":"full output from command"}}}),
        20_000,
    );
    let origin = vec![
        codex_meta(ORIGIN, CWD),
        marker("task_started", 0),
        question("Again?", "t1", 0),
        call("original", 10_000),
        result,
        meter(30_000, 75, 1),
        meter(40_000, 100, 4),
        marker("task_complete", 60_000),
    ];
    codex_rollout(&root, ORIGINAL_TIME, ORIGIN, &origin);
    let mut fork = vec![header(false)];
    fork.extend(origin[1..].iter().map(|r| stamped(r.clone(), START + 5000)));
    // Changed field order even inside the item, and a truncated failed result without an id.
    fork[4]["payload"] = json!({"item":{"aggregated_output":"short","exit_code":1,
        "type":"CommandExecution"},"completed_at_ms":EPOCH + START,
        "thread_id":FORK,"type":"item_completed"});
    // The last copied sample in this file is 75. The first later sample restates 100.
    fork.remove(6);
    let repeated = START + 3_600_000;
    let reused = repeated + 3_600_000;
    fork.extend([
        marker("task_started", repeated),
        stamped(origin[2].clone(), repeated),
        meter(repeated + 10_000, 100, 4),
        call("own", repeated + 20_000),
        meter(repeated + 30_000, 130, 6),
        marker("task_complete", repeated + 60_000),
        marker("task_started", reused),
        question("Different question", "t3", reused),
        marker("task_complete", reused + 60_000),
    ]);
    codex_rollout(&root, "2026-11-10T13-00-00", FORK, &fork);
    let a = capture(temp.path(), Harness::Codex);
    let copy = session(&a, FORK);
    let own = &a.chat_info(&copy.id).unwrap()["own"];
    assert_eq!(own["turns"], 2);
    assert_eq!(own["messages"], 2);
    assert_eq!(own["calls"], 1);
    assert_eq!(own["failedCalls"], 0);
    assert_eq!(own["tokens"], json!({"input":30,"output":0,"cacheWrite":2,"cacheRead":0}));
    assert_eq!(own["usageResponses"], 1);
    assert_eq!(own["agentMs"], 120_000);
    assert!(rows(&a, &copy.id).iter().any(|r| r["ordinal"] == 2));
    // The reader shows the copied task with the time Codex recorded for it.
    let copied = rows(&a, &copy.id)
        .into_iter()
        .find_map(|r| r.get("footer").filter(|f| f.is_object()).cloned())
        .unwrap();
    assert_eq!(copied["facts"]["agentMs"], 60_000);
    assert_eq!(copied["durationSource"], "recorded");
    let data = assert_insights(&a, 3, 180_000, 180_000, 130);
    for clock in ["busyMs", "summedMs"] {
        let buckets = &data["work"]["buckets"];
        assert_eq!(buckets[12][clock], 60_000, "origin");
        assert_eq!(buckets[14][clock], 60_000, "repeated prompt");
        assert_eq!(buckets[15][clock], 60_000, "reused message id");
    }
}

fn child_logs() -> (Vec<Value>, Vec<Value>) {
    let origin = vec![
        codex_meta(ORIGIN, CWD),
        marker("task_started", 0),
        call("original", 20_000),
        meter(40_000, 100, 4),
        marker("task_complete", 60_000),
        call("later-in-origin", START + 50_000),
    ];
    // The copy is out of the origin's order.
    let mut fork = vec![header(true)];
    fork.extend([4, 2].map(|n| stamped(origin[n].clone(), START)));
    fork.push(call("in-child-burst", START + 1000));
    fork.extend([1, 3].map(|n| stamped(origin[n].clone(), START + 2000)));
    fork[0]["payload"]["subagent_history_start_ordinal"] = json!(fork.len());
    (origin, fork)
}

fn assert_child(a: &Archive) {
    let child = session(a, FORK);
    assert!(child.forked_from_id.is_none());
    assert_eq!(child.parent_id, Some(session(a, ORIGIN).id));
    let own = &a.chat_info(&child.id).unwrap()["own"];
    assert_eq!(own["calls"], 1);
    assert_eq!(own["turns"], 1);
    assert_eq!(own["agentMs"], Value::Null);
    assert_eq!(own["tokens"], Value::Null);
}

#[test]
fn reordered_child_keeps_the_call_absent_from_the_origin() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("logs");
    let (origin, fork) = child_logs();
    codex_rollout(&root, ORIGINAL_TIME, ORIGIN, &origin);
    codex_rollout(&root, "2026-11-10T13-00-00", FORK, &fork);
    assert_child(&capture(temp.path(), Harness::Codex));
}

#[test]
fn unchanged_child_rederives_when_the_origin_arrives_and_grows() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("logs");
    let (mut origin, fork) = child_logs();
    // This id later appears in the origin, after the fork was written.
    origin[5] = call("in-child-burst", START + 50_000);
    codex_rollout(&root, "2026-11-10T13-00-00", FORK, &fork);
    let a = capture(temp.path(), Harness::Codex);
    let child = session(&a, FORK);
    let own = || a.chat_info(&child.id).unwrap()["own"].clone();
    assert_eq!(own()["calls"], 2);
    assert_eq!(own()["tokens"]["input"], 100);
    let roots = [SourceRoot { harness: Harness::Codex, root: root.clone() }];
    codex_rollout(&root, ORIGINAL_TIME, ORIGIN, &origin[..3]);
    a.backup(&roots, &Default::default()).unwrap();
    assert_eq!(own()["calls"], 1);
    assert_eq!(own()["tokens"]["input"], 100);
    codex_rollout(&root, ORIGINAL_TIME, ORIGIN, &origin);
    a.backup(&roots, &Default::default()).unwrap();
    assert_child(&a);
}
