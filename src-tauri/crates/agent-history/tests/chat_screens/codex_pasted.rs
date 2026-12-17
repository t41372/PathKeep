//! Pasted Desktop images are checked through actual backup notes, prompt chips,
//! and reads of the archived bytes after the source folder has gone away.
use super::{all, native};
use agent_history::{Archive, Harness, SourceRoot};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::path::Path;

const BLACK: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==";
const WHITE: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGP4DwABAQEAsTj2FAAAAABJRU5ErkJggg==";

fn turn(id: &str, words: &str, labeled: bool, images: &[&str], ui_images: &[Value]) -> Vec<Value> {
    let mut content = vec![json!({"type":"input_text","text":words})];
    let mut kinds = vec!["user.text"];
    for (i, image) in images.iter().enumerate() {
        let picture =
            json!({"type":"input_image","image_url":format!("data:image/png;base64,{image}")});
        if ui_images.get(i).is_some_and(|part| part["type"] == "image") {
            content.push(picture);
            kinds.push("user.image");
        } else {
            content.extend([
                json!({"type":"input_text","text":format!("<image name=[Image #{}]>",i+1)}),
                picture,
                json!({"type":"input_text","text":"</image>"}),
            ]);
            kinds.extend(["user.text", "user.image", "user.text"]);
        }
    }
    let mut model = json!({"type":"message","role":"user","content":content});
    if labeled {
        model["internal_chat_message_metadata_passthrough"] =
            json!({"turn_id":id,"create_time":1794312000.125,"content_item_kinds":kinds});
    }
    let mut shown = vec![json!({"type":"text","text":words,"text_elements":[]})];
    shown.extend_from_slice(ui_images);
    vec![
        json!({"timestamp":native::TIME,"type":"turn_context","payload":{"turn_id":id}}),
        json!({"timestamp":native::TIME,"type":"response_item","payload":model}),
        json!({"timestamp":native::TIME,"type":"event_msg","payload":{"type":"item_completed","thread_id":"chat","turn_id":id,"item":{"type":"UserMessage","id":format!("ui-{id}"),"content":shown},"completed_at_ms":native::EPOCH}}),
    ]
}

fn local(path: &Path) -> Value {
    json!({"type":"local_image","path":path})
}

