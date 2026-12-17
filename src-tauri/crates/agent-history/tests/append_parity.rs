//! Responsibilities: prove that a conversation backed up while it grew reads exactly like the
//! same file backed up once: every result relation of the served heads, row for row.
//! Not responsible for: what the relations hold (fact_parity's frozen cases) or timing.
//! Failure modes, written down before the code: a new version keeps a row the grown file no
//! longer produces (an open turn's end, a call before its result, an input before its UI
//! copy settled); a changed row is not written again; a row of the old version stays visible
//! next to its replacement; a subagent's rows disappear when its parent grows.
#[allow(dead_code)]
#[path = "support/fact_parity.rs"]
mod fact_parity;
#[allow(dead_code)]
#[path = "support/fixtures.rs"]
mod fixtures;
#[path = "support/native.rs"]
mod native;

use agent_history::{Archive, Harness, SourceRoot};
use native::*;
use serde_json::{Value, json};
use std::path::Path;

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

const SESSION: &str = "aaaaaaaa-1111-4111-8111-00000000000a";
const CWD: &str = "/synthetic/append";

fn claude_result(uuid: &str, parent: &str, call: &str, text: &str) -> Value {
    json!({"type":"user","uuid":uuid,"parentUuid":parent,"sessionId":SESSION,"timestamp":TIME,
        "cwd":CWD,"version":"2.1.322","entrypoint":"cli",
        "message":{"role":"user","content":[{"type":"tool_result","tool_use_id":call,"content":text}]}})
}

/// A Claude conversation whose first call's result comes two turns later, with a subagent.
fn claude_rows() -> Vec<Value> {
    vec![
        // Shown with its own record until the first turn begins, then with that turn.
        claude_attachment(SESSION, "f0", Path::new("/synthetic/append/notes.txt")),
        claude_user(SESSION, "u1", None, CWD, "start the work"),
        claude_tool_call(SESSION, "a1", "u1", CWD, json!({"command":"ls"})),
        claude_reply(SESSION, "a2", "a1", CWD, "looking"),
        claude_user(SESSION, "u2", Some("a2"), CWD, "and then"),
        claude_tool_call(SESSION, "a3", "u2", CWD, json!({"command":"pwd"})),
        claude_result("r3", "a3", "call-a3", "/synthetic"),
        claude_reply(SESSION, "a4", "r3", CWD, "here"),
        claude_user(SESSION, "u3", Some("a4"), CWD, "finish"),
        claude_result("r1", "u3", "call-a1", "late listing"),
        claude_reply(SESSION, "a5", "r1", CWD, "done"),
    ]
}

/// A Codex rollout: a prompt and its UI copy, which pair only once the next turn begins.
fn codex_rows() -> Vec<Value> {
    let ui = |id: &str, text: &str| {
        json!({"timestamp":TIME,"type":"event_msg","payload":{"type":"item_completed","thread_id":fixtures::SHARED_ID,
            "turn_id":format!("turn-{id}"),"item":{"type":"UserMessage","id":id,"content":[{"type":"text","text":text}]}}})
    };
    let call = json!({"timestamp":TIME,"type":"response_item","payload":{"type":"function_call",
        "name":"shell","arguments":"{\"command\":[\"ls\"]}","call_id":"call-1"}});
    let output = json!({"timestamp":TIME,"type":"response_item","payload":{"type":"function_call_output",
        "call_id":"call-1","output":"listing"}});
    vec![
        codex_meta(fixtures::SHARED_ID, CWD),
        codex_user("first question"),
        ui("ui-1", "first question"),
        call,
        codex_reply(fixtures::SHARED_ID, "r-1", "first answer"),
        output,
        codex_user("second question"),
        ui("ui-2", "second question"),
        codex_reply(fixtures::SHARED_ID, "r-2", "second answer"),
    ]
}

fn write_claude(root: &Path, rows: &[Value]) {
    claude_main(root, SESSION, rows);
    claude_subagent(root, SESSION, "agent-x.jsonl", "x", CWD, "look around");
}

fn write_codex(root: &Path, rows: &[Value]) {
    codex_rollout(root, "2026-11-10T12-00-00", fixtures::SHARED_ID, rows);
}

fn backup(a: &Archive, harness: Harness, root: &Path) {
    a.backup(
        &[SourceRoot { harness, root: root.into() }],
        &agent_history::capture::BackupOptions { read_git: false, ..Default::default() },
    )
    .unwrap();
}

/// Backs up `rows` once whole, and again cut at each of `cuts` in turn before the whole;
/// the two archives must hold the same relations.
fn check(harness: Harness, rows: &[Value], store: fn(&Path, &[Value]), cuts: &[usize]) {
    let t = tempfile::tempdir().unwrap();
    let whole = t.path().join("whole");
    store(&whole, rows);
    let once = Archive::create_unencrypted(&t.path().join("once")).unwrap();
    backup(&once, harness, &whole);
    let expected = fact_parity::relations(&once);
    assert_ne!(expected["ah_chat_turn"][0], 0, "the whole file has turns");

    let grown = t.path().join("grown");
    let steps = Archive::create_unencrypted(&t.path().join("steps")).unwrap();
    for &cut in cuts {
        store(&grown, &rows[..cut]);
        backup(&steps, harness, &grown);
    }
    store(&grown, rows);
    backup(&steps, harness, &grown);
    assert_eq!(fact_parity::relations(&steps), expected, "{harness:?} cut at {cuts:?}");
}

#[test]
fn a_claude_conversation_backed_up_as_it_grew_reads_like_one_backup() {
    let rows = claude_rows();
    for cut in 1..rows.len() {
        check(Harness::ClaudeCode, &rows, write_claude, &[cut]);
    }
    check(Harness::ClaudeCode, &rows, write_claude, &[1, 3, 6, 9]);
    check(Harness::ClaudeCode, &rows, write_claude, &[1, 2, 4, 5, 7, 8, 10]);
}

#[test]
fn a_codex_rollout_backed_up_as_it_grew_reads_like_one_backup() {
    let rows = codex_rows();
    for cut in 2..rows.len() {
        check(Harness::Codex, &rows, write_codex, &[cut]);
    }
    check(Harness::Codex, &rows, write_codex, &[2, 4, 7]);
    check(Harness::Codex, &rows, write_codex, &[3, 5, 6, 8]);
}
