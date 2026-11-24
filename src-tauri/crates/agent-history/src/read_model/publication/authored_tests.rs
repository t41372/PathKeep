//! The two reader paths must agree on the addresses of parts in a giant rollout.
//! This fixture contains only synthetic records and is compressed as one frame.
use super::*;
use crate::{Harness, SourceRoot};
use serde_json::{Value, json};
use std::fs;
use std::time::Instant;

fn long_reply() -> String {
    format!("replyword{}", "界".repeat(350_000))
}

fn rollout() -> (tempfile::TempDir, Archive, ReaderPublication) {
    let temp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let root = temp.path().join("codex");
    fs::create_dir_all(root.join("sessions")).unwrap();
    let mut bytes = br#"{"type":"session_meta","payload":{"id":"authored"}}"#.to_vec();
    bytes.push(b'\n');
    let mut record = |kind: &str, payload: Value| {
        serde_json::to_writer(&mut bytes, &json!({"type":kind,"payload":payload})).unwrap();
        bytes.push(b'\n');
    };
    let mut item = |payload| record("response_item", payload);
    item(
        json!({"type":"message","role":"user","content":[{"type":"input_text","text":"promptword"}]}),
    );
    item(
        json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":long_reply()},{"type":"output_text","text":"secondreplyword"}]}),
    );
    item(json!({"type":"reasoning","summary":[{"type":"summary_text","text":"thinkingword"},
            {"type":"text","text":"untrustedsummary"},
            {"type":"summary_text","text":"next thought"}],
            "content":[{"type":"reasoning_text","text":"private reasoning"}],"encrypted_content":"cipherword"}));
    item(
        json!({"type":"function_call","name":"exec_command","call_id":"a","arguments":r#"{"cmd":"echo  shellword","workdir":"argword"}"#}),
    );
    item(
        json!({"type":"function_call","name":"write","call_id":"b","arguments":{"body":"inputword"}}),
    );
    item(
        json!({"type":"message","role":"developer","content":[{"type":"input_text","text":"developerword"}]}),
    );
    item(
        json!({"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>envword</environment_context>"}]}),
    );
    item(
        json!({"type":"function_call","name":"read","arguments":{"path":["a \n b","界".repeat(230)],"prompt":"inputword"}}),
    );
    item(
        json!({"type":"message","role":"assistant","content":[{"type":"image"},{"type":"input_text","text":"sameword"},{"type":"output_text","text":"sameword"}]}),
    );
    for _ in 0..34 {
        item(
            json!({"type":"function_call_output","call_id":"b","output":"outputword".repeat(100_000)}),
        );
    }
    record(
        "event_msg",
        json!({"type":"item_completed","item":{"type":"Reasoning","id":"completed-thinking",
        "summary_text":["first completion",{"type":"summary_text","text":"second completion"}],
        "raw_content":["undisplayed completion"]}}),
    );
    for i in 0..200 {
        record(
            "response_item",
            json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":format!("tail {i}")}]}),
        );
    }
    assert!(bytes.len() as u64 > REPLAY_LIMIT);
    fs::write(
        root.join("sessions/rollout.jsonl.zst"),
        zstd::stream::encode_all(bytes.as_slice(), 1).unwrap(),
    )
    .unwrap();
    archive.backup(&[SourceRoot { harness: Harness::Codex, root }], &Default::default()).unwrap();
    let id = archive.list_sessions(&Default::default()).unwrap().items.remove(0).id;
    let head = archive.reader_header(&id).unwrap();
    (temp, archive, head)
}

#[test]
fn giant_rollout_keeps_authored_bytes_and_expands_from_evidence() {
    let (_dir, archive, head) = rollout();
    let member = archive.reader_sources(&head, None, 1).unwrap().pop().unwrap();
    assert!(member.rendered);
    let owner = archive.member_version(&head, &head.current_source).unwrap().0;
    assert_pages_exclude_cold_content(&archive, &owner);
    let query = |anchor: Value, from_evidence: bool| {
        let q = serde_json::from_value(json!({"id":head.conversation_id,"anchor":anchor,"fromEvidence":from_evidence,"limit":200})).unwrap();
        archive.chat_window(&q, &Default::default()).unwrap()["rows"].as_array().unwrap().clone()
    };
    let start = json!({"kind":"start"});
    let pages = query(start.clone(), false);
    let evidence = query(start, true);
    for (p, e) in pages.iter().zip(&evidence) {
        assert_eq!(p["ordinal"], e["ordinal"]);
        let pp = p["parts"].as_array().unwrap();
        let ep = e["parts"].as_array().unwrap();
        assert_eq!(pp.len(), ep.len());
        for (p, e) in pp.iter().zip(ep) {
            assert_eq!(p["kind"], e["kind"]);
            assert_eq!(e.get("omitted"), Some(&Value::Null));
            if p["omitted"].is_null() {
                assert_eq!(p["text"], e["text"]);
            } else {
                assert_eq!(p["text"], "");
                assert!(
                    p["omitted"]["bytes"].as_u64().unwrap()
                        >= e["text"].as_str().unwrap().len() as u64
                );
            }
        }
    }
    let part = |n| &pages.iter().find(|p| p["ordinal"] == n).unwrap()["parts"][0];
    for (ordinal, text) in [(1, "promptword"), (2, &long_reply()[..9 + (TEXT_BYTES - 9) / 3 * 3])] {
        assert_eq!(part(ordinal)["text"], text);
        assert_eq!(part(ordinal).get("omitted"), Some(&Value::Null));
    }
    let thinking = &pages.iter().find(|p| p["ordinal"] == 3).unwrap()["parts"];
    assert_eq!(
        thinking,
        &json!([
            {"kind":"thinking","text":"thinkingword","omitted":null},
            {"kind":"thinking","text":"","omitted":{"bytes":16,"label":null}},
            {"kind":"thinking","text":"next thought","omitted":null}
        ])
    );
    let completed = pages.iter().find(|p| p["nativeId"] == "completed-thinking").unwrap();
    assert_eq!(
        completed["parts"],
        json!([
            {"kind":"thinking","text":"first completion","omitted":null},
            {"kind":"thinking","text":"second completion","omitted":null}
        ])
    );
    assert_eq!(part(4)["omitted"]["label"], "echo shellword");
    assert_eq!(part(5)["omitted"]["label"], Value::Null);
    assert_eq!(part(8)["omitted"]["label"], format!("a b {}", "界".repeat(196)));
    let mixed = &pages.iter().find(|p| p["ordinal"] == 9).unwrap()["parts"];
    assert_eq!(mixed[0]["omitted"]["bytes"], 8);
    assert_eq!(mixed[1]["text"], "sameword");
    assert_eq!(part(10)["omitted"]["bytes"], 1_000_000);
    assert_physical_parts_match(&archive, &head, &owner);
    assert_complete_reply(&archive, &owner);
    for from_evidence in [false, true] {
        let now = Instant::now();
        let tail = query(json!({"kind":"end"}), from_evidence);
        println!("200-row tail fromEvidence={from_evidence}: {:?}", now.elapsed());
        assert_eq!(tail.len(), 200);
        assert_eq!(tail.last().unwrap()["parts"][0]["text"], "tail 199");
    }
}

