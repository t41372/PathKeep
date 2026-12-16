//! Codex writes a record for each command it ran when the command ends,
//! under the ID of the tool call that ran it: the agent's own call when it
//! called `exec_command`, or one Codex made up for a command its exec tool
//! ran, which names no call. The reader and the HTML export show every such
//! command as a step of its own: what it ran, how it went and how long it
//! took. The agent's tool calls count only the calls it made.
use super::export_pairs::{exported_calls, exported_html};
use super::{all, native, write};
use agent_history::{Archive, Harness, SourceRoot};
use serde_json::{Value, json};

const THREAD: &str = "01900000-0000-7000-8000-000000000023";
const TURN: &str = "01900000-0000-7000-8000-000000000021";

fn line(kind: &str, payload: Value) -> String {
    json!({"timestamp": native::TIME, "type": kind, "payload": payload}).to_string()
}

fn exec(id: &str, input: &str) -> String {
    line(
        "response_item",
        json!({"type":"custom_tool_call","status":"completed","call_id":id,"name":"exec","input":input}),
    )
}

fn answer(id: &str, output: &str) -> String {
    line("response_item", json!({"type":"custom_tool_call_output","call_id":id,"output":output}))
}

/// The record Codex writes when a command ends.
fn ran(id: &str, script: &str, output: &str, exit: i64, secs: u64, nanos: u64) -> String {
    let status = if exit == 0 { "completed" } else { "failed" };
    finished(json!({"type":"CommandExecution","id":id,
        "command":["/bin/zsh","-lc",script],"cwd":"/p","aggregated_output":output,
        "exit_code":exit,"duration":{"secs":secs,"nanos":nanos},
        "parsed_cmd":[{"type":"unknown","cmd":script}],"process_id":"41",
        "source":"unified_exec_startup","status":status}))
}

fn finished(item: Value) -> String {
    line(
        "event_msg",
        json!({"type":"item_completed","thread_id":THREAD,"turn_id":TURN,
            "completed_at_ms":1794312000200u64,"item":item}),
    )
}

fn saved(records: &[String]) -> (tempfile::TempDir, Archive, String, Vec<Value>) {
    let dir = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    let root = dir.path().join("codex");
    let meta = line(
        "session_meta",
        json!({"session_id":THREAD,"id":THREAD,"timestamp":native::TIME,"cwd":"/p",
            "originator":"Codex Desktop","cli_version":"0.167.1","source":"vscode",
            "history_mode":"paginated"}),
    );
    let prompt = "Run the tests, then serve the page";
    let head = [
        meta,
        line(
            "event_msg",
            json!({"type":"task_started","turn_id":TURN,"started_at":1794312000,
                "model_context_window":128000}),
        ),
        line(
            "turn_context",
            json!({"turn_id":TURN,"cwd":"/p","approval_policy":"never",
                "sandbox_policy":{"type":"read-only"},"model":"gpt-5","summary":"auto"}),
        ),
        line(
            "response_item",
            json!({"type":"message","role":"user","content":[{"type":"input_text","text":prompt}]}),
        ),
        line(
            "event_msg",
            json!({"type":"item_completed","thread_id":THREAD,"turn_id":TURN,
                "completed_at_ms":1794312000125u64,"item":{"type":"UserMessage","id":TURN,
                "content":[{"type":"text","text":prompt,"text_elements":[]}]}}),
        ),
    ];
    let lines: Vec<_> = head.into_iter().chain(records.iter().cloned()).collect();
    write(&root.join("sessions/rollout-commands.jsonl"), (lines.join("\n") + "\n").as_bytes());
    archive.backup(&[SourceRoot { harness: Harness::Codex, root }], &Default::default()).unwrap();
    let id = all(&archive)[0]["id"].as_str().unwrap().to_owned();
    let query = serde_json::from_value(json!({"id":id,"view":"visible"})).unwrap();
    let rows = archive.chat_window(&query, &Default::default()).unwrap()["rows"]
        .as_array()
        .unwrap()
        .clone();
    (dir, archive, id, rows)
}

fn ops(row: &Value) -> &Vec<Value> {
    row["operations"].as_array().unwrap()
}

/// The row of the command record that ran `script`.
fn command<'r>(rows: &'r [Value], script: &str) -> &'r Value {
    rows.iter()
        .find(|row| {
            row["kind"] == "event_msg.item_completed.CommandExecution"
                && row.to_string().contains(script)
        })
        .unwrap_or_else(|| panic!("the record of {script}"))
}

