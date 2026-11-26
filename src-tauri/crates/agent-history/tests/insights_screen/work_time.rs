//! Native task boundaries as seen through the reader and both Insights clocks.
use super::{Archive, Harness, Path, SourceRoot, Value, json, report};
use crate::support::{fixtures::SHARED_ID, native::*};

fn record(time: &str, kind: &str, payload: Value) -> Value {
    json!({"timestamp":format!("2026-11-10T{time}Z"),"type":kind,"payload":payload})
}

fn desktop_rollout(root: &Path, thread: &str) {
    let stamp = |time: &str| format!("2026-11-10T{time}Z");
    let seconds =
        |time: &str| chrono::DateTime::parse_from_rfc3339(&stamp(time)).unwrap().timestamp();
    let marker = |kind, written, start, end, duration: i64| {
        record(
            written,
            "event_msg",
            json!({"type":kind,"started_at":seconds(start),
            "completed_at":seconds(end),"duration_ms":duration}),
        )
    };
    let user = |time, text| codex_user_at(&stamp(time), text);
    let reply = |time, id| codex_reply_at(&stamp(time), thread, id, "Synthetic answer");
    let mut meta = codex_meta(thread, "/work/synthetic");
    meta["payload"]["originator"] = json!("Codex Desktop");
    meta["payload"]["source"] = json!("vscode");
    let mut rows = vec![
        meta,
        user("12:00:00", "First question"),
        reply("12:01:00", "a"),
        marker("task_complete", "12:02:05", "12:00:00", "12:02:00", 110_000),
        record("16:00:00", "event_msg", json!({"type":"thread_settings_applied"})),
        record("16:00:01", "event_msg", json!({"type":"task_started"})),
    ];
    for text in ["Settings", "Permissions", "Tools"] {
        rows.push(record(
            "16:00:01",
            "response_item",
            json!({"type":"message","role":"developer",
            "content":[{"type":"input_text","text":text}]}),
        ));
    }
    rows.extend([
        record("16:00:01", "event_msg", json!({"type":"additional_tools"})),
        user("16:00:01", "<environment_context>synthetic</environment_context>"),
        record("16:00:01", "event_msg", json!({"type":"world_state"})),
        record("16:00:01", "turn_context", json!({"model":"synthetic-model"})),
    ]);
    for name in ["codex_apps_open_page", "codex_apps_selected_page_part_1_of_1"] {
        rows.push(record(
            "16:00:02",
            "response_item",
            json!({"type":"function_call_output",
            "namespace":"agent","name":name,"output":"Synthetic page"}),
        ));
    }
    rows.extend([
        user("16:00:05", "Second question"),
        reply("16:00:30", "b"),
        record(
            "16:01:05",
            "response_item",
            json!({"type":"function_call","name":"lookup","call_id":"lookup","arguments":"{}"}),
        ),
        user("16:01:10", "Follow-up"),
        reply("16:02:10", "c"),
        marker("task_complete", "16:03:15", "16:00:01", "16:03:10", 189_000),
        record("16:04:00", "event_msg", json!({"type":"task_started"})),
        user("16:04:01", "Last question"),
        marker("turn_aborted", "16:04:33", "16:04:00", "16:04:30", 25_000),
        record(
            "19:00:00",
            "event_msg",
            json!({"type":"token_count","info":{
            "total_token_usage":{"input_tokens":7,"output_tokens":3,"cached_input_tokens":0}}}),
        ),
    ]);
    codex_rollout(root, "2026-11-10T12-00-00", thread, &rows);
}

fn assert_clocks(a: &Archive) {
    let data =
        report(a, json!({"range":"today"}), "UTC", "2026-11-10T23:00:00Z", Default::default());
    assert_eq!(data["overview"]["agentBusyMs"], 320_000);
    assert_eq!(data["overview"]["agentSummedMs"], 320_000);
    // Project reports compute the union directly from the published facts.
    let project = &a.project_list().unwrap()["items"][0]["id"];
    let scoped = report(
        a,
        json!({"range":"today","projectId":project}),
        "UTC",
        "2026-11-10T23:00:00Z",
        Default::default(),
    );
    assert_eq!(scoped["overview"]["agentBusyMs"], 320_000);
    assert_eq!(scoped["overview"]["agentSummedMs"], 320_000);

    let buckets = data["work"]["buckets"].as_array().unwrap();
    assert_eq!(buckets.len(), 24);
    for (hour, bucket) in buckets.iter().enumerate() {
        // The late token sample is still visible as activity without a timed interval.
        if hour == 19 {
            assert!(bucket["busyMs"].is_null() && bucket["summedMs"].is_null());
            continue;
        }
        let ms = match hour {
            12 => 110_000,
            16 => 210_000,
            _ => 0,
        };
        assert_eq!(bucket["busyMs"], ms, "UTC hour {hour}");
        assert_eq!(bucket["summedMs"], ms, "UTC hour {hour}");
    }
}

#[test]
fn desktop_markers_bound_work_time() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("codex");
    desktop_rollout(&root, SHARED_ID);
    let a = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    a.backup(&[SourceRoot { harness: Harness::Codex, root }], &Default::default()).unwrap();
    let id = &a.chat_list(&Default::default()).unwrap()["items"][0]["id"];
    let window = a
        .chat_window(
            &serde_json::from_value(json!({"id":id,"limit":100})).unwrap(),
            &Default::default(),
        )
        .unwrap();
    let turns: Vec<_> = window["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["footer"].as_object())
        .collect();
    assert_eq!(turns.len(), 4);
    let expected = [
        ("recorded", 110_000, "12:02:00", 3),
        ("derived", 65_000, "16:01:10", 17),
        ("derived", 120_000, "16:03:10", 20),
        ("recorded", 25_000, "16:04:30", 23),
    ];
    for (turn, (source, ms, end, ordinal)) in turns.iter().zip(expected) {
        assert_eq!(turn["facts"]["agentMs"], ms);
        assert_eq!(turn["durationSource"], source);
        let end = chrono::DateTime::parse_from_rfc3339(&format!("2026-11-10T{end}Z")).unwrap();
        assert_eq!(turn["endedAt"], end.timestamp_millis());
        assert_eq!(turn["lastOrdinal"], ordinal);
    }
    let second_prompt = chrono::DateTime::parse_from_rfc3339("2026-11-10T16:00:05Z").unwrap();
    assert_eq!(turns[1]["startedAt"], second_prompt.timestamp_millis());
    assert_eq!(turns[3]["endReason"], "interrupted");
    assert_eq!(turns[3]["facts"]["tokens"]["output"], 3);
    assert_clocks(&a);
}

#[test]
fn claude_duration_without_another_stretch_is_ignored() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("claude");
    let duration = |ms: i64| {
        json!({
            "type":"system", "subtype":"turn_duration", "durationMs":ms,
            "timestamp":EPOCH + ms, "sessionId":"c"
        })
    };
    claude_main(
        &root,
        "c",
        &[claude_user("c", "u", None, "/project", "question"), duration(30_000), duration(60_000)],
    );
    let a = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    a.backup(&[SourceRoot { harness: Harness::ClaudeCode, root }], &Default::default()).unwrap();
    let rows = a.chat_list(&Default::default()).unwrap();
    let id = rows["items"][0]["id"].as_str().unwrap();
    assert_eq!(a.chat_info(id).unwrap()["own"]["agentMs"], 30_000);
}
