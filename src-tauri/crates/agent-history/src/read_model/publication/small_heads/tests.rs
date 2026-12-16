//! Observe singleton admission and cancellation between source and reader publication.
use super::*;
use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

fn fixture() -> (tempfile::TempDir, Arc<Archive>, crate::SourceRoot, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let archive = Arc::new(Archive::create_unencrypted(&temp.path().join("archive")).unwrap());
    let root =
        crate::SourceRoot { harness: crate::Harness::ClaudeCode, root: temp.path().join("claude") };
    let dir = root.root.join("projects/project");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("peer.jsonl");
    (temp, archive, root, path)
}

#[test]
fn stop_while_the_small_head_writer_is_queued_leaves_no_sealed_build() {
    let (_temp, archive, root, path) = fixture();
    fs::write(path, b"{\"type\":\"user\",\"sessionId\":\"peer\",\"uuid\":\"m\",\"message\":{\"role\":\"user\",\"content\":\"hello\"}}\n").unwrap();
    let result = Arc::new(std::sync::OnceLock::new());
    let observed = result.clone();
    let a = archive.clone();
    let options = crate::capture::BackupOptions {
        progress: Some(Arc::new(move |p| {
            if p.phase != "raw_committed" {
                return;
            }
            let tickets = a
                .store
                .read(DB, |s| {
                    s.query("SELECT conversation,ticket FROM ah_reader_dirty", (), |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })
                })
                .unwrap();
            assert_eq!(tickets.len(), 1);
            let attempt = a
                .store
                .read(DB, |tx| {
                    tx.query_one("SELECT projection_id FROM ah_sessions", (), |r| {
                        Ok(r.get::<i64>(0)?)
                    })
                })
                .unwrap();
            let before = a.run_files.lock().unwrap().summary_size(attempt);
            assert!(before > 0, "the lane prepared a reduction");
            let cancel = CancelToken::new();
            let stopped = std::thread::scope(|scope| {
                let (ready, entered) = std::sync::mpsc::channel();
                let (release, wait) = std::sync::mpsc::channel();
                let a = a.as_ref();
                scope.spawn(move || {
                    a.store
                        .write(DB, Priority::Interactive, move |_| {
                            ready.send(()).unwrap();
                            wait.recv_timeout(Duration::from_secs(10)).unwrap();
                            Ok(())
                        })
                        .unwrap()
                });
                entered.recv().unwrap();
                let token = &cancel;
                let writer = scope.spawn(move || a.stage_small_heads(tickets, token));
                let deadline = Instant::now() + Duration::from_secs(8);
                while a.store.metrics(DB).batch_pending == 0 && Instant::now() < deadline {
                    std::thread::yield_now();
                }
                let queued = a.store.metrics(DB).batch_pending > 0;
                cancel.cancel();
                release.send(()).unwrap();
                assert!(queued, "the candidate did not reach the model writer");
                writer.join().unwrap()
            });
            let builds =
                a.store
                    .read(DB, |s| {
                        s.query_one("SELECT count(*) FROM ah_reader_build", (), |r| {
                            Ok(r.get::<i64>(0)?)
                        })
                    })
                    .unwrap();
            observed
                .set((
                    matches!(
                        stopped,
                        Err(Error::Cancelled | Error::Store(vault_store::Error::Cancelled { .. }))
                    ),
                    builds,
                    a.run_files.lock().unwrap().summary_size(attempt) == before,
                ))
                .unwrap();
        })),
        ..Default::default()
    };
    archive.backup(&[root], &options).unwrap();
    assert_eq!(result.get(), Some(&(true, 0, true)));
}
