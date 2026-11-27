//! Exercise prompt attribution through the published summary, directory and turn footers.
use super::{all, capture, fixtures, native, write};
use agent_history::{Archive, Harness};
use serde_json::{Value, json};

fn rows(archive: &Archive, id: &Value, view: &str) -> Vec<Value> {
    let query = serde_json::from_value(json!({"id":id,"view":view})).unwrap();
    archive.chat_window(&query, &Default::default()).unwrap()["rows"].as_array().unwrap().clone()
}

#[test]
fn claude_commands_and_notifications_keep_work_in_the_persons_turn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive");
    let root = dir.path().join("claude");
    drop(Archive::create_unencrypted(&path).unwrap());
    let model = vault_layout::path(&path, vault_layout::ArtifactId::AgentHistoryReadModel);
    let empty = std::fs::read(&model).unwrap();
    let archive = Archive::open(&path, b"").unwrap();
    let mut transcript = vec![];
    let mut previous = None;
    for (n, body) in [
        "First question",
        "<command-name>/model</command-name>",
        "<command-message>model</command-message>",
        "<command-args>new model</command-args>",
        "<local-command-caveat>internal</local-command-caveat>",
        "<local-command-stdout>Model changed</local-command-stdout>",
        "<bash-stdout>shell output</bash-stdout>",
        "<bash-stderr>shell error</bash-stderr>",
        "<task-notification>task finished</task-notification>",
    ]
    .iter()
    .enumerate()
    {
        let id = format!("u{n}");
        transcript.push(native::claude_user("chat", &id, previous.as_deref(), "/p", body));
        previous = Some(id);
    }
    transcript.extend([
        native::claude_reply("chat", "a1", previous.as_deref().unwrap(), "/p", "First answer"),
        native::claude_user("chat", "q2", Some("a1"), "/p", "Second question"),
        native::claude_reply("chat", "a2", "q2", "/p", "Second answer"),
    ]);
    native::claude_main(&root, "chat", &transcript);
    capture(&archive, Harness::ClaudeCode, &root);
    let check = |archive: &Archive| {
        let card = &all(archive)[0];
        assert_eq!((&card["messages"], &card["turns"]), (&json!(2), &json!(2)));
        assert_eq!(card["title"], "First question");
        let prompts = rows(archive, &card["id"], "prompts");
        assert_eq!(
            prompts.iter().map(|p| (&p["ordinal"], &p["preview"])).collect::<Vec<_>>(),
            [(&json!(0), &json!("First question")), (&json!(10), &json!("Second question"))]
        );
        let visible = rows(archive, &card["id"], "visible");
        for (id, turn) in [("a1", 0), ("a2", 10)] {
            let reply = visible.iter().find(|r| r["nativeId"] == id).unwrap();
            assert_eq!(reply["turnOrdinal"], turn);
            assert_eq!(reply["footer"]["ordinal"], turn);
        }
    };
    check(&archive);
    drop(archive);
    std::fs::remove_dir_all(root).unwrap();
    let archive = Archive::open(&path, b"").unwrap();
    check(&archive);
    drop(archive);
    std::fs::write(model, empty).unwrap();
    let archive = Archive::open(&path, b"").unwrap();
    archive.rebuild_from_retained_evidence(&Default::default()).unwrap();
    check(&archive);
}

