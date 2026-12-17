//! The three permitted labels have distinct words, with forbidden words beyond their cutoffs.
use super::*;
use real_shape::Class;
use serde_json::{Value, json};

pub(super) const TITLE: &str = "delegatedtitlemarker";
pub(super) const DESCRIPTION: &str = "launchdescriptionmarker";
pub(super) const ARGUMENT: &str = "giantargumentmarker";

fn write(path: PathBuf, rows: &[Value]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = rows.iter().map(Value::to_string).collect::<Vec<_>>().join("\n") + "\n";
    fs::write(path, text).unwrap();
}

pub(super) fn add(corpus: &mut Corpus) {
    let project = corpus.claude.root.join("projects/-label-project");
    let assignment = format!("{TITLE} {} assignmenttailmarker", "x".repeat(180));
    write(
        project.join("parent.jsonl"),
        &[
            json!({"type":"user","sessionId":"parent","uuid":"p","message":{"role":"user","content":"Inspect the change"}}),
            json!({"type":"assistant","sessionId":"parent","uuid":"a","parentUuid":"p","message":{"id":"msg","role":"assistant","content":[{
                "type":"tool_use","id":"launch","name":"Task","input":{"description":format!("{DESCRIPTION} {} descriptiontailmarker","x".repeat(180)),"prompt":assignment}
            }]}}),
        ],
    );
    write(
        project.join("parent/subagents/agent-child.jsonl"),
        &[
            json!({"type":"user","sessionId":"parent","uuid":"child","agentId":"child","isSidechain":true,"message":{"role":"user","content":assignment}}),
        ],
    );
    corpus.claude_conversations += 1;
    let mut file =
        serde_json::to_vec(&json!({"type":"session_meta","payload":{"id":"giant-label"}})).unwrap();
    file.push(b'\n');
    for _ in 0..4 {
        file.resize(file.len() + 8 * 1024 * 1024, b' ');
        file.push(b'\n');
    }
    serde_json::to_writer(&mut file,&json!({"type":"response_item","payload":{"type":"function_call","name":"read","call_id":"read","arguments":{
        "path":format!("{ARGUMENT} {} argumenttailmarker","x".repeat(220)),"opaque":"unusedargumentmarker"
    }}})).unwrap();
    file.push(b'\n');
    fs::write(
        corpus.codex.root.join("sessions/rollout-giant-label.jsonl.zst"),
        zstd::encode_all(file.as_slice(), 1).unwrap(),
    )
    .unwrap();
    corpus.codex_conversations += 1;
    for (harness, text) in [
        (Harness::ClaudeCode, "assignmenttailmarker"),
        (Harness::ClaudeCode, "descriptiontailmarker"),
        (Harness::Codex, "argumenttailmarker"),
        (Harness::Codex, "unusedargumentmarker"),
    ] {
        corpus.markers.push(Marker {
            harness,
            class: Class::ToolInput,
            place: "outside the permitted label",
            text: text.into(),
        });
    }
}