fn assert_pages_exclude_cold_content(archive: &Archive, owner: &str) {
    let owner = owner.to_owned();
    let pieces = archive.store.read(DB,move |tx| {
        tx.query(
            "SELECT p.family,p.first_rank,b.data FROM ah_reader_page p
             JOIN ah_reader_blob b ON b.hash=p.hash WHERE p.owner=?1 ORDER BY p.family,p.first_rank,p.part",
            [owner], |r| Ok((r.get::<i64>(0)?,r.get::<i64>(1)?,r.get::<Vec<u8>>(2)?))
        )
    }).unwrap();
    let mut pieces = pieces.into_iter().peekable();
    let mut page = Vec::new();
    while let Some((family, rank, data)) = pieces.next() {
        page.extend(zstd::stream::decode_all(data.as_slice()).unwrap());
        if pieces.peek().is_some_and(|p| (p.0, p.1) == (family, rank)) {
            continue;
        }
        for word in [
            "untrustedsummary",
            "cipherword",
            "argword",
            "inputword",
            "developerword",
            "envword",
            "outputword",
        ] {
            assert!(
                !page.windows(word.len()).any(|s| s == word.as_bytes()),
                "{word} in family {family} rank {rank}"
            );
        }
        page.clear();
    }
}

fn assert_complete_reply(archive: &Archive, owner: &str) {
    let job = JobControl::default();
    let (start, records) = pages::load::<Record>(archive, owner, AUTHORED, 2, &job).unwrap();
    let record = &records[(2 - start) as usize];
    assert!(record.row.truncated);
    let span = &record.spans[0];
    assert_eq!((span.class, span.block), (AuthoredClass::Agent, 0));
    let Prefix::Display(index) = span.prefix else { panic!("reply must be displayed") };
    let mut restored = record.row.parts[index].text.clone();
    for rank in span.first..span.first + span.chunks {
        let (first, chunks) =
            pages::load::<String>(archive, owner, CONTINUATION, rank, &job).unwrap();
        let chunk = &chunks[(rank - first) as usize];
        assert!(!chunk.is_empty() && chunk.len() <= TEXT_BYTES);
        restored.push_str(chunk);
    }
    assert_eq!(restored, long_reply());

    let (start, records) = pages::load::<Record>(archive, owner, AUTHORED, 4, &job).unwrap();
    let command = &records[(4 - start) as usize].spans[0];
    assert_eq!(command.class, AuthoredClass::Agent);
    assert!(matches!(&command.prefix,Prefix::Inline(s) if s=="echo  shellword"));
}

fn assert_physical_parts_match(archive: &Archive, head: &ReaderPublication, owner: &str) {
    for first in (0..head.physical_records).step_by(200) {
        let physical = |from_evidence| {
            let mut window = Window::default();
            window.physical(owner, first..head.physical_records.min(first + 200));
            let job = JobControl::default();
            let _permit = archive.jobs.enter_window(&job.cancel).unwrap();
            window.read(archive, from_evidence, &job).unwrap()
        };
        let page_rows = physical(false);
        let evidence_rows = physical(true);
        assert_eq!(page_rows.len(), evidence_rows.len());
        for (p, e) in page_rows.iter().zip(&evidence_rows) {
            assert_eq!(p.ordinal, e.ordinal);
            assert_eq!(p.parts.len(), e.parts.len());
            for (p, e) in p.parts.iter().zip(&e.parts) {
                assert_eq!(p.kind, e.kind);
                if p.omitted.is_none() {
                    assert_eq!(p.text, e.text);
                }
            }
        }
    }
}
