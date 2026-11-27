//! Synthetic agent families exercise the published clocks, including offline upgrades.
use super::*;

const HOUR: i64 = 3600;
const NOW: &str = "2026-11-12T23:00:00Z";

fn unfinished(seconds: i64) -> Value {
    at(claude_reply("c", "progress", "u", "/work", "In progress"), seconds)
}

fn child_file(root: &Path, id: &str, mut rows: Vec<Value>) {
    for row in &mut rows {
        row["agentId"] = json!(id);
        row["isSidechain"] = json!(true);
    }
    support::write(
        &root.join(format!("{CLAUDE_PROJECT}/c/subagents/agent-{id}.jsonl")),
        &jsonl(&rows),
    );
}

fn backup(root: &Path, harness: Harness, archive: &Path) -> (Archive, String) {
    let a = Archive::create_unencrypted(archive).unwrap();
    a.backup(&[SourceRoot { harness, root: root.to_owned() }], &Default::default()).unwrap();
    let id =
        a.chat_list(&Default::default()).unwrap()["items"][0]["id"].as_str().unwrap().to_owned();
    (a, id)
}

fn unsettled_child(tail: Vec<Value>, seconds: i64) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("logs");
    claude_main(&root, "c", &[prompt()]);
    let mut rows = vec![prompt(), unfinished(60)];
    rows.extend(tail);
    child_file(&root, "worker", rows);
    let (a, id) = backup(&root, Harness::ClaudeCode, &temp.path().join("archive"));
    let child = a.reader_children(&a.reader_header(&id).unwrap(), None, 1).unwrap().remove(0);
    assert_eq!(a.chat_info(&child).unwrap()["own"]["agentMs"], seconds * 1000);
    assert_eq!(footers(&a, &child)[0]["facts"]["agentMs"], seconds * 1000);
    assert_eq!(a.chat_info(&child).unwrap()["total"]["summedAgentMs"], seconds * 1000);
}

#[test]
fn reader_sender_subagent_task() {
    // The agent that sent the subagent wrote its task: a program's message, not the person's.
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("logs");
    claude_main(&root, "c", &[prompt()]);
    child_file(&root, "worker", vec![prompt(), answer("done", 60)]);
    let (a, id) = backup(&root, Harness::ClaudeCode, &temp.path().join("archive"));
    let child = a.reader_children(&a.reader_header(&id).unwrap(), None, 1).unwrap().remove(0);
    let q = serde_json::from_value(json!({ "id": child })).unwrap();
    let page = a.chat_window(&q, &Default::default()).unwrap();
    let task = page["rows"].as_array().unwrap().iter().find(|r| r["role"] == "user").unwrap();
    assert_eq!(task["sender"], "program");
    assert_eq!(task["turnNumber"], Value::Null);
    assert_eq!(a.chat_info(&child).unwrap()["own"]["messages"], 0);
}

#[test]
fn task_notification_after_thirty_idle_hours() {
    let at = 60 + 30 * HOUR;
    unsettled_child(vec![wake("wake", at), answer("last", at + 120)], 180);
}

#[test]
fn interrupt_after_twenty_idle_hours() {
    unsettled_child(vec![input("stop", "[Request interrupted by user]", 60 + 20 * HOUR)], 60);
}

#[test]
fn only_a_later_wake_after_finished_work_settles_the_clock() {
    let mut meta = input("meta", "Context", 20);
    meta["isMeta"] = true.into();
    let mut summary = input("summary", "Compacted context", 165);
    summary["isCompactSummary"] = true.into();
    let rows = [
        prompt(),
        meta,
        unfinished(100),
        wake("queued", 80),
        at(json!({"type":"system","subtype":"compact_boundary","sessionId":"c"}), 160),
        summary,
        wait_call("Bash", 180),
        wake("during-call", 180 + 2 * HOUR),
        result(190 + 2 * HOUR),
        wake("after-result", DAY),
        answer("last", DAY + 10),
    ];
    let (_temp, a, id) = capture(Harness::ClaudeCode, &rows);
    assert_eq!(a.chat_info(&id).unwrap()["own"]["agentMs"], (200 + 2 * HOUR) * 1000);
    // With a long first loop the presence tail is capped. Reading begins at the
    // guard's settle even though the next human prompt arrives after the wake.
    let mut peer = input("peer", "Status", HOUR + 100);
    peer["origin"] = json!({"kind":"peer"});
    let rows = [
        prompt(),
        unfinished(HOUR),
        peer,
        input("next", "Follow up", HOUR + 360),
        answer("done", HOUR + 370),
    ];
    let (_temp, a, _) = capture(Harness::ClaudeCode, &rows);
    assert_eq!(overview(&a)["presentMs"], (900 + 360 + 10) * 1000);
}

