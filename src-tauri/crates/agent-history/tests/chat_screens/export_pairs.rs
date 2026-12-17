//! The HTML export pairs a tool's result with its call as the reader does,
//! when the result is in a later record: Pi writes the reply and its call in
//! one record and the result in the next; Claude Code can too, with an image
//! in the result.
use super::{all, capture, fixtures, native, write};
use agent_history::Archive;
use serde_json::{Value, json};

/// The calls of an exported page: whether each names its tool (an output kept
/// without its call is only called that), and its HTML.
pub(super) fn exported_calls(html: &str) -> Vec<(bool, String)> {
    html.split("<li><details class=\"call\">")
        .skip(1)
        .map(|call| {
            let call = call.split("</div></details></li>").next().unwrap();
            (!call.contains("<span class=\"name\">tool output</span>"), call.to_owned())
        })
        .collect()
}

/// The conversation exported as one HTML page, thinking and tools shown.
pub(super) fn exported_html(archive: &Archive, conv: &str) -> String {
    let header = archive.chat_header(conv).unwrap();
    let q = serde_json::from_value(
        json!({"id":conv,"format":"html","publication":header["publication"]}),
    )
    .unwrap();
    let mut out = Vec::new();
    archive.export_conversation(&q, &mut out, true, true).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn html_export_shows_each_result_at_its_call_as_the_reader_does() {
    // Pi writes the reply and its call in one record and the result in the
    // next: the reader shows the result at the call, by its rule (the call just
    // before it with that ID, one answer to a call, at most a window apart),
    // and the file must too.
    let t = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    let root = t.path().join("pi");
    let usage = json!({"input":10,"output":2,"cacheRead":0,"cacheWrite":0,"totalTokens":12,
        "cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}});
    let mut records = vec![
        json!({"type":"session","version":3,"id":"pi-pairs","timestamp":native::TIME,"cwd":"/work/pairs"}),
    ];
    let mut push = |message: Value| {
        let n = records.len();
        let parent = (n > 1).then(|| format!("m{}", n - 1));
        records.push(json!({"type":"message","id":format!("m{n}"),"parentId":parent,
            "timestamp":native::TIME,"message":message}));
    };
    let reply = |text: &str, call: Option<(&str, &str, Value)>| {
        let mut content = vec![json!({"type":"text","text":text})];
        if let Some((id, name, arguments)) = call {
            content.push(json!({"type":"toolCall","id":id,"name":name,"arguments":arguments}));
        }
        json!({"role":"assistant","content":content,"api":"anthropic-messages",
            "provider":"synthetic-provider","model":"synthetic-model","stopReason":"toolUse",
            "timestamp":native::EPOCH,"usage":usage})
    };
    let result = |id: &str, text: &str| {
        json!({"role":"toolResult","toolCallId":id,"toolName":"bash",
            "content":[{"type":"text","text":text}],"isError":false,"timestamp":native::EPOCH})
    };
    // Longer than a window row holds: the file reads the whole record.
    let long = format!("ls-output {} END-OF-LISTING", "x".repeat(300_000));
    push(json!({"role":"user","content":[{"type":"text","text":"Check the folder"}],
        "timestamp":native::EPOCH}));
    push(reply("Looking at the folder.", Some(("call-ls", "bash", json!({"command":"ls -la"})))));
    push(result("call-ls", &long));
    // One answer to a call: the second result stands on its own.
    push(reply("Reading it.", Some(("call-read", "read", json!({"path":"notes.txt"})))));
    push(result("call-read", "first-answer"));
    push(result("call-read", "second-answer"));
    // The same ID twice: the result answers the call just before it.
    push(reply("Once.", Some(("call-same", "bash", json!({"command":"echo one"})))));
    push(reply("Twice.", Some(("call-same", "bash", json!({"command":"echo two"})))));
    push(result("call-same", "same-id-answer"));
    // More than a window between them: the result stands on its own.
    push(reply("A long wait.", Some(("call-far", "bash", json!({"command":"sleep far"})))));
    for n in 0..210 {
        push(reply(&format!("Still waiting {n}."), None));
    }
    push(result("call-far", "far-answer"));
    write(
        &root.join("sessions/--work-pairs--/2026-11-10T12-00-00Z_pi-pairs.jsonl"),
        &fixtures::jsonl(&records),
    );
    capture(&archive, agent_history::Harness::Pi, &root);
    let conv = all(&archive)[0]["id"].as_str().unwrap().to_owned();
    let html = exported_html(&archive, &conv);
    let calls = exported_calls(&html);
    let named = |line: &str| {
        let found: Vec<_> =
            calls.iter().filter(|(named, call)| *named && call.contains(line)).collect();
        assert_eq!(found.len(), 1, "one call {line}");
        found[0].1.clone()
    };
    let ls = named("ls -la");
    assert!(ls.contains("END-OF-LISTING"), "the listing, read whole, at its call");
    assert_eq!(html.matches("END-OF-LISTING").count(), 1, "the listing once");
    assert!(named("notes.txt").contains("first-answer"));
    assert!(!named("notes.txt").contains("second-answer"));
    assert!(named("echo two").contains("same-id-answer"));
    assert!(named("echo one").contains("This tool has no output."));
    assert!(named("sleep far").contains("This tool has no output."));
    let alone: Vec<_> = calls.iter().filter(|(named, _)| !named).map(|(_, call)| call).collect();
    assert_eq!(alone.len(), 2, "only the second answer and the far one stand alone");
    assert!(alone[0].contains("second-answer"));
    assert!(alone[1].contains("far-answer"));

    // Claude Code: a reply and its call in one record, the result with an
    // image in the next. The image goes with the result to the call.
    let claude = t.path().join("claude");
    let id = "5f0d7e10-1d1c-4d0e-9a52-3a4c2f6b7e01";
    let cwd = "/work/shots";
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
    native::claude_main(
        &claude,
        id,
        &[
            native::claude_user(id, "u1", None, cwd, "Show me the page"),
            json!({"type":"assistant","uuid":"a1","parentUuid":"u1","sessionId":id,
                "timestamp":native::TIME,"cwd":cwd,"version":"2.1.322","entrypoint":"cli",
                "message":{"id":"response-a1","role":"assistant","model":"synthetic-model",
                    "content":[{"type":"text","text":"Taking a screenshot."},
                        {"type":"tool_use","id":"call-shot","name":"Screenshot","input":{"url":"https://example.test/page"}}],
                    "usage":{"input_tokens":10,"output_tokens":2}}}),
            json!({"type":"user","uuid":"r1","parentUuid":"a1","sessionId":id,
                "timestamp":native::TIME,"cwd":cwd,"version":"2.1.322","entrypoint":"cli",
                "message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"call-shot",
                    "content":[{"type":"text","text":"shot-taken"},
                        {"type":"image","source":{"type":"base64","media_type":"image/png","data":png}}]}]}}),
            native::claude_reply(id, "a2", "r1", cwd, "Here it is."),
        ],
    );
    capture(&archive, agent_history::Harness::ClaudeCode, &claude);
    let conv = all(&archive).into_iter().find(|row| row["harness"] == "claude-code").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let html = exported_html(&archive, &conv);
    let calls = exported_calls(&html);
    assert_eq!(calls.len(), 1, "one call, its result and image with it");
    assert!(calls[0].0);
    assert!(calls[0].1.contains("shot-taken"));
    assert!(calls[0].1.contains("data:image/png;base64,"));
    assert_eq!(html.matches("data:image/png;base64,").count(), 1);
}

