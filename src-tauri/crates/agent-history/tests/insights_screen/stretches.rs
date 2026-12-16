//! Native transcripts exercise turn timing through backup, the reader and Insights.
use super::*;
use support::fixtures::SHARED_ID;

const DAY: i64 = 86_400;
fn at(mut row: Value, seconds: i64) -> Value {
    row["timestamp"] = json!(
        chrono::DateTime::from_timestamp_millis(EPOCH + seconds * 1000).unwrap().to_rfc3339()
    );
    row
}

fn capture(harness: Harness, rows: &[Value]) -> (tempfile::TempDir, Archive, String) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("logs");
    match harness {
        Harness::ClaudeCode => {
            claude_main(&root, "c", rows);
        }
        Harness::Codex => {
            codex_rollout(&root, "2026-11-10T12-00-00", SHARED_ID, rows);
        }
        Harness::Pi => pi_log(&root, "pi", rows),
        _ => unreachable!(),
    }
    let a = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    a.backup(&[SourceRoot { harness, root }], &Default::default()).unwrap();
    let id = a.list_sessions(&Default::default()).unwrap().items[0].id.clone();
    (temp, a, id)
}

fn footers(a: &Archive, id: &str) -> Vec<Value> {
    let q = serde_json::from_value(json!({"id":id,"limit":100})).unwrap();
    a.chat_window(&q, &Default::default()).unwrap()["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r.get("footer").filter(|f| f.is_object()).cloned())
        .collect()
}

fn clock_intervals(a: &Archive) -> Vec<(i64, i64)> {
    // Inspect the individual pieces before the report merges overlapping work.
    let db = rusqlite::Connection::open_with_flags(
        vault_layout::path(a.root(), vault_layout::ArtifactId::AgentHistoryReadModel),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    type ClockInput = (Vec<(u32, u32)>, Vec<(u32, bool)>);
    let mut stmt =
        db.prepare("SELECT hour,data FROM ah_insight_clock_input ORDER BY hour").unwrap();
    let mut query = stmt.query([]).unwrap();
    let mut spans = Vec::new();
    while let Some(row) = query.next().unwrap() {
        let hour: i64 = row.get(0).unwrap();
        let data: Vec<u8> = row.get(1).unwrap();
        let (pieces, _) = postcard::from_bytes::<ClockInput>(&data).unwrap();
        spans.extend(pieces.into_iter().map(|(s, e)| {
            (hour * 3_600_000 + i64::from(s) - EPOCH, hour * 3_600_000 + i64::from(e) - EPOCH)
        }));
    }
    spans
}

fn desktop(mut row: Value) -> Value {
    row["entrypoint"] = json!("claude-desktop");
    row
}

fn prompt() -> Value {
    claude_user("c", "u", None, "/work", "Question")
}
fn input(id: &str, text: &str, seconds: i64) -> Value {
    at(claude_user("c", id, Some("u"), "/work", text), seconds)
}
fn answer(id: &str, seconds: i64) -> Value {
    let mut row = claude_reply("c", id, "u", "/work", "Answer");
    row["message"]["stop_reason"] = json!("end_turn");
    at(row, seconds)
}
fn wake(id: &str, seconds: i64) -> Value {
    input(id, "<task-notification>ready</task-notification>", seconds)
}
fn duration(seconds: i64, measured: i64) -> Value {
    at(
        json!({"type":"system","subtype":"turn_duration","durationMs":measured*1000,"sessionId":"c"}),
        seconds,
    )
}
fn wait_call(name: &str, seconds: i64) -> Value {
    let mut call = claude_tool_call("c", "call", "u", "/work", json!({}));
    call["message"]["content"][0]["name"] = json!(name);
    at(call, seconds)
}
fn result(seconds: i64) -> Value {
    let mut row = input("result", "", seconds);
    row["message"]["content"] =
        json!([{"type":"tool_result","tool_use_id":"call-call","content":"OK"}]);
    row
}

#[test]
fn desktop_wakes_leave_idle_days_empty() {
    let mut meta = input("meta", "Metadata", 5 * DAY + 200);
    meta["isMeta"] = json!(true);
    let mut follow = input("follow", "Follow up", 7 * DAY);
    follow["promptSource"] = json!("unrecognised");
    let rows = [
        prompt(),
        answer("a", 10),
        wake("wake", 5 * DAY),
        answer("b", 5 * DAY + 20),
        meta,
        follow,
        answer("c", 7 * DAY + 30),
    ]
    .map(desktop);
    let (_temp, a, id) = capture(Harness::ClaudeCode, &rows);
    let turns = footers(&a, &id);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0]["facts"]["agentMs"], 60_000);
    let data =
        report(&a, json!({"range":"30d"}), "UTC", "2026-11-17T23:00:00Z", Default::default());
    assert_eq!(data["overview"]["agentBusyMs"], 60_000);
    assert_eq!(data["overview"]["presentMs"], 10_000);
    assert_eq!(data["calendar"]["busyMs"], 60_000);
    let days = data["series"]["buckets"].as_array().unwrap();
    for (bin, seconds) in days[days.len() - 8..].iter().zip([10, 0, 0, 0, 0, 20, 0, 30]) {
        assert_eq!(bin["busyMs"], seconds * 1000);
        assert_eq!(bin["summedMs"], seconds * 1000);
    }
}

