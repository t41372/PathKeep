//! The two reader paths must agree on the addresses of parts in a giant rollout.
//! This fixture contains only synthetic records and is compressed as one frame.
use super::*;
#[path = "../../../tests/support/find_passes.rs"]
mod find_passes;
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
    item(json!({"type":"custom_tool_call","name":"apply_patch","call_id":"edit",
        "input":format!("*** Update File: demo.rs\n{}\n-coldpatchword\n+{}"," ".repeat(270_000),"x".repeat(9000))}));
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
    // Two calls whose one argument is stored as it is, not as JSON: a command Codex ran
    // and a tool search.
    record(
        "event_msg",
        json!({"type":"item_completed","item":{"type":"CommandExecution","id":"ran",
        "command":["/bin/zsh","-lc","cargo  test\n--workspace"],"aggregated_output":"Finished",
        "exit_code":0,"status":"completed"}}),
    );
    record(
        "response_item",
        json!({"type":"tool_search_call","call_id":"found","arguments":{"query":"calendar  tools"}}),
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
    let after_completed = pages.iter().position(|p| p["nativeId"] == "completed-thinking").unwrap();
    let (ran, searched) = (&pages[after_completed + 1], &pages[after_completed + 2]);
    assert_eq!(ran["parts"][0]["omitted"]["label"], "cargo test --workspace", "{ran}");
    assert_eq!(searched["parts"][0]["omitted"]["label"], "calendar tools", "{searched}");
    let mixed = &pages.iter().find(|p| p["ordinal"] == 9).unwrap()["parts"];
    assert_eq!(mixed[0]["omitted"]["bytes"], 8);
    assert_eq!(mixed[1]["text"], "sameword");
    assert_eq!(part(11)["omitted"]["bytes"], 1_000_000);
    let edit = |rows: &[Value]| {
        rows.iter().find(|p| p["ordinal"] == 10).unwrap()["operations"][0]["edit"].clone()
    };
    let counts = edit(&pages);
    assert_eq!(
        counts,
        json!({"files":["demo.rs"],"addedLines":1,"removedLines":1,"diff":null,"truncated":false})
    );
    let publication = head.publication.0.clone();
    let stored = archive
        .store
        .read(DB, move |s| {
            s.query_one(
                "SELECT o.facts FROM ah_reader_pub pv JOIN ah_chat_operation o ON o.chain=pv.chain
                 AND o.born<=pv.version AND (o.died IS NULL OR o.died>pv.version)
                 WHERE pv.publication=?1 AND o.ordinal=10",
                [publication],
                |r| Ok(r.get::<String>(0)?),
            )
        })
        .unwrap();
    let stored: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(stored[0]["edit"], json!({"files":["demo.rs"], "addedLines":1, "removedLines":1}));
    let expanded = edit(&evidence);
    assert!(expanded["diff"].as_str().unwrap().starts_with("-coldpatchword\n+x"));
    assert_eq!(expanded["truncated"], true);
    assert_physical_parts_match(&archive, &head, &owner);
    assert_complete_reply(&archive, &owner);
    // Hold both decoders until the producer has delivered its first frame.
    // Keep one occupied during the scan: a nested window permit would deadlock.
    std::thread::scope(|threads| {
        let cancel = vault_store::CancelToken::new();
        let first_slot = archive.jobs.enter_window(&cancel).unwrap();
        let second_slot = archive.jobs.enter_window(&cancel).unwrap();
        let (send, first) = std::sync::mpsc::channel();
        let (done, finished) = std::sync::mpsc::channel();
        let archive = &archive;
        let id = &head.conversation_id;
        threads.spawn(move || {
            let mut sent = false;
            let bytes = || archive.jobs.evidence_bytes.load(std::sync::atomic::Ordering::Relaxed);
            let before = bytes();
            let mut passes = find_passes::FindPasses::default();
            let mut matches = 0;
            let mut total = None;
            archive
                .stream_conversations(
                    Some(id),
                    &crate::search::ScreenQuery::all("thinkingword".into()),
                    &Default::default(),
                    |kind, frame| {
                        passes.frame(kind, &frame);
                        if kind == "progress" && frame["pass"] == 1 {
                            assert_eq!(bytes(), before);
                        }
                        if !sent {
                            send.send(kind.to_owned()).unwrap();
                            sent = true;
                        }
                        if kind == "matches" {
                            matches += frame["items"].as_array().unwrap().len();
                        }
                        if kind == "finished" {
                            total = frame["hits"].as_u64();
                        }
                        Ok(())
                    },
                )
                .unwrap();
            assert!(bytes() > before);
            passes.verify();
            assert_eq!(passes.early, passes.evidence);
            done.send((matches, total)).unwrap();
        });
        let progress = first.recv_timeout(std::time::Duration::from_secs(5));
        drop(second_slot);
        let result = finished.recv_timeout(std::time::Duration::from_secs(60));
        drop(first_slot);
        assert_eq!(progress.unwrap(), "progress");
        assert_eq!(result.unwrap(), (2, Some(1)));
    });
    for (query, expected_early) in [
        ("promptword", 1),
        ("secondreplyword", 1),
        ("tail", 200),
        ("\"tail 199\"", 1),
        ("/^tail 19[0-9]$/", 10),
        ("developerword", 0),
        ("argword", 0),
    ] {
        let mut passes = find_passes::FindPasses::default();
        archive
            .stream_conversations(
                Some(&head.conversation_id),
                &crate::search::ScreenQuery::all(query.into()),
                &Default::default(),
                |kind, p| {
                    passes.frame(kind, &p);
                    Ok(())
                },
            )
            .unwrap();
        passes.verify();
        assert_eq!(passes.early.len(), expected_early, "{query}");
        if expected_early != 0 {
            assert_eq!(passes.early, passes.evidence, "{query}");
        }
    }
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
            "coldpatchword",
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
    let (start, records) = pages::load::<DisplayRow>(archive, owner, AUTHORED, 2, &job).unwrap();
    assert!(records[(2 - start) as usize].truncated);
    // The first prompt occupies span rank zero even though it is classified at EOF.
    let (first, page) = pages::load::<Span>(archive, owner, SPANS, 1, &job).unwrap();
    let reply = &page[(1 - first) as usize];
    assert_eq!((reply.ordinal, reply.block, reply.position), (2, 0, 0));
    assert!(reply.text.len() <= TEXT_BYTES && reply.chunks > 0);
    for rank in reply.first..reply.first + reply.chunks {
        let (first, chunks) =
            pages::load::<String>(archive, owner, CONTINUATION, rank, &job).unwrap();
        let chunk = &chunks[(rank - first) as usize];
        assert!(!chunk.is_empty() && chunk.len() <= TEXT_BYTES);
    }
    let mut spans = vec![];
    archive
        .visit_authored_spans(owner, Some(&[2, 4]), &job, |span| {
            spans.push((span.ordinal, span.block, span.class, span.text));
            Ok(())
        })
        .unwrap();
    assert_eq!(
        spans,
        vec![
            (2, 0, AuthoredClass::Agent, long_reply()),
            (2, 1, AuthoredClass::Agent, "secondreplyword".into()),
            (4, 0, AuthoredClass::Agent, "echo  shellword".into())
        ]
    );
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