#[test]
fn native_loop_duration_survives_notification_after_last_result() {
    let mut notification = wake("wake", 30);
    notification["timestamp"] = json!("2026-11-10T12:00:30.300Z");
    let mut marker = duration(31, 30);
    marker["durationMs"] = json!(30200);
    let rows = [
        prompt(),
        wait_call("Bash", 10),
        result(30),
        notification,
        marker,
        unfinished(35),
        wake("later", 3600),
        answer("last", 3601),
    ];
    let (_temp, a, id) = capture(Harness::ClaudeCode, &rows);
    let turn = &footers(&a, &id)[0];
    // The next stretch starts at the notification, even when the CLI writes its
    // duration marker after the notification.
    assert_eq!(turn["facts"]["agentMs"], 30_200 + 4700 + 1000);
    assert_eq!(clock_intervals(&a), [(0, 30200), (30300, 35000), (3600000, 3601000)]);
}

fn parallel_family(root: &Path) {
    let start = -2 * HOUR;
    let mut launch = wait_call("Agent", start + 600);
    launch["message"]["content"] = json!((0..3).map(|i| json!({"type":"tool_use","id":format!("launch-{i}"),"name":"Agent","input":{"description":format!("Assignment {i}")}})).collect::<Vec<_>>());
    claude_main(root, "c", &[at(prompt(), start), launch, answer("parent", start + HOUR)]);
    for i in 0..3 {
        let mut assignment = at(prompt(), start + 600);
        assignment["sourceToolUseID"] = json!(format!("launch-{i}"));
        child_file(root, &format!("worker-{i}"), vec![assignment, answer("done", start + 3000)]);
    }
}

#[test]
fn parallel_assignments_count_once_on_the_clock_and_separately_in_the_sum() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("logs");
    parallel_family(&root);
    let (a, id) = backup(&root, Harness::ClaudeCode, &temp.path().join("archive"));
    let hour = HOUR * 1000;
    let project = &a.project_list().unwrap()["items"][0];
    for range in ["today", "7d", "1y", "all"] {
        for scope in [Value::Null, project["id"].clone()] {
            let data = report(
                &a,
                json!({"range":range,"projectId":scope}),
                "UTC",
                TIME,
                Default::default(),
            );
            let k = &data["overview"];
            assert_eq!(k["conversationCount"], 1);
            assert_eq!(k["subagentCount"], 3);
            assert_eq!(k["agentBusyMs"], hour);
            assert_eq!(k["agentSummedMs"], 3 * hour);
            let card = &data["breakdowns"]["longest"][0];
            assert_eq!(card["agentMsInRange"], hour);
            assert_eq!(card["ownAgentMsInRange"], hour);
            assert_eq!(card["summedAgentMsInRange"], 3 * hour);
            assert_eq!(data["calendar"]["busyMs"], hour);
            assert_eq!(data["breakdowns"]["topProjects"][0]["summedMs"], 3 * hour);
            for section in ["series", "work"] {
                if section == "work" && !scope.is_null() {
                    continue;
                }
                let bin = data[section]["buckets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|b| b["busyMs"] == hour)
                    .unwrap();
                assert_eq!(bin["summedMs"], 3 * hour);
            }
        }
    }
    assert_eq!(project["summedAgentMs"], 3 * hour);
    let info = a.chat_info(&id).unwrap();
    assert_eq!(info["own"]["agentMs"], hour);
    assert_eq!(info["total"]["agentMs"], hour);
    assert_eq!(info["total"]["summedAgentMs"], 3 * hour);
    assert_eq!(footers(&a, &id)[0]["facts"]["agentMs"], hour);
    let summary = &a.chat_list(&Default::default()).unwrap()["items"][0];
    assert_eq!(summary["agentMs"], hour);
    assert_eq!(summary["summedAgentMs"], 3 * hour);
    assert_eq!(summary["ownAgentMs"], hour);
    let child = a.reader_children(&a.reader_header(&id).unwrap(), None, 1).unwrap().remove(0);
    a.mark_conversation(
        &child,
        &ConversationMark { trash: Some(true), ..Default::default() },
        true,
    )
    .unwrap();
    let visible = report(&a, json!({"range":"today"}), "UTC", TIME, Default::default());
    assert_eq!(visible["work"]["buckets"][10]["summedMs"], 140 * 60000);
    assert_eq!(a.project_list().unwrap()["items"][0]["summedAgentMs"], 140 * 60000);

    // A two-hour solo conversation outranks the one-hour parallel family.
    let solo = "solo";
    claude_main(
        &root,
        solo,
        &[
            claude_user(solo, "q", None, "/work", "Solo job"),
            at(claude_reply(solo, "a", "q", "/work", "Complete"), 2 * HOUR),
        ],
    );
    a.backup(&[SourceRoot { harness: Harness::ClaudeCode, root }], &Default::default()).unwrap();
    let ranked = report(&a, json!({"range":"today"}), "UTC", TIME, Default::default());
    assert_eq!(ranked["breakdowns"]["longest"][0]["agentMsInRange"], 2 * hour);
    assert_eq!(ranked["breakdowns"]["longest"][1]["conversationId"], id);
}

