//! A response-only Codex rollout can settle authorship at EOF. Its submitted words
//! should be equally discoverable through Records and the conversation reader.
use agent_history::{
    Archive, Harness, SourceRoot, capture::BackupOptions, chats::ListQuery, search::ScreenQuery,
};
use serde_json::{Value, json};
use std::{fs, io::Write};

#[test]
fn records_finds_the_last_prompt_on_both_sides_of_the_pending_queue_boundary() {
    let temp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let root = temp.path().join("codex");
    let sessions = root.join("sessions");
    fs::create_dir_all(&sessions).unwrap();
    for count in [256, 257] {
        let id = format!("pending-{count}");
        let mut file = fs::File::create(sessions.join(format!("rollout-{id}.jsonl"))).unwrap();
        writeln!(file, "{}", json!({"type":"session_meta","payload":{"id":id,"cwd":"/synthetic"}}))
            .unwrap();
        for n in 1..=count {
            let text = match (n == count, count) {
                (true, 256) => "orbitledger smallsentinel",
                (true, _) => "orbitledger largesentinel",
                _ => "hello",
            };
            writeln!(
                file,
                "{}",
                json!({"type":"response_item","payload":{"type":"message",
                "role":"user","content":[{"type":"input_text","text":text}]}})
            )
            .unwrap();
        }
    }
    archive
        .backup(&[SourceRoot { harness: Harness::Codex, root }], &BackupOptions::default())
        .unwrap();
    let search = |scope: Option<&str>, term: &str| {
        let mut end = Value::Null;
        archive
            .stream_conversations(
                scope,
                &ScreenQuery::all(term.into()),
                &Default::default(),
                |kind, payload| {
                    if kind == "finished" {
                        end = payload;
                    }
                    Ok(())
                },
            )
            .unwrap();
        end
    };
    let list = archive.chat_list(&ListQuery::default()).unwrap();
    let chats = list["items"].as_array().unwrap();
    assert_eq!(chats.len(), 2);
    for chat in chats {
        assert_eq!(search(Some(chat["id"].as_str().unwrap()), "orbitledger")["hits"], 1);
    }
    assert_eq!(search(None, "smallsentinel")["hits"], 1);
    let end = search(None, "orbitledger");
    assert_eq!(end["indexLag"], 0);
    assert_eq!(end["conversations"], 2, "{end}");
}

fn model_input(text: &str) -> Value {
    json!({"type":"response_item","payload":{"type":"message","role":"user",
        "content":[{"type":"input_text","text":text}]}})
}

fn captured(rows: impl IntoIterator<Item = Value>) -> (tempfile::TempDir, Archive, i64) {
    let temp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let root = temp.path().join("codex");
    fs::create_dir_all(root.join("sessions")).unwrap();
    let mut file = fs::File::create(root.join("sessions/rollout-test.jsonl")).unwrap();
    writeln!(
        file,
        "{}",
        json!({"type":"session_meta","payload":{"id":"test","title":"Neutral title"}})
    )
    .unwrap();
    for row in rows {
        writeln!(file, "{row}").unwrap();
    }
    drop(file);
    archive
        .backup(&[SourceRoot { harness: Harness::Codex, root }], &BackupOptions::default())
        .unwrap();
    let id = archive.list_sessions(&Default::default()).unwrap().items.remove(0).id;
    let head = archive.reader_header(&id).unwrap();
    let revision = archive.reader_sources(&head, None, 1).unwrap()[0].revision;
    (temp, archive, revision)
}

fn user_spans(archive: &Archive, revision: i64) -> Vec<(u64, usize, String)> {
    use agent_history::adapters::interpretation::AuthoredClass;
    let mut spans = Vec::new();
    archive
        .scan_interpreted_revision(revision, &Default::default(), &Default::default(), &mut |row| {
            for p in row.parts {
                if p.class == AuthoredClass::User {
                    spans.push((row.locator.ordinal.0, p.number, p.text.unwrap()));
                }
            }
            Ok(())
        })
        .unwrap();
    spans.sort();
    spans
}

fn hits(archive: &Archive, term: &str) -> u64 {
    let mut result = None;
    archive
        .stream_conversations(
            None,
            &ScreenQuery::all(term.into()),
            &Default::default(),
            |kind, p| {
                if kind == "finished" {
                    result = p["hits"].as_u64();
                }
                Ok(())
            },
        )
        .unwrap();
    result.unwrap()
}

#[test]
fn thousands_of_model_inputs_keep_the_same_authored_parts_as_short_rollouts() {
    let prompt = |n: usize| model_input(&format!("orbitledger evidence {}", n % 3));
    let (_short, reference, revision) = captured((0..3).map(prompt));
    let example = user_spans(&reference, revision);
    assert_eq!(example.len(), 3);
    let (_long, large, revision) = captured((0..3000).map(prompt));
    assert_eq!(hits(&large, "orbitledger"), 3000);
    let expected = (0..3000)
        .map(|n| ((n + 1) as u64, example[n % 3].1, example[n % 3].2.clone()))
        .collect::<Vec<_>>();
    assert_eq!(user_spans(&large, revision), expected);
}

#[test]
fn late_ui_copy_selects_the_model_record_and_excludes_injected_input() {
    let rows = (0..300).map(|_| model_input("unconfirmed preamble")).chain([
        model_input("orbitledger"),
        json!({"type":"event_msg","payload":{"type":"user_message","message":"orbitledger"}}),
    ]);
    let (_temp, archive, revision) = captured(rows);
    assert_eq!(hits(&archive, "unconfirmed"), 0);
    assert_eq!(hits(&archive, "orbitledger"), 1);
    assert_eq!(user_spans(&archive, revision), [(301, 0, "orbitledger".into())]);
}

#[test]
fn a_decode_boundary_cannot_prove_the_absence_of_a_later_ui_producer() {
    use agent_history::adapters::interpretation::AuthoredClass;
    let (_temp, archive, revision) = captured((0..600).map(|_| model_input("preamble")).chain([
        json!({"type":"event_msg","payload":{"type":"user_message","message":"actual prompt"}}),
    ]));
    let job = agent_history::read_model::JobControl {
        max_decoded_bytes: archive.revision(revision).unwrap().byte_len * 3 / 4,
        ..Default::default()
    };
    let mut user = 0;
    let summary = archive
        .scan_interpreted_revision(revision, &Default::default(), &job, &mut |r| {
            user += r.parts.iter().filter(|p| p.class == AuthoredClass::User).count();
            Ok(())
        })
        .unwrap();
    assert!(summary.physical_records > 257 && summary.unknown_suffix.is_some());
    assert_eq!(user, 0);
}

#[test]
fn a_turn_past_the_bound_keeps_the_ui_copies_searchable() {
    // No real turn holds 256 inputs; this pins that the bound never costs the person's words.
    let models = (0..270).map(|_| model_input("orbitledger"));
    let receipts = (0..260).map(
        |_| json!({"type":"event_msg","payload":{"type":"user_message","message":"orbitledger"}}),
    );
    let (_temp, archive, revision) = captured(models.chain(receipts));
    let spans = user_spans(&archive, revision);
    assert_eq!(spans.len(), 260);
    assert_eq!(spans.first().unwrap().0, 271);
    assert_eq!(hits(&archive, "orbitledger"), 260);
}
