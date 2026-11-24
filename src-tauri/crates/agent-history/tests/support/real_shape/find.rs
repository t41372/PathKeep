//! End-to-end find latency with identical rollout bytes and different zstd frame boundaries.
use super::*;
use agent_history::{Archive, search::ScreenQuery};
use std::{io::Write, time::Instant};

#[test]
#[ignore = "264 MB Codex evidence scans on the four-core Linux target"]
fn find_latency_at_target_size() {
    let mut rng = Rng::new(0xceda);
    let project = Project::new(&mut rng, "ledger");
    let mut codex = Codex {
        r: rng,
        steer: Steer::new(Harness::Codex, &CODEX_SHARES),
        clock: EPOCH_MS,
        markers: vec![],
        encrypted_seen: false,
    };
    let (_, bytes) = codex.rollout(&project, 264_000_000, false);
    let markers = [
        ("start", "quartzfirstword", 1),
        ("middle", "quartzmiddleword", bytes.len() / 2),
        ("end", "quartzlastword", bytes.len() * 99 / 100),
    ];
    for multi in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("codex");
        fs::create_dir_all(root.join("sessions")).unwrap();
        let file = fs::File::create(root.join("sessions/rollout.jsonl.zst")).unwrap();
        let mut encoder = zstd::stream::write::Encoder::new(file, 3).unwrap();
        let mut next = markers.iter().peekable();
        let mut decoded_bytes = bytes.len();
        let mut offset = 0;
        let mut frame_start = 0;
        for line in bytes.split_inclusive(|b| *b == b'\n') {
            if multi && offset - frame_start >= 1024 * 1024 {
                encoder = zstd::stream::write::Encoder::new(encoder.finish().unwrap(), 3).unwrap();
                frame_start = offset;
            }
            if let Some((_, word, _)) = next.next_if(|(_, _, at)| offset >= *at) {
                for payload in [
                    json!({"type":"reasoning","summary":[{"type":"summary_text","text":format!("said{word}")}]}),
                    json!({"type":"function_call_output","call_id":"measurement","output":word}),
                ] {
                    let marker = json!({"type":"response_item","payload":payload}).to_string();
                    writeln!(encoder, "{marker}").unwrap();
                    decoded_bytes += marker.len() + 1;
                }
            }
            encoder.write_all(line).unwrap();
            offset += line.len();
        }
        encoder.finish().unwrap();
        let a = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
        a.backup(&[SourceRoot { harness: Harness::Codex, root }], &Default::default()).unwrap();
        let id = a.list_sessions(&Default::default()).unwrap().items.remove(0).id;
        for (position, word, _) in markers {
            for (class, query) in [("said", format!("said{word}")), ("tool", word.to_owned())] {
                let start = Instant::now();
                let mut authored_first = None;
                let mut authored_end = None;
                let mut evidence_first = None;
                let mut progress = None;
                let mut total = None;
                a.stream_conversations(
                    Some(&id),
                    &ScreenQuery::all(query),
                    &Default::default(),
                    |kind, frame| {
                        match kind {
                            "progress" => {
                                progress.get_or_insert(start.elapsed());
                                if frame["pass"] == 1 {
                                    authored_end = Some(start.elapsed());
                                }
                            }
                            "matches" => {
                                if let Some(boundary) = authored_end {
                                    evidence_first.get_or_insert(start.elapsed() - boundary);
                                } else {
                                    authored_first.get_or_insert(start.elapsed());
                                }
                            }
                            "finished" => {
                                assert_eq!(frame["hits"], 1);
                                total = Some(start.elapsed());
                            }
                            _ => {}
                        }
                        Ok(())
                    },
                )
                .unwrap();
                assert_eq!(authored_first.is_some(), class == "said");
                println!(
                    "frames={} decoded={} class={class} word={position} first_progress={:?} authored_first={:?} authored_end={:?} evidence_first={:?} evidence_end={:?}",
                    if multi { "many" } else { "one" },
                    decoded_bytes,
                    progress.unwrap(),
                    authored_first,
                    authored_end.unwrap(),
                    evidence_first.unwrap(),
                    total.unwrap() - authored_end.unwrap()
                );
            }
        }
    }
}