#[test]
fn cli_loop_clocks_clip_to_each_unpaused_stretch() {
    let rows = [
        prompt(),
        answer("a", 150),
        duration(151, 120),
        wake("one", 10800),
        answer("b", 10860),
        duration(10861, 10860),
        wake("two", 14400),
        wait_call("AskUserQuestion", 14420),
        result(18020),
        answer("c", 18050),
        duration(18051, 40),
    ];
    let (_temp, a, id) = capture(Harness::ClaudeCode, &rows);
    let own = &a.chat_info(&id).unwrap()["own"];
    assert_eq!(own["agentMs"], 220_000);
    assert_eq!(own["recordedTurns"], 1);
    let data =
        report(&a, json!({"range":"today"}), "UTC", "2026-11-10T23:00:00Z", Default::default());
    let hours = &data["work"]["buckets"];
    for (hour, seconds) in [(12, 120), (15, 60), (16, 20), (17, 20)] {
        assert_eq!(hours[hour]["busyMs"], seconds * 1000);
    }
}

#[test]
fn derived_edit_wait_excludes_the_person() {
    check_derived_wait("Write");
}
#[test]
fn derived_question_wait_excludes_the_person() {
    check_derived_wait("AskUserQuestion");
}
fn check_derived_wait(tool: &str) {
    let rows = [prompt(), wait_call(tool, 10), result(18 * 3600 + 10), answer("a", 18 * 3600 + 30)]
        .map(desktop);
    let (_temp, a, id) = capture(Harness::ClaudeCode, &rows);
    let turn = &footers(&a, &id)[0];
    assert_eq!(turn["facts"]["agentMs"], 30_000, "{tool}");
    assert_eq!(turn["durationSource"], "derived");
}

fn start(seconds: i64) -> Value {
    at(json!({"type":"event_msg","payload":{"type":"task_started"}}), seconds)
}
fn end(written: i64, completed: i64, elapsed: i64) -> Value {
    at(
        json!({"type":"event_msg","payload":{"type":"task_complete","completed_at":EPOCH/1000+completed,"duration_ms":elapsed*1000}}),
        written,
    )
}
fn reply(id: &str, seconds: i64) -> Value {
    at(codex_reply(SHARED_ID, id, "Answer"), seconds)
}

#[test]
fn codex_compaction_after_prompted_task_owns_its_clock() {
    let rows = [
        codex_meta(SHARED_ID, "/work"),
        start(0),
        codex_user("Question"),
        reply("a", 10),
        end(21, 20, 15),
        start(3600),
        at(json!({"type":"compacted","payload":{"message":"summary"}}), 3601),
        reply("b", 3610),
        end(3720, 3670, 50),
    ];
    let (_temp, a, id) = capture(Harness::Codex, &rows);
    let turns = footers(&a, &id);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0]["facts"]["agentMs"], 65_000);
    assert_eq!(clock_intervals(&a), [(5_000, 20_000), (3_620_000, 3_670_000)]);
    assert_eq!(turns[0]["durationSource"], "recorded");
    let data =
        report(&a, json!({"range":"today"}), "UTC", "2026-11-10T23:00:00Z", Default::default());
    assert_eq!(data["work"]["buckets"][13]["busyMs"], 50_000);
}

#[test]
fn codex_child_tasks_publish_three_separate_intervals() {
    let mut header = codex_meta(SHARED_ID, "/work");
    header["payload"]["parent_thread_id"] = json!("22222222-2222-4222-8222-222222222222");
    let mut rows = vec![header];
    for (i, seconds) in [0, 2 * DAY, 5 * DAY].into_iter().enumerate() {
        rows.extend([
            start(seconds),
            at(codex_user("Parent instruction"), seconds + 1),
            reply(&format!("answer-{i}"), seconds + 10),
            end(seconds + 35, seconds + 30, 20),
        ]);
    }
    let (_temp, a, id) = capture(Harness::Codex, &rows);
    let turns = footers(&a, &id);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0]["facts"]["agentMs"], 60_000);
    assert_eq!(turns[0]["durationSource"], "recorded");
    assert_eq!(
        clock_intervals(&a),
        [0, 2 * DAY, 5 * DAY].map(|s| ((s + 10) * 1000, (s + 30) * 1000))
    );
}

