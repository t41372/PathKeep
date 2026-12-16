//! The desktop can receive Evidence notifications while its ordered file observer is busy.
//! Index pause replays work since the last published watermark under the same progress frame.
use agent_history::{Archive, Harness, SourceRoot, capture::BackupOptions};
use serde_json::json;
use std::{
    fs,
    io::{BufWriter, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

#[test]
fn slow_evidence_observer_receives_every_committed_byte() {
    let temp = tempfile::tempdir().unwrap();
    let root = SourceRoot { harness: Harness::ClaudeCode, root: temp.path().join("claude") };
    let project = root.root.join("projects/test");
    fs::create_dir_all(&project).unwrap();
    let mut total = 0;
    for i in 0..96 {
        let id = format!("stream-{i}");
        let row =
            json!({"type":"user","uuid":id,"sessionId":id,"message":{"role":"user","content":id}});
        let bytes = format!("{row}\n");
        total += bytes.len() as u64;
        fs::write(project.join(format!("{id}.jsonl")), bytes).unwrap();
    }
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let observed = Arc::new(AtomicU64::new(0));
    let bytes = observed.clone();
    let report = archive
        .backup(
            &[root],
            &BackupOptions {
                progress: Some(Arc::new(move |p| {
                    if p.phase == "evidence_written" {
                        std::thread::sleep(Duration::from_millis(10));
                        bytes.fetch_add(p.bytes, Ordering::Relaxed);
                    }
                })),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(report.bytes, total);
    assert_eq!(observed.load(Ordering::Relaxed), total);
}

#[test]
fn resumed_index_keeps_its_displayed_byte_count() {
    let temp = tempfile::tempdir().unwrap();
    let root = SourceRoot { harness: Harness::ClaudeCode, root: temp.path().join("claude") };
    let project = root.root.join("projects/test");
    fs::create_dir_all(&project).unwrap();
    let mut file = BufWriter::new(fs::File::create(project.join("long.jsonl")).unwrap());
    let text = "searchable word ".repeat(128);
    for i in 0..12_000 {
        let row = json!({"type":"user","uuid":format!("u-{i}"),"sessionId":"long","message":{"role":"user","content":text}});
        writeln!(file, "{row}").unwrap();
    }
    file.flush().unwrap();
    drop(file);
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let options = BackupOptions::default();
    let pause = options.index_pause.clone();
    let resume = pause.clone();
    let (send, receive) = mpsc::channel();
    let samples = Arc::new(Mutex::new(Vec::new()));
    let display = samples.clone();
    let options = BackupOptions {
        progress: Some(Arc::new(move |p| {
            if p.phase == "index_bytes" {
                let mut samples = display.lock().unwrap();
                samples.push(p.bytes);
                if samples.len() == 3 {
                    assert!(pause.set(true));
                    send.send(()).unwrap();
                }
            }
        })),
        ..options
    };
    std::thread::scope(|scope| {
        scope.spawn(move || {
            if receive.recv().is_ok() {
                std::thread::sleep(Duration::from_millis(400));
                assert!(resume.set(false));
            }
        });
        let report = archive.backup(&[root], &options);
        drop(options);
        assert_eq!(report.unwrap().status, "complete");
    });
    let samples = samples.lock().unwrap();
    assert!(samples.len() > 3, "the pause must interrupt a live index pass");
    assert!(samples.windows(2).all(|pair| pair[0] <= pair[1]), "{samples:?}");
}