#[test]
fn media_only_prompts_require_a_person_as_the_producer() {
    let dir = tempfile::tempdir().unwrap();
    for tool in [Harness::ClaudeCode, Harness::Pi, Harness::Codex, Harness::Deepseek] {
        let root = dir.path().join(tool.to_string());
        let archive =
            Archive::create_unencrypted(&dir.path().join(format!("archive-{tool}"))).unwrap();
        let expected = match tool {
            Harness::ClaudeCode => {
                let mut image = native::claude_user("chat", "photo", None, "/p", "");
                image["message"]["content"] = json!([{"type":"image","source":{"type":"base64","media_type":"image/png","data":"AQID"}}]);
                let mut injected = image.clone();
                injected["uuid"] = json!("generated");
                injected["promptSource"] = json!("system");
                let bash = native::claude_user(
                    "chat",
                    "command",
                    Some("photo"),
                    "/p",
                    "<bash-input>pwd</bash-input>",
                );
                let mut document = native::claude_user("chat", "doc", Some("command"), "/p", "");
                document["message"]["content"] = json!([{"type":"document","source":{"type":"base64","media_type":"application/pdf","data":"AQID"}}]);
                native::claude_main(&root, "chat", &[injected, image, bash, document]);
                vec![(1, ""), (2, "pwd"), (3, "")]
            }
            Harness::Pi => {
                let mut photo = fixtures::pi_message("p", Some("b"), "user", "");
                photo["message"]["content"] =
                    json!([{"type":"image","mimeType":"image/png","data":"AQID"}]);
                let shell = json!({"type":"message","id":"b","parentId":null,"message":{"role":"bashExecution","command":"pwd","output":"/p"}});
                write(
                    &root.join("sessions/chat.jsonl"),
                    &fixtures::jsonl(&[
                        json!({"type":"session","version":3,"id":"chat","cwd":"/p"}),
                        shell,
                        photo,
                    ]),
                );
                vec![(2, "")]
            }
            Harness::Codex => {
                let mut photo = native::codex_user("");
                photo["payload"]["content"] =
                    json!([{"type":"input_image","image_url":"data:image/png;base64,AQID"}]);
                let mut injected = photo.clone();
                injected["payload"]["provenance"] = json!("runtime");
                let voice = json!({"type":"event_msg","payload":{"type":"user_message","message":"","audio_references":[{"file_id":"fixture-audio"}]}});
                native::codex_rollout(
                    &root,
                    "2026-11-10T12-00-00",
                    "chat",
                    &[native::codex_meta("chat", "/p"), injected, photo, voice],
                );
                vec![(2, ""), (3, "")]
            }
            Harness::Deepseek => {
                let mut injected = native::deepseek_user(0, "");
                injected["data"]["source"]["kind"] = json!("runtime-context");
                injected["data"]["content"] =
                    json!([{"type":"file","attachment":{"name":"system.txt"}}]);
                let mut file = native::deepseek_user(1, "");
                file["data"]["content"] =
                    json!([{"type":"file","attachment":{"name":"draft.txt"}}]);
                write(
                    &native::deepseek_folder(&root, "chat").join("session.jsonl"),
                    &fixtures::jsonl(&[
                        native::deepseek_header("chat", 4, "/p"),
                        injected,
                        file,
                        native::deepseek_user(2, "Review it"),
                    ]),
                );
                vec![(2, ""), (3, "Review it")]
            }
            _ => unreachable!(),
        };
        capture(&archive, tool, &root);
        let card = &all(&archive)[0];
        assert_eq!(card["messages"], json!(expected.len()), "{tool}");
        assert_eq!(card["turns"], json!(expected.len()), "{tool}");
        if tool == Harness::ClaudeCode {
            assert_eq!(card["title"], "pwd");
        }
        let prompts = rows(&archive, &card["id"], "prompts");
        assert_eq!(prompts.len(), expected.len(), "{tool}");
        let visible = rows(&archive, &card["id"], "visible");
        for (prompt, (ordinal, preview)) in prompts.iter().zip(expected) {
            let row = visible.iter().find(|r| r["ordinal"] == ordinal).unwrap();
            assert_eq!(row["sender"], "person", "{tool} ordinal {ordinal}");
            assert_eq!(prompt["ordinal"], ordinal, "{tool}");
            assert_eq!(prompt["preview"], preview, "{tool}");
        }
    }
}

#[test]
fn codex_pasted_image_reads_back_from_the_prompt_row() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("codex");
    let archive = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    let mut prompt = native::codex_user("");
    prompt["payload"]["content"] =
        json!([{"type":"input_image","image_url":"data:image/png;base64,AQID"}]);
    native::codex_rollout(
        &root,
        "2026-11-10T12-00-00",
        "chat",
        &[native::codex_meta("chat", "/p"), prompt],
    );
    capture(&archive, Harness::Codex, &root);
    let id = &all(&archive)[0]["id"];
    let header = archive.chat_header(id.as_str().unwrap()).unwrap();
    let visible = rows(&archive, id, "visible");
    let row = visible.iter().find(|r| r["sender"] == "person").unwrap();
    let image = &row["attachments"][0];
    assert_eq!(image["mimeType"], "image/png");
    let query = serde_json::from_value(json!({
        "id":id, "publication":header["publication"], "sourceId":image["sourceId"],
        "ordinal":image["ordinal"], "key":image["key"], "offset":0, "limit":3
    }))
    .unwrap();
    assert_eq!(
        archive.chat_attachment(&query, &Default::default()).unwrap()["bytes"],
        json!([1, 2, 3])
    );
}