enum Picture<'a> {
    Inline(&'a str),
    Missing(&'a str),
}
use Picture::{Inline, Missing};

fn check(
    build: impl FnOnce(&Path) -> Vec<Value>,
    expected: &[(&str, &[Picture<'_>])],
    outside: usize,
) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("codex");
    let gone = tmp.path().join("system-temp");
    let mut records = vec![native::codex_meta("chat", "/p")];
    records.extend(build(&gone));
    native::codex_rollout(&root, native::TIME, "chat", &records);
    let vault = tmp.path().join("archive");
    let archive = Archive::create_unencrypted(&vault).unwrap();
    let report = archive
        .backup(&[SourceRoot { harness: Harness::Codex, root: root.clone() }], &Default::default())
        .unwrap();
    let notes: Vec<_> =
        report.issues.iter().filter(|issue| issue.code == "attachment_not_retained").collect();
    assert_eq!(notes.len(), outside, "{notes:?}");
    assert!(notes.iter().all(|note| note.detail.as_deref() == Some("outside_roots")));
    drop(archive);
    std::fs::remove_dir_all(root).unwrap();
    let archive = Archive::open(&vault, b"").unwrap();
    let card = &all(&archive)[0];
    let id = card["id"].as_str().unwrap();
    let publication = archive.chat_header(id).unwrap()["publication"].clone();
    let view = serde_json::from_value(json!({"id":id,"view":"visible"})).unwrap();
    let result = archive.chat_window(&view, &Default::default()).unwrap();
    let people: Vec<_> =
        result["rows"].as_array().unwrap().iter().filter(|r| r["sender"] == "person").collect();
    assert_eq!(people.len(), expected.len());
    for (row, (words, images)) in people.iter().zip(expected) {
        assert_eq!(row["parts"][0]["text"], *words);
        let chips = row["attachments"].as_array().unwrap();
        assert_eq!(chips.len(), images.len(), "{words}: {chips:?}");
        let mut inline = chips.iter().filter(|c| c["availability"] == "inline");
        let mut missing = chips.iter().filter(|c| c["availability"] == "missing");
        for image in *images {
            match image {
                Inline(png) => {
                    let chip = inline.next().expect("inline image on the prompt");
                    let q=serde_json::from_value(json!({"id":id,"publication":publication,"sourceId":chip["sourceId"],"ordinal":chip["ordinal"],"key":chip["key"],"offset":0,"limit":65536})).unwrap();
                    let bytes = archive.chat_attachment(&q, &Default::default()).unwrap();
                    assert_eq!(bytes["bytes"], json!(STANDARD.decode(png).unwrap()));
                }
                Missing(name) => {
                    let chip = missing.next().expect("missing file on the prompt");
                    assert_eq!(chip["name"], *name);
                    assert_eq!(chip["reason"], "outside_roots");
                }
            }
        }
    }
}

#[test]
fn labeled_local_image_is_answered_from_the_model_copy() {
    check(
        |tmp| turn("one", "Inspect this", true, &[BLACK], &[local(&tmp.join("gone.png"))]),
        &[("Inspect this", &[Inline(BLACK)])],
        0,
    );
}

#[test]
fn unlabeled_local_image_is_answered_from_the_model_copy() {
    check(
        |tmp| turn("one", "Inspect this", false, &[WHITE], &[local(&tmp.join("gone.png"))]),
        &[("Inspect this", &[Inline(WHITE)])],
        0,
    );
}

#[test]
fn two_pastes_read_their_own_bytes_in_order() {
    check(
        |tmp| {
            turn(
                "one",
                "Compare both",
                true,
                &[WHITE, BLACK],
                &[local(&tmp.join("a.png")), local(&tmp.join("b.png"))],
            )
        },
        &[("Compare both", &[Inline(WHITE), Inline(BLACK)])],
        0,
    );
}

#[test]
fn a_ui_image_already_inline_occupies_its_own_position() {
    check(
        |tmp| {
            turn(
                "one",
                "Compare both",
                true,
                &[WHITE, BLACK],
                &[
                    json!({"type":"image","image_url":format!("data:image/png;base64,{WHITE}")}),
                    local(&tmp.join("b.png")),
                ],
            )
        },
        &[("Compare both", &[Inline(WHITE), Inline(BLACK)])],
        0,
    );
}

#[test]
fn another_messages_inline_bytes_cannot_answer_a_reused_path() {
    check(
        |tmp| {
            let image = local(&tmp.join("clipboard.png"));
            let mut turns =
                turn("one", "First paste", true, &[BLACK], std::slice::from_ref(&image));
            turns.extend(turn("two", "Second paste", true, &[], &[image]));
            turns
        },
        &[("First paste", &[Inline(BLACK)]), ("Second paste", &[Missing("clipboard.png")])],
        1,
    );
}

#[test]
fn only_the_slots_with_inline_bytes_answer_local_paths() {
    check(
        |tmp| {
            turn(
                "one",
                "Two files",
                true,
                &[WHITE],
                &[local(&tmp.join("embedded.png")), local(&tmp.join("absent.png"))],
            )
        },
        &[("Two files", &[Inline(WHITE), Missing("absent.png")])],
        1,
    );
}

#[test]
fn a_preparation_error_preserves_only_the_unanswered_file_note() {
    check(
        |tmp| {
            let good = tmp.join("embedded.png");
            let absent = tmp.join("absent.png");
            let mut records =
                turn("one", "Two files", true, &[WHITE], &[local(&good), local(&absent)]);
            let model = &mut records[1]["payload"];
            model["content"][1]["text"] =
                json!(format!("<image name=[Image #1] path=\"{}\">", good.display()));
            model["content"].as_array_mut().unwrap().push(json!({"type":"input_text","text":format!("Codex could not read the local image at `{}`: No such file or directory (os error 2)",absent.display())}));
            model["internal_chat_message_metadata_passthrough"]["content_item_kinds"]
                .as_array_mut()
                .unwrap()
                .push(json!("user.text"));
            records
        },
        &[("Two files", &[Inline(WHITE), Missing("absent.png")])],
        1,
    );
}
