//! Responsibilities: writing the smaller pi and DeepSeek corpora, with shell and write tool
//! calls, pi's own shell runs (`bashExecution`), thinking, injected text and metadata, and
//! the DeepSeek session that grows by appended zstd frames.
//! Not responsible for: the measured Claude Code and Codex shapes, which these tools were
//! not measured for.

use super::*;

/// A pi or DeepSeek corpus: ordinary sessions with tool calls, thinking, injected text
/// and metadata. Returns how many conversations it wrote.
pub fn small(
    corpus: &mut Corpus,
    projects: &[Project],
    mut r: Rng,
    harness: Harness,
    size: usize,
) -> usize {
    let root =
        if harness == Harness::Pi { corpus.pi.root.clone() } else { corpus.deepseek.root.clone() };
    let mut markers = Vec::new();
    let mut mark = |r: &mut Rng, class: Class, place: &'static str| {
        let text = r.marker();
        markers.push(Marker { harness, class, place, text: text.clone() });
        Some(text)
    };
    let mut written = 0;
    let mut sessions = 0;
    while written < size {
        let p = &projects[sessions % projects.len()];
        let id = r.uuid();
        let mut marks = Marks::default();
        let mut metadata = None;
        // pi's own shell run, typed by the person with `!`: its command and its output.
        let mut run = None;
        if sessions == 0 {
            let pi = harness == Harness::Pi;
            marks.person = mark(&mut r, Class::Person, "user message");
            marks.assistant = mark(&mut r, Class::Assistant, "assistant text");
            marks.thinking = mark(&mut r, Class::Thinking, "thinking block");
            marks.shell = mark(
                &mut r,
                Class::ShellCommand,
                if pi {
                    "bash toolCall arguments.command"
                } else {
                    "bash tool-call arguments.command"
                },
            );
            marks.tool_input = mark(
                &mut r,
                Class::ToolInput,
                if pi {
                    "write toolCall arguments.content (file contents)"
                } else {
                    "write tool-call arguments.content (file contents)"
                },
            );
            marks.tool_output = mark(&mut r, Class::ToolOutput, "bash tool result");
            if pi {
                run = Some((
                    mark(&mut r, Class::ShellCommand, "bashExecution.command").unwrap(),
                    mark(&mut r, Class::ToolOutput, "bashExecution.output").unwrap(),
                ));
            }
            if !pi {
                marks.attachment = mark(&mut r, Class::Attachment, "retained CSV bytes");
            }
            marks.injected = mark(
                &mut r,
                Class::Injected,
                if harness == Harness::Pi { "custom_message" } else { "developer message" },
            );
            metadata = mark(
                &mut r,
                Class::Envelope,
                if harness == Harness::Pi { "custom entry data" } else { "header agentPreset" },
            );
        }
        let target = r.range(60_000, 200_000);
        let mut lines: Vec<Value> = Vec::new();
        let mut frames: Vec<Vec<Value>> = Vec::new();
        let mut bytes = 0;
        let mut seq = 0u64;
        let mut parent: Option<String> = None;
        let mut turn = 0;
        while bytes < target {
            turn += 1;
            let mut frame = Vec::new();
            let prompt = tagged(r.text(40, 400), marks.person.take());
            let think = tagged(r.text(60, 300), marks.thinking.take());
            let command = tagged(format!("cargo test -p {}", p.name), marks.shell.take());
            let size = r.range(300, 8_000);
            let output = test_run(&mut r, p, size, marks.tool_output.take().as_deref());
            // A file the agent writes in the first turn, with the tool-input word in it.
            let written = marks.tool_input.take().map(|word| {
                let file = p.file(&mut r).clone();
                let size = r.range(400, 3_000);
                let mut content = String::new();
                for line in file.text().iter().cycle().take(1_000) {
                    if content.len() >= size {
                        break;
                    }
                    content.push_str(line);
                    content.push('\n');
                }
                content.push_str(&format!("// {word}\n"));
                (format!("{}/{}", p.cwd, file.path), content)
            });
            let write_call = format!("call_{}", r.hex(16));
            let reply = tagged(r.text(80, 800), marks.assistant.take());
            let injected = marks.injected.take();
            let call = format!("call_{}", r.hex(16));
            if harness == Harness::Pi {
                let mut entry = |kind: &str, fields: Value, r: &mut Rng| {
                    let id = r.hex(8);
                    let mut value = json!({"type":kind,"id":id,"parentId":parent,"timestamp":time(EPOCH_MS + bytes as i64)});
                    value.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
                    parent = Some(id);
                    value
                };
                if let Some(word) = &metadata {
                    lines.push(entry("custom", json!({"customType":"git-status","data":{"branch":format!("ops/{word}"),"dirty":false}}), &mut r));
                }
                if let Some(word) = injected {
                    lines.push(entry("custom_message", json!({"customType":"todo-reminder","content":tagged(prose(&mut r, 200), Some(word)),"display":true}), &mut r));
                }
                lines.push(entry("message", json!({"message":{"role":"user","content":[{"type":"text","text":prompt}],"timestamp":EPOCH_MS}}), &mut r));
                lines.push(entry("message", json!({"message":{"role":"assistant","content":[
                    {"type":"thinking","thinking":think,"thinkingSignature":base64(&r.bytes(600))},
                    {"type":"toolCall","id":call,"name":"bash","arguments":{"command":command}}],
                    "api":"anthropic-messages","provider":"anthropic","model":"claude-opus-4-5","stopReason":"toolUse",
                    "usage":{"input":10,"output":2,"cacheRead":0,"cacheWrite":0,"totalTokens":12,
                    "cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}},"timestamp":EPOCH_MS}}), &mut r));
                lines.push(entry("message", json!({"message":{"role":"toolResult","toolCallId":call,"toolName":"bash",
                    "content":[{"type":"text","text":output}],"isError":false,"timestamp":EPOCH_MS}}), &mut r));
                if let Some((path, content)) = &written {
                    lines.push(entry("message", json!({"message":{"role":"assistant","content":[
                        {"type":"toolCall","id":write_call,"name":"write","arguments":{"path":path,"content":content}}],
                        "api":"anthropic-messages","provider":"anthropic","model":"claude-opus-4-5","stopReason":"toolUse",
                        "usage":{"input":10,"output":2,"cacheRead":0,"cacheWrite":0,"totalTokens":12,
                        "cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}},"timestamp":EPOCH_MS}}), &mut r));
                    lines.push(entry("message", json!({"message":{"role":"toolResult","toolCallId":write_call,"toolName":"write",
                        "content":[{"type":"text","text":format!("Successfully wrote {} bytes to {path}", content.len())}],
                        "isError":false,"timestamp":EPOCH_MS}}), &mut r));
                }
                lines.push(entry("message", json!({"message":{"role":"assistant","content":[{"type":"text","text":reply}],
                    "api":"anthropic-messages","provider":"anthropic","model":"claude-opus-4-5","stopReason":"stop",
                    "usage":{"input":10,"output":2,"cacheRead":0,"cacheWrite":0,"totalTokens":12,
                    "cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}},"timestamp":EPOCH_MS}}), &mut r));
                if let Some((command, output)) = run.take() {
                    let size = r.range(300, 2_000);
                    let output = test_run(&mut r, p, size, Some(&output));
                    lines.push(entry("message", json!({"message":{"role":"bashExecution",
                        "command":format!("cargo test -p {} -- --nocapture {command}", p.name),
                        "output":output,"exitCode":0,"cancelled":false,"truncated":false,"timestamp":EPOCH_MS}}), &mut r));
                }
                metadata = None;
            } else {
                let mut event = |kind: &str, data: Value| {
                    seq += 1;
                    json!({"type":kind,"seq":seq,"time":EPOCH_MS + seq as i64,"data":data,"surfaceOp":"append"})
                };
                frame.push(event("turn/start", json!({"turn":turn})));
                frame.push(event("step/start", json!({"turn":turn,"step":1})));
                if let Some(word) = injected {
                    frame.push(event("developer/message", json!({"message":{"id":format!("msg_{}", r.hex(16)),
                        "role":"developer","source":{"kind":"runtime-context"},
                        "content":[{"type":"text","text":tagged(prose(&mut r, 200), Some(word))}]}})));
                }
                let mut content = vec![json!({"type":"text","text":prompt})];
                if let Some(word) = marks.attachment.take() {
                    use sha2::{Digest, Sha256};
                    let csv = format!("name,value\n{word},1\n");
                    let hash = hex::encode(Sha256::digest(csv.as_bytes()));
                    write(
                        &root.join("attachments/v1/file-objects").join(&hash[..2]).join(&hash),
                        csv.as_bytes(),
                    );
                    content.push(
                        json!({"type":"file","attachment":{"attachmentId":format!("sha256:{hash}"),
                        "bytes":csv.len(),"name":"statement.csv","mediaType":"text/csv"}}),
                    );
                }
                frame.push(event(
                    "user/message",
                    json!({"id":format!("msg_{}", r.hex(16)),"role":"user",
                    "source":{"kind":"user"},"content":content}),
                ));
                frame.push(event("request/header", json!({"reason":"initial","header":{"config":{"provider":"deepseek","model":"deepseek-v4"}}})));
                let arguments = json!({"command":command}).to_string();
                let write = written.as_ref().map(|(path, content)| {
                    (
                        json!({"path":path,"content":content}).to_string(),
                        path.clone(),
                        content.len(),
                    )
                });
                let mut content = vec![
                    json!({"type":"reasoning","text":think}),
                    json!({"type":"tool-call","id":call,"name":"bash","arguments":arguments}),
                ];
                if let Some((arguments, _, _)) = &write {
                    content.push(json!({"type":"tool-call","id":write_call,"name":"write","arguments":arguments}));
                }
                frame.push(event("assistant/message", json!({"turn":turn,"step":1,"stream":[],"message":{
                    "id":format!("msg_{}", r.hex(16)),"role":"assistant",
                    "source":{"kind":"model","provider":"deepseek","model":"deepseek-v4"},
                    "content":content},
                    "usage":{"inputTokens":100,"outputTokens":50,"cacheReadTokens":0,"totalTokens":150}})));
                frame.push(event(
                    "tool/call",
                    json!({"turn":turn,"step":1,"callId":call,"name":"bash","arguments":arguments}),
                ));
                frame.push(event(
                    "tool/result",
                    json!({"turn":turn,"step":1,"message":{"id":format!("msg_{}", r.hex(16)),
                    "role":"tool","source":{"kind":"tool","callId":call},"toolCallId":call,
                    "content":[{"type":"text","text":output}]}}),
                ));
                if let Some((arguments, path, bytes)) = write {
                    frame.push(event(
                        "tool/call",
                        json!({"turn":turn,"step":1,"callId":write_call,"name":"write","arguments":arguments}),
                    ));
                    frame.push(event(
                        "tool/result",
                        json!({"turn":turn,"step":1,"message":{"id":format!("msg_{}", r.hex(16)),
                        "role":"tool","source":{"kind":"tool","callId":write_call},"toolCallId":write_call,
                        "content":[{"type":"text","text":format!("Wrote {bytes} bytes to {path}")}]}}),
                    ));
                }
                frame.push(event("step/end", json!({"turn":turn,"step":1})));
                frame.push(event("step/start", json!({"turn":turn,"step":2})));
                frame.push(event("assistant/message", json!({"turn":turn,"step":2,"stream":[],"message":{
                    "id":format!("msg_{}", r.hex(16)),"role":"assistant",
                    "source":{"kind":"model","provider":"deepseek","model":"deepseek-v4"},
                    "content":[{"type":"text","text":reply}]},
                    "usage":{"inputTokens":100,"outputTokens":50,"cacheReadTokens":0,"totalTokens":150}})));
                frame.push(event("step/end", json!({"turn":turn,"step":2})));
                frame.push(event("turn/end", json!({"turn":turn,"reason":{"kind":"completed"}})));
                bytes += serde_json::to_vec(&frame).unwrap().len();
                frames.push(frame);
                continue;
            }
            bytes = lines.iter().map(|l| l.to_string().len() + 1).sum();
        }
        written += bytes;
        if harness == Harness::Pi {
            let folder = format!("--home-dev-{}--", p.name);
            let mut all = vec![
                json!({"type":"session","version":3,"id":id,"timestamp":time(EPOCH_MS),"cwd":p.cwd}),
            ];
            all.extend(lines);
            write(
                &root.join(format!("sessions/{folder}/2026-11-10T12-00-00Z_{id}.jsonl")),
                &jsonl(&all),
            );
        } else {
            let mut header = json!({"type":"session","version":4,"id":id,"createdAt":EPOCH_MS,"cwd":p.cwd,
                "isSeeded":false,"delegationDepth":0});
            if let Some(word) = metadata.take() {
                header["agentPreset"] = json!(word);
            }
            let file =
                root.join(format!("sessions/home-dev-{}/{id}/session.v4.jsonl.zstd", p.name));
            // One zstd frame per turn, as DeepSeek appends them; the session that grows
            // gets its last two turns at later backups.
            let mut bytes = zstd::stream::encode_all(jsonl(&[header]).as_slice(), 3).unwrap();
            let mut starts = Vec::new();
            for frame in &frames {
                starts.push(bytes.len());
                bytes.extend(zstd::stream::encode_all(jsonl(frame).as_slice(), 3).unwrap());
            }
            write(&file, &bytes);
            if sessions == 1 && frames.len() > Corpus::GROWTHS {
                corpus
                    .growing
                    .push((file.clone(), starts[frames.len() - Corpus::GROWTHS..].to_vec()));
            }
        }
        sessions += 1;
    }
    corpus.markers.extend(markers);
    sessions
}