#[test]
fn pi_empty_error_reply_settles_before_next_prompt() {
    let mut error = at(pi_message("a", Some("u"), "assistant", ""), 30);
    error["message"]["content"] = json!([]);
    error["message"]["stopReason"] = json!("error");
    let rows = [
        pi_message("u", None, "user", "Question"),
        error,
        at(pi_message("v", Some("a"), "user", "Next"), DAY),
    ];
    let (_temp, a, id) = capture(Harness::Pi, &rows);
    assert_eq!(a.chat_info(&id).unwrap()["own"]["agentMs"], 30_000);
}

#[test]
fn desktop_page_context_before_prompt_is_idle() {
    let mut rows =
        vec![codex_meta(SHARED_ID, "/work"), codex_user("Question"), reply("a", 30), start(DAY)];
    rows[0]["payload"]["originator"] = json!("Codex Desktop");
    for name in ["codex_apps_open_page", "codex_apps_selected_page_part_1_of_1"] {
        let page = json!({"type":"response_item","payload":{
            "type":"function_call_output","name":name,"namespace":"agent","output":"page"
        }});
        rows.push(at(page, DAY + 1));
    }
    rows.push(at(codex_user("Next"), DAY + 3));
    let (_temp, a, id) = capture(Harness::Codex, &rows);
    assert_eq!(footers(&a, &id)[0]["facts"]["agentMs"], 30_000);
}

#[test]
fn copied_marker_uses_its_own_row_time() {
    let rows = [
        codex_meta(SHARED_ID, "/work"),
        start(3600),
        at(codex_user("Question"), 3600),
        end(3600, 600, 500),
    ];
    let (_temp, a, id) = capture(Harness::Codex, &rows);
    let turn = &footers(&a, &id)[0];
    assert_eq!(turn["facts"]["agentMs"], 0);
    assert_eq!(turn["durationSource"], "derived");
}

#[test]
fn streamed_closing_reply_and_synthetic_refusal() {
    let first = answer("a", 10);
    let mut part = answer("part", 20);
    part["message"]["id"] = first["message"]["id"].clone();
    part["message"]["stop_reason"] = Value::Null;
    let mut synthetic = answer("error", 3600);
    synthetic["message"]["model"] = json!("<synthetic>");
    synthetic["message"]["stop_reason"] = json!("refusal");
    let rows = [
        prompt(),
        first,
        part,
        duration(22, 30),
        wake("wake", 120),
        wait_call("Read", 140),
        synthetic,
        wake("noise", DAY),
    ];
    let (_temp, a, id) = capture(Harness::ClaudeCode, &rows);
    let own = &a.chat_info(&id).unwrap()["own"];
    assert_eq!(own["agentMs"], 40_000);
    assert_eq!(own["derivedTurns"], 1);
}

fn overview(a: &Archive) -> Value {
    report(a, json!({"range":"today"}), "UTC", "2026-11-10T23:00:00Z", Default::default())["overview"].clone()
}

fn user_rows(a: &Archive, id: &str) -> Vec<(Value, Value)> {
    let q = serde_json::from_value(json!({"id":id,"limit":100})).unwrap();
    a.chat_window(&q, &Default::default()).unwrap()["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["role"] == "user" && row["parts"][0]["kind"] == "text")
        .map(|row| (row["turnOrdinal"].clone(), row["parts"][0]["text"].clone()))
        .collect()
}

#[test]
fn presence_running_codex_task() {
    let mut header = codex_meta(SHARED_ID, "/work");
    header["payload"]["originator"] = json!("Codex Desktop");
    header["payload"]["source"] = json!("vscode");
    let rows = [
        header,
        start(0),
        codex_user("Question"),
        reply("a", 30),
        at(codex_user("Another detail"), 600),
        reply("b", 1199),
        end(1203, 1200, 1198),
    ];
    let (_temp, a, id) = capture(Harness::Codex, &rows);
    let turns = footers(&a, &id);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0]["facts"]["agentMs"], 1_198_000);
    assert_eq!(turns[0]["durationSource"], "recorded");
    assert_eq!(
        user_rows(&a, &id),
        [(json!(2), json!("Question")), (json!(2), json!("Another detail"))]
    );
    assert_eq!(overview(&a)["presentMs"], 1_200_000);
}