#[test]
fn each_command_codex_ran_is_a_named_step_and_not_another_tool_call() {
    let (_dir, archive, id, rows) = saved(&[
        // The tests end while their call waits.
        exec("call_tests", "cargo test -p demo"),
        ran(
            "exec-0001",
            "cargo test -p demo",
            "test result: FAILED. 3 passed; 1 failed",
            101,
            3,
            250_000_000,
        ),
        answer("call_tests", "Process exited with code 101"),
        // The call answers while the server still runs; its record comes when it stops.
        exec("call_serve", "npx serve ."),
        answer("call_serve", "Process running with session ID 7"),
        ran(
            "exec-0002",
            "npx serve .",
            "Serving on http://localhost:3000\nInterrupted.",
            130,
            56,
            0,
        ),
        // You said no to the next one.
        finished(json!({"type":"CommandExecution","id":"exec-0003",
            "command":["/bin/zsh","-lc","rm -rf build"],"cwd":"/p","aggregated_output":null,
            "exit_code":null,"duration":null,"parsed_cmd":[],"process_id":null,
            "source":"unified_exec_startup","status":"declined"})),
        line(
            "response_item",
            json!({"type":"message","role":"assistant",
                "content":[{"type":"output_text","text":"One test fails; the page ran until you stopped it."}]}),
        ),
    ]);
    // Every result answers a call in the conversation: none is a tool with no name.
    let calls: Vec<_> = rows
        .iter()
        .flat_map(ops)
        .filter(|op| op["kind"] == "call")
        .map(|op| &op["callId"])
        .collect();
    for result in rows.iter().flat_map(ops).filter(|op| op["kind"] == "result") {
        assert!(calls.contains(&&result["callId"]), "{result}");
    }
    for (script, output, status, ms) in [
        ("cargo test -p demo", "test result: FAILED. 3 passed; 1 failed", "error", json!(3250)),
        ("npx serve .", "Serving on http://localhost:3000\nInterrupted.", "error", json!(56000)),
        ("rm -rf build", "", "denied", Value::Null),
    ] {
        let row = command(&rows, script);
        let ops = ops(row);
        assert_eq!(
            (&ops[0]["kind"], &ops[0]["name"], &ops[0]["command"]),
            (&json!("call"), &json!("command"), &json!(true)),
            "{row}"
        );
        assert_eq!(ops[1]["kind"], "result");
        assert_eq!(ops[0]["callId"], ops[1]["callId"]);
        assert_eq!((&ops[1]["status"], &ops[1]["durationMs"]), (&json!(status), &ms), "{row}");
        assert_eq!(row["parts"][0]["kind"], "callInput");
        assert_eq!(row["parts"][0]["text"], format!("command\n{script}"));
        // One that printed nothing has no output to show.
        let printed: Vec<_> = row["parts"].as_array().unwrap()[1..]
            .iter()
            .map(|part| (part["kind"].as_str().unwrap(), part["text"].as_str().unwrap()))
            .collect();
        let expected = if output.is_empty() { vec![] } else { vec![("callResult", output)] };
        assert_eq!(printed, expected, "{row}");
    }
    // The agent called its exec tool twice. The commands it ran aren't calls of
    // its own, so neither they nor the two that failed count again.
    let info = archive.chat_info(&id).unwrap();
    assert_eq!((&info["own"]["calls"], &info["own"]["failedCalls"]), (&json!(2), &json!(0)));
    // The HTML file shows the same five steps, each with its name, in one group
    // that counts the calls and the commands apart.
    let html = exported_html(&archive, &id);
    let exported = exported_calls(&html);
    assert_eq!(exported.len(), 5);
    assert!(exported.iter().all(|(named, _)| *named), "{exported:?}");
    assert_eq!(exported.iter().filter(|(_, call)| call.contains("Interrupted.")).count(), 1);
    assert!(html.contains("Used 2 tools · ran 3 commands"), "{html}");
    assert!(
        exported
            .iter()
            .any(|(_, call)| call.contains("rm -rf build") && call.contains("You denied it"))
    );
}

#[test]
fn a_command_record_under_its_calls_id_leaves_that_calls_output_with_it() {
    // The agent called `exec_command` itself, so Codex names the command's
    // record by that call's ID. The call keeps the output the model saw; the
    // command shows all of it, its exit and its time, under an ID of its own.
    let call = json!({"type":"function_call","name":"exec_command","call_id":"call_build",
        "arguments":json!({"cmd":"cargo build","workdir":"/p"}).to_string()});
    let (_dir, archive, id, rows) = saved(&[
        line("response_item", call),
        line(
            "response_item",
            json!({"type":"function_call_output","call_id":"call_build","output":"Compiling demo"}),
        ),
        ran("call_build", "cargo build", "Compiling demo\nFinished", 0, 1, 500_000_000),
    ]);
    let output =
        rows.iter().find(|row| row["kind"] == "response_item.function_call_output").unwrap();
    assert_eq!(ops(output)[0]["kind"], "result");
    let row = command(&rows, "Finished");
    let ops = ops(row);
    assert_eq!((&ops[0]["kind"], &ops[0]["name"]), (&json!("call"), &json!("command")), "{row}");
    assert_ne!(ops[0]["callId"], "call_build");
    assert_eq!((&ops[1]["status"], &ops[1]["durationMs"]), (&json!("ok"), &json!(1500)));
    assert_eq!(row["parts"][0]["text"], "command\ncargo build");
    assert_eq!(archive.chat_info(&id).unwrap()["own"]["calls"], 1);
    let html = exported_html(&archive, &id);
    assert!(html.contains("Used 1 tool · ran 1 command"), "{html}");
    let exported = exported_calls(&html);
    assert_eq!(exported.len(), 2);
    assert!(exported[0].1.contains("Compiling demo") && !exported[0].1.contains("Finished"));
}