/// A failed edit changed nothing. Failure modes: the file keeps the change it asked for and
/// drops the error that says why; the group counts its lines as changed, so a failed edit
/// and the retry that worked read as twice the change; its own row shows +N −M as if it had
/// changed the file; the edit that worked loses its diff or its count.
#[test]
fn html_export_shows_why_an_edit_failed_and_counts_only_the_edit_that_worked() {
    let t = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    let root = t.path().join("pi");
    let usage = json!({"input":10,"output":2,"cacheRead":0,"cacheWrite":0,"totalTokens":12,
        "cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}});
    let edit = |id: &str, old: &str, new: &str| {
        json!({"type":"toolCall","id":id,"name":"edit",
            "arguments":{"path":"notes.txt","oldText":old,"newText":new}})
    };
    let result = |n: usize, id: &str, text: &str, error: bool| {
        json!({"type":"message","id":format!("m{n}"),"parentId":format!("m{}", n - 1),
            "timestamp":native::TIME,"message":{"role":"toolResult","toolCallId":id,
            "toolName":"edit","content":[{"type":"text","text":text}],"isError":error,
            "timestamp":native::EPOCH}})
    };
    let records = vec![
        json!({"type":"session","version":3,"id":"pi-edits","timestamp":native::TIME,"cwd":"/work/edits"}),
        json!({"type":"message","id":"m1","parentId":null,"timestamp":native::TIME,
            "message":{"role":"user","content":[{"type":"text","text":"Fix the typos"}],
            "timestamp":native::EPOCH}}),
        json!({"type":"message","id":"m2","parentId":"m1","timestamp":native::TIME,
            "message":{"role":"assistant","content":[{"type":"text","text":"Fixing both."},
                edit("call-miss", "teh dog", "the dog"), edit("call-hit", "teh cat", "the cat")],
            "api":"anthropic-messages","provider":"synthetic-provider","model":"synthetic-model",
            "stopReason":"toolUse","timestamp":native::EPOCH,"usage":usage}}),
        result(3, "call-miss", "Could not find the exact text in notes.txt", true),
        result(4, "call-hit", "Successfully replaced text in notes.txt.", false),
    ];
    write(
        &root.join("sessions/--work-edits--/2026-11-10T12-00-00Z_pi-edits.jsonl"),
        &fixtures::jsonl(&records),
    );
    capture(&archive, agent_history::Harness::Pi, &root);
    let conv = all(&archive)[0]["id"].as_str().unwrap().to_owned();
    let html = exported_html(&archive, &conv);
    let calls = exported_calls(&html);
    let call = |line: &str| {
        let found: Vec<_> = calls.iter().filter(|(_, call)| call.contains(line)).collect();
        assert_eq!(found.len(), 1, "one call changing {line}");
        found[0].1.clone()
    };
    let (missed, worked) = (call("the dog"), call("the cat"));
    let why = missed.find("Could not find the exact text in notes.txt").expect("why it failed");
    let asked = missed.find("Proposed change, not made").expect("what it asked for, so named");
    assert!(why < asked && asked < missed.find("the dog").unwrap(), "{missed}");
    assert!(!missed.contains("class=\"add\""), "no lines changed: {missed}");
    assert!(worked.contains("<span class=\"add\">+1</span>"), "{worked}");
    assert!(worked.contains("the cat"));
    assert!(html.contains("changed +1 −1 lines"), "only the edit that worked counts");
    assert!(!html.contains("changed +2 −2 lines"));
}