#[test]
fn desktop_child_finishes_on_the_day_after_its_parent() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("logs");
    let child = "22222222-2222-4222-8222-222222222222";
    for (id, offset) in [(SHARED_ID, 0), (child, DAY)] {
        let mut meta = codex_meta(id, "/work");
        meta["payload"]["originator"] = json!("Codex Desktop");
        if id == child {
            meta["payload"]["source"] =
                json!({"subagent":{"thread_spawn":{"parent_thread_id":SHARED_ID}}});
            meta["payload"]["subagent_history_start_ordinal"] = 1.into();
        }
        codex_rollout(
            &root,
            "2026-11-10T12-00-00",
            id,
            &[
                meta,
                start(offset),
                at(codex_user("Task"), offset + 1),
                at(codex_reply(id, "reply", "Done"), offset + 10),
                end(offset + 65, offset + 60, 60),
            ],
        );
    }
    let (a, id) = backup(&root, Harness::Codex, &temp.path().join("archive"));
    let project = &a.project_list().unwrap()["items"][0]["id"];
    for scope in [Value::Null, project.clone()] {
        let data =
            report(&a, json!({"range":"7d","projectId":scope}), "UTC", NOW, Default::default());
        assert_eq!(data["overview"]["agentBusyMs"], 120000);
        assert_eq!(data["calendar"]["activeDays"], 2);
        assert_eq!(data["calendar"]["busyMs"], 120000);
    }
    assert_eq!(a.chat_info(&id).unwrap()["total"]["agentMs"], 120000);
    for (trash, expected_days) in [(true, 0), (false, 2)] {
        a.mark_conversation(
            &id,
            &ConversationMark { trash: Some(trash), ..Default::default() },
            true,
        )
        .unwrap();
        let data = report(&a, json!({"range":"7d"}), "UTC", NOW, Default::default());
        assert_eq!(data["calendar"]["activeDays"], expected_days);
    }
}

#[test]
fn offline_family_rebuilds_previous_renderer_time_on_open() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("logs");
    let archive = temp.path().join("archive");
    claude_main(&root, "c", &[prompt(), answer("parent", 60)]);
    child_file(
        &root,
        "worker",
        vec![at(prompt(), 120), unfinished(180), wake("wake", DAY), answer("last", DAY + 120)],
    );
    let (a, id) = backup(&root, Harness::ClaudeCode, &archive);
    let old_head = a.reader_header(&id).unwrap().publication;
    a.project_list().unwrap();
    drop(a);
    std::fs::remove_dir_all(root).unwrap();
    let db = rusqlite::Connection::open(vault_layout::path(
        &archive,
        vault_layout::ArtifactId::AgentHistoryReadModel,
    ))
    .unwrap();
    db.execute_batch(
        "UPDATE ah_reader_version SET renderer=10 WHERE state='published';
        UPDATE ah_chat_summary SET totals=own WHERE root=1;
        UPDATE ah_project_rollup SET ms=60000;",
    )
    .unwrap();
    drop(db);
    let a = Archive::open(&archive, b"").unwrap();
    assert_ne!(a.reader_header(&id).unwrap().publication, old_head);
    assert_eq!(a.chat_info(&id).unwrap()["total"]["agentMs"], 240000);
    assert_eq!(a.project_list().unwrap()["items"][0]["summedAgentMs"], 240000);
    assert_eq!(
        report(&a, json!({"range":"7d"}), "UTC", NOW, Default::default())["overview"]["agentBusyMs"],
        240000
    );
}
