//! Read synthetic rollout lines through backup and the published conversation.
//! Keep the two native message representations independent, as the writers do.
use super::{all, native, write};
use agent_history::{Archive, Harness, SourceRoot};
use serde_json::{Value, json};

const TURN: &str = "01900000-0000-7000-8000-000000000001";
const NEXT: &str = "01900000-0000-7000-8000-000000000002";
const THREAD: &str = "01900000-0000-7000-8000-000000000003";
const PHOTO: &str = r#"{"type":"input_image","image_url":"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==","detail":"high"}"#;

fn line(kind: &str, payload: &str) -> String {
    format!(r#"{{"timestamp":"{}","type":"{kind}","payload":{payload}}}"#, native::TIME)
}

fn text(s: &str) -> String {
    format!(r#"{{"type":"input_text","text":{}}}"#, json!(s))
}

fn model(contents: &[String], metadata: Option<String>) -> String {
    let metadata = metadata.map_or_else(String::new, |m| {
        format!(r#","internal_chat_message_metadata_passthrough":{m}"#)
    });
    line(
        "response_item",
        &format!(
            r#"{{"type":"message","role":"user","content":[{}]{metadata}}}"#,
            contents.join(",")
        ),
    )
}

fn labels(turn: &str, kinds: &[&str], provenance: &[Value]) -> Option<String> {
    let sources = if provenance.is_empty() {
        String::new()
    } else {
        let entries: Vec<_> = provenance.iter().map(|p| json!({"provenance":p})).collect();
        format!(r#","content_item_metadata":{}"#, json!(entries))
    };
    Some(format!(
        r#"{{"turn_id":"{turn}","create_time":1794312000.125,"content_item_kinds":{}{sources}}}"#,
        json!(kinds)
    ))
}

fn started(turn: &str) -> String {
    line(
        "event_msg",
        &format!(
            r#"{{"type":"task_started","turn_id":"{turn}","started_at":1794312000,"model_context_window":128000,"collaboration_mode_kind":"default"}}"#
        ),
    )
}

fn context(turn: &str) -> String {
    line(
        "turn_context",
        &format!(
            r#"{{"turn_id":"{turn}","cwd":"/p","approval_policy":"never","sandbox_policy":{{"type":"read-only"}},"model":"gpt-5","summary":"auto"}}"#
        ),
    )
}

fn completed(turn: &str, words: &str, media: &str) -> String {
    completed_content(
        turn,
        &format!(r#"{{"type":"text","text":{},"text_elements":[]}}{media}"#, json!(words)),
    )
}

fn completed_content(turn: &str, content: &str) -> String {
    line(
        "event_msg",
        &format!(
            r#"{{"type":"item_completed","thread_id":"{THREAD}","turn_id":"{turn}","item":{{"type":"UserMessage","id":"{turn}","content":[{content}]}},"completed_at_ms":1794312000125}}"#
        ),
    )
}

fn read(version: &str, records: &[String], expected: &[&str], unread: usize) -> Vec<Value> {
    let dir = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    let root = dir.path().join("codex");
    let meta = line(
        "session_meta",
        &format!(
            r#"{{"session_id":"{THREAD}","id":"{THREAD}","timestamp":"{}","cwd":"/p","originator":"Codex Desktop","cli_version":"{version}","source":"vscode","history_mode":"paginated"}}"#,
            native::TIME
        ),
    );
    let rollout = [meta, records.join("\n"), String::new()].join("\n");
    write(&root.join("sessions/rollout-synthetic.jsonl"), rollout.as_bytes());
    let backup = archive
        .backup(&[SourceRoot { harness: Harness::Codex, root }], &Default::default())
        .unwrap();
    let card = &all(&archive)[0];
    let rows = |view| {
        let query = serde_json::from_value(json!({"id":card["id"],"view":view})).unwrap();
        archive.chat_window(&query, &Default::default()).unwrap()["rows"]
            .as_array()
            .unwrap()
            .clone()
    };
    let previews: Vec<_> = rows("prompts").into_iter().map(|p| p["preview"].clone()).collect();
    assert_eq!(previews, expected);
    let visible = rows("visible");
    let people: Vec<_> = visible.iter().filter(|r| r["sender"] == "person").collect();
    assert_eq!(people.len(), expected.len());
    let notes: Vec<_> = backup.issues.iter().filter(|d| d.code == "record-unrecognized").collect();
    assert_eq!(notes.len(), usize::from(unread != 0), "{notes:?}");
    if unread != 0 {
        assert_eq!(notes[0].detail, Some(unread.to_string()));
    }
    for row in people {
        for chip in
            row["attachments"].as_array().unwrap().iter().filter(|c| c["availability"] == "inline")
        {
            let header = archive.chat_header(card["id"].as_str().unwrap()).unwrap();
            let q = serde_json::from_value(json!({"id":card["id"],"publication":header["publication"],"sourceId":chip["sourceId"],"ordinal":chip["ordinal"],"key":chip["key"],"offset":45,"limit":3})).unwrap();
            assert_eq!(
                archive.chat_attachment(&q, &Default::default()).unwrap()["bytes"],
                json!([0, 0, 0])
            );
        }
    }
    visible
}

fn inserted(kind: &str, body: &str, provenance: &[Value]) {
    let records = [
        started(TURN),
        model(&[text(body)], labels(TURN, &[kind], provenance)),
        completed(TURN, "My request", ""),
    ];
    read("0.167.1", &records, &["My request"], 0);
}

#[test]
fn selected_page_is_application_context() {
    inserted(
        "additional_content.codex_apps_selected_page_part_1_of_1",
        "<external_codex_apps_selected_page_part_1_of_1>Selected page</external_codex_apps_selected_page_part_1_of_1>",
        &[],
    );
}

#[test]
fn agents_md_can_omit_the_directory() {
    inserted(
        "agents_md.instructions",
        "# AGENTS.md instructions\n\n<INSTRUCTIONS>\nUse tabs\n</INSTRUCTIONS>",
        &[json!({"type":"agents_md"})],
    );
}

#[test]
fn daemon_and_goal_steering_are_hidden_in_model_only_turns() {
    for source in ["daemon_recovery", "goal"] {
        let kind = format!("{source}.internal_context");
        let body = format!(
            "<codex_internal_context source=\"{source}\">\nContinue\n</codex_internal_context>"
        );
        read(
            "0.167.1",
            &[
                started(TURN),
                model(&[text(&body)], labels(TURN, &[&kind], &[])),
                started(NEXT),
                completed(NEXT, "Next request", ""),
            ],
            &["Next request"],
            0,
        );
    }
}

#[test]
fn shell_transcript_is_generated_context() {
    inserted(
        "shell.user_command",
        "<user_shell_command>\n<command>\npwd\n</command>\n<result>\nExit code: 0\nDuration: 0.0001 seconds\nOutput:\n/p\n</result>\n</user_shell_command>",
        &[],
    );
}

#[test]
fn harness_provenance_does_not_override_legacy_model_only_text() {
    read(
        "0.167.1",
        &[model(
            &[text("Truncation notice")],
            labels(TURN, &["unknown"], &[json!({"type":"harness","hook":false})]),
        )],
        &["Truncation notice"],
        0,
    );
}

#[test]
fn unknown_plain_text_uses_legacy_model_only_attribution() {
    read(
        "0.167.1",
        &[model(&[text("Unattributed")], labels(TURN, &["unknown"], &[]))],
        &["Unattributed"],
        0,
    );
}

#[test]
fn image_preparation_and_ui_input_are_one_message() {
    let blocks = [
        text("<image name=[Image #1] path=\"/p/diagram.png\">"),
        PHOTO.into(),
        text("</image>"),
        text("Compare the diagrams"),
        text(
            "Codex could not read the local image at `/p/missing.png`: No such file or directory (os error 2)",
        ),
    ];
    let ui = r#"{"type":"local_image","path":"/p/diagram.png"},{"type":"text","text":"Compare the diagrams","text_elements":[]},{"type":"local_image","path":"/p/missing.png"}"#;
    let visible = read(
        "0.167.1",
        &[
            started(TURN),
            model(
                &blocks,
                labels(
                    TURN,
                    &["user.text", "user.image", "user.text", "user.text", "user.text"],
                    &[],
                ),
            ),
            line("event_msg", r#"{"type":"token_count","info":null,"rate_limits":null}"#),
            completed_content(TURN, ui),
        ],
        &["Compare the diagrams"],
        0,
    );
    assert!(visible.iter().all(|r| r["ordinal"] != 2));
    let person = visible.iter().find(|r| r["sender"] == "person").unwrap();
    assert_eq!(
        person["attachments"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["availability"] == "inline")
            .count(),
        1
    );
}

#[test]
fn mixed_labels_preserve_literal_user_markup_and_exclude_generated_text() {
    let literal = "<environment_context>quoted</environment_context>";
    let records = [model(
        &[text("Generated instructions"), text(literal)],
        labels(TURN, &["agents_md.instructions", "user.text"], &[]),
    )];
    let people = read("0.167.1", &records, &[literal], 0);
    let person = people.iter().find(|r| r["sender"] == "person").unwrap();
    let shown: Vec<_> = person["parts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["omitted"].is_null())
        .map(|p| &p["text"])
        .collect();
    assert_eq!(shown, [&json!(literal)]);
}

#[test]
fn older_desktop_unfinished_turn_has_no_delivery_receipt() {
    let blocks =
        [text("<image name=[Image #1]>"), PHOTO.into(), text("</image>"), text("First attempt")];
    let records = [
        line(
            "event_msg",
            r#"{"type":"task_complete","turn_id":"previous","last_agent_message":null}"#,
        ),
        started(TURN),
        context(TURN),
        model(&blocks, None),
        started(NEXT),
        context(NEXT),
        model(&[text("Different request")], None),
        completed(NEXT, "Different request", ""),
    ];
    read("0.128.0-alpha.1", &records, &["Different request"], 1);
}

#[test]
fn labeled_input_survives_a_ui_event_in_another_turn() {
    let people = read(
        "0.167.1",
        &[
            started(TURN),
            completed(TURN, "Earlier request", ""),
            started(NEXT),
            model(&[text("Another request")], labels(NEXT, &["user.text"], &[])),
        ],
        &["Earlier request", "Another request"],
        0,
    );
    assert_eq!(
        people.iter().filter(|r| r["sender"] == "person").nth(1).unwrap()["parts"][0]["text"],
        "Another request"
    );
}

#[test]
fn a_missing_trailing_label_uses_legacy_attribution() {
    read(
        "0.167.1",
        &[model(
            &[text("Context"), text("My words")],
            labels(TURN, &["plugins.recommendations"], &[]),
        )],
        &["My words"],
        0,
    );
}

#[test]
fn generated_text_matching_the_next_ui_message_does_not_hide_the_person() {
    let words = "The selected page";
    read(
        "0.167.1",
        &[
            started(TURN),
            model(&[text(words)], labels(TURN, &["agents_md.instructions"], &[])),
            completed(TURN, words, ""),
        ],
        &[words],
        0,
    );
}

#[test]
fn an_exact_ui_copy_still_corroborates_an_unknown_kind() {
    read(
        "0.167.1",
        &[
            started(TURN),
            model(&[text("Original words")], labels(TURN, &["unknown"], &[])),
            completed(TURN, "Original words", ""),
        ],
        &["Original words"],
        0,
    );
}

#[test]
fn reusing_a_photo_does_not_prove_two_different_texts_are_copies() {
    let ui = r#",{"type":"image","image_url":"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg=="}"#;
    read(
        "0.167.1",
        &[
            started(TURN),
            model(
                &[text("First wording"), PHOTO.into()],
                labels(TURN, &["user.text", "user.image"], &[]),
            ),
            completed(TURN, "Other wording", ui),
        ],
        &["Other wording"],
        1,
    );
}

#[test]
fn an_injected_image_keeps_its_native_slot_without_becoming_a_persons_attachment() {
    let generated = r#"{"type":"input_image","image_url":"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGP4DwABAQEAsTj2FAAAAABJRU5ErkJggg==","detail":"high"}"#;
    let record = model(
        &[generated.into(), text("My picture"), PHOTO.into()],
        labels(
            TURN,
            &["example.generated_image", "user.text", "user.image"],
            &[
                json!({"type":"harness","hook":false}),
                json!({"type":"user"}),
                json!({"type":"user"}),
            ],
        ),
    );
    let visible = read("0.167.1", &[record], &["My picture"], 0);
    let person = visible.iter().find(|r| r["sender"] == "person").unwrap();
    let chips = person["attachments"].as_array().unwrap();
    assert_eq!(chips.len(), 1);
    assert_eq!(chips[0]["key"], "inline-1");
}

const AGENTS: &str = "# AGENTS.md instructions for /p\n\n<INSTRUCTIONS>\nUse tabs\n</INSTRUCTIONS>";
const ENVIRONMENT: &str = "<environment_context>/p</environment_context>";
const PLUGINS: &str = "<recommended_plugins>Fixture</recommended_plugins>";

/// A model input message that holds only blocks Codex wrote is the text the
/// tool added, shown as the same blocks are in a message written before
/// Codex labelled them.
fn context_without_provenance(blocks: &[&str], kinds: &[&str]) {
    let records: Vec<_> = blocks.iter().map(|s| text(s)).collect();
    let visible = read(
        "0.167.1",
        &[
            started(TURN),
            model(&records, labels(TURN, kinds, &[])),
            completed(TURN, "My request", ""),
        ],
        &["My request"],
        0,
    );
    let tool: Vec<String> = visible
        .iter()
        .filter(|r| r["sender"] == "tool")
        .map(|r| {
            r["parts"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|p| p["kind"] == "text")
                .filter_map(|p| p["text"].as_str())
                .collect()
        })
        .collect();
    assert_eq!(tool, [blocks.concat()]);
}

#[test]
fn agents_and_environment_without_provenance_are_context() {
    context_without_provenance(
        &[AGENTS, ENVIRONMENT],
        &["agents_md.instructions", "environments.environment_context"],
    );
}

#[test]
fn recommendations_agents_and_environment_without_provenance_are_context() {
    context_without_provenance(
        &[PLUGINS, AGENTS, ENVIRONMENT],
        &["plugins.recommendations", "agents_md.instructions", "environments.environment_context"],
    );
}

#[test]
fn environment_without_provenance_is_context() {
    context_without_provenance(&[ENVIRONMENT], &["environments.environment_context"]);
}

#[test]
fn subagent_notification_without_provenance_is_context() {
    context_without_provenance(
        &["<subagent_notification>Finished</subagent_notification>"],
        &["multi_agent.subagent_notification"],
    );
}

#[test]
fn unknown_review_action_without_provenance_is_injected() {
    context_without_provenance(
        &[
            "<user_action>\n<context>User initiated a review task.</context>\n<action>review</action>\n<results>Review output</results>\n</user_action>",
        ],
        &["unknown"],
    );
}

#[test]
fn heartbeat_and_future_kinds_ignore_user_provenance() {
    for kind in ["user.heartbeat", "future.extension"] {
        context_without_provenance(&["Automatic input"], &[kind]);
        inserted(kind, "Automatic input", &[json!({"type":"user"})]);
    }
}

#[test]
fn unknown_user_provenance_cannot_override_a_marker_or_missing_ui_copy() {
    let provenance = [json!({"type":"user"})];
    read(
        "0.167.1",
        &[
            started(TURN),
            model(&[text(ENVIRONMENT)], labels(TURN, &["unknown"], &provenance)),
            model(&[text("Uncorroborated")], labels(TURN, &["unknown"], &provenance)),
            started(NEXT),
            completed(NEXT, "Next request", ""),
        ],
        &["Next request"],
        1,
    );
}

#[test]
fn fallback_markers_cool_unlabeled_siblings_and_preserve_explicit_user_text() {
    let records = [model(
        &[text(ENVIRONMENT), text("My words"), text("Generated setup")],
        labels(TURN, &["unknown", "user.text"], &[]),
    )];
    let rows = read("0.167.1", &records, &["My words"], 0);
    let person = rows.iter().find(|r| r["sender"] == "person").unwrap();
    assert_eq!(person["parts"].as_array().unwrap().len(), 1);
    assert_eq!(person["parts"][0]["text"], "My words");
}

#[test]
fn plain_unknown_with_an_independent_ui_turn_follows_the_unlabeled_record() {
    let records = [
        started(TURN),
        model(&[text("Unplaced")], labels(TURN, &["unknown"], &[])),
        started(NEXT),
        completed(NEXT, "Next request", ""),
    ];
    read("0.167.1", &records, &["Next request"], 1);
    // An exact UI copy in the same turn keeps the original model row, as in old rollouts.
    let paired = read(
        "0.167.1",
        &[
            started(TURN),
            model(&[text("Unplaced")], labels(TURN, &["unknown"], &[])),
            completed(TURN, "Unplaced", ""),
        ],
        &["Unplaced"],
        0,
    );
    assert_eq!(paired.iter().find(|r| r["sender"] == "person").unwrap()["ordinal"], 2);
}

#[test]
fn mixed_user_and_fallback_text_only_displays_the_supported_parts() {
    let mixed = || {
        model(&[text("My words"), text("Other text")], labels(TURN, &["user.text", "unknown"], &[]))
    };
    for (mut records, preview, parts, notes) in [
        (vec![], "My words\nOther text", vec!["My words", "Other text"], 0),
        (vec![started(NEXT), completed(NEXT, "Next request", "")], "My words", vec!["My words"], 1),
    ] {
        records.insert(0, mixed());
        records.insert(0, started(TURN));
        let mut prompts = vec![preview];
        if notes == 1 {
            prompts.push("Next request");
        }
        let rows = read("0.167.1", &records, &prompts, notes);
        let person = rows.iter().find(|r| r["sender"] == "person").unwrap();
        assert_eq!(
            person["parts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p["text"].as_str().unwrap())
                .collect::<Vec<_>>(),
            parts
        );
    }
}