fn queued() -> Value {
    at(
        json!({"type":"attachment","uuid":"queue","sessionId":"c","attachment":{
        "type":"queued_command","commandMode":"prompt","prompt":"Another detail"}}),
        600,
    )
}
fn check_queued(delivered: bool) {
    let mut rows = vec![prompt(), wait_call("Read", 20), result(40), queued()];
    if delivered {
        rows.push(input("delivery", "Another detail", 605));
    }
    rows.push(at(claude_reply("c", "progress", "queue", "/work", "Still working"), 900));
    rows.push(answer("a", 1200));
    let (_temp, a, id) = capture(Harness::ClaudeCode, &rows);
    let own = &a.chat_info(&id).unwrap()["own"];
    assert_eq!(footers(&a, &id).len(), 1);
    assert_eq!(own["messages"], 2);
    assert_eq!(own["turns"], 1);
    let q = serde_json::from_value(json!({"id":id,"limit":100})).unwrap();
    let window = a.chat_window(&q, &Default::default()).unwrap();
    assert!(window["rows"].as_array().unwrap().iter().any(|r| r["ordinal"] == 3
        && r["role"] == "user"
        && r["parts"][0]["text"] == "Another detail"
        && r["turnOrdinal"] == 0));
    assert_eq!(overview(&a)["presentMs"], 1_200_000);
}
#[test]
fn presence_queued_prompt() {
    check_queued(false);
}
#[test]
fn presence_queued_then_delivered() {
    check_queued(true);
}

#[test]
fn presence_reading_the_reply() {
    for (gap, expected) in [(360, 1270), (900, 1810), (2400, 910)] {
        let rows = [
            at(prompt(), -3 * 3600),
            answer("a", -2 * 3600),
            input("next", "Next", -2 * 3600 + gap),
            answer("b", 10 - 2 * 3600 + gap),
        ];
        let (_temp, a, _) = capture(Harness::ClaudeCode, &rows);
        assert_eq!(overview(&a)["presentMs"], expected * 1000);
    }

    // The same six-minute reading interval spans two local days.
    let rows = [
        at(prompt(), 10 * 3600),
        answer("a", 12 * 3600 - 120),
        input("next", "Next", 12 * 3600 + 240),
        answer("b", 12 * 3600 + 250),
    ];
    let (_temp, a, _) = capture(Harness::ClaudeCode, &rows);
    assert_eq!(overview(&a)["presentMs"], 17 * 60_000);
    let next_day =
        report(&a, json!({"range":"today"}), "UTC", "2026-11-11T12:00:00Z", Default::default());
    assert_eq!(next_day["overview"]["presentMs"], 250_000);
}

fn check_program(harness: Harness, rows: &[Value]) {
    let (_temp, a, id) = capture(harness, rows);
    let q = serde_json::from_value(json!({"id":id})).unwrap();
    let page = a.chat_window(&q, &Default::default()).unwrap();
    let row = page["rows"].as_array().unwrap().iter().find(|r| r["role"] == "user").unwrap();
    assert_eq!(row["sender"], "program");
    assert_eq!(row["turnNumber"], Value::Null);
    assert_eq!(a.chat_header(&id).unwrap()["promptCount"], 0);
    let q = serde_json::from_value(json!({"id":id,"view":"prompts"})).unwrap();
    let prompts = a.chat_window(&q, &Default::default()).unwrap();
    assert_eq!(prompts["rows"], json!([]));
    assert_eq!(prompts["total"], 0);
    let own = &a.chat_info(&id).unwrap()["own"];
    assert_eq!(own["messages"], 0);
    assert_eq!(own["turns"], 1);
    let k = overview(&a);
    assert_eq!(k["presentMs"], 0);
    assert_eq!(k["timedHumanMessages"], 0);
    assert_eq!(k["conversationCount"], 1);
    assert_eq!(k["agentSummedMs"], 60_000);
    assert!(k["tokens"]["output"].as_i64().unwrap() > 0);
}
fn program_codex(origin: &str) {
    let mut header = codex_meta(SHARED_ID, "/work");
    header["payload"]["originator"] = json!(origin);
    header["payload"]["source"] = json!("exec");
    check_program(
        Harness::Codex,
        &[
            header,
            start(0),
            codex_user("Run"),
            at(
                json!({"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":7,"output_tokens":3,"cached_input_tokens":0}}}}),
                30,
            ),
            end(61, 60, 60),
        ],
    );
}
#[test]
fn presence_exec() {
    program_codex("codex_exec");
}
#[test]
fn presence_claude_started_codex() {
    program_codex("Claude Code");
}
#[test]
fn presence_sdk_cli() {
    let rows = [prompt(), answer("a", 60)].map(|mut r| {
        r["entrypoint"] = json!("sdk-cli");
        r
    });
    check_program(Harness::ClaudeCode, &rows);
}

#[path = "message_origin.rs"]
mod message_origin;

#[path = "subagent_time.rs"]
mod subagent_time;
