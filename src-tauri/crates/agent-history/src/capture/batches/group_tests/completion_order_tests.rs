//! Pause the first install before it owns a store transaction. Query durable
//! state directly so inspection cannot repair the heads under test.
use super::*;
use std::{path::Path, process::Command};

type Heads = Vec<(String, i64)>;

fn heads(a: &Archive, db: Db, sql: &'static str) -> Heads {
    a.store.read(db, move |tx| tx.query(sql, (), |r| Ok((r.get(0)?, r.get(1)?)))).unwrap()
}

fn raw(a: &Archive) -> Heads {
    heads(
        a,
        Db::AgentHistoryEvidence,
        "SELECT id,latest_revision_id FROM ah_sources WHERE kind='transcript' ORDER BY id",
    )
}
fn memberships(a: &Archive) -> Heads {
    heads(
        a,
        Db::AgentHistoryEvidence,
        "SELECT source_id,revision_id FROM ah_source_conversations ORDER BY source_id",
    )
}
fn catalog(a: &Archive) -> Heads {
    heads(a, Db::AgentHistoryReadModel, "SELECT m.source,v.revision FROM ah_reader_member m
        JOIN ah_reader_head h ON h.publication=m.publication JOIN ah_reader_version v ON v.token=m.version ORDER BY m.source")
}

#[derive(Clone, Copy, PartialEq)]
enum Boundary {
    Continue,
    Stop,
    Exit,
}

fn exercise(dir: &Path, action: Boundary) {
    let a = Archive::create_unencrypted(&dir.join("archive")).unwrap();
    let root = SourceRoot { harness: crate::Harness::ClaudeCode, root: dir.join("claude") };
    append_to_peers(&root, "original");
    a.backup(std::slice::from_ref(&root), &Default::default()).unwrap();
    let original = raw(&a);
    assert_eq!(original.len(), 6);
    assert_eq!(catalog(&a), original);
    append_to_peers(&root, "edited");

    let (saved, completions) = crossbeam_channel::unbounded();
    let (paused, parked) = crossbeam_channel::bounded(1);
    let (release, resume) = crossbeam_channel::bounded(1);
    // Each amended transcript has one slice. Hold verification of the first
    // file in group two until group one is parked and its raw heads are visible.
    let slices = std::sync::atomic::AtomicUsize::new(0);
    let (allow, verify) = crossbeam_channel::bounded(1);
    let options = BackupOptions {
        readback_progress: Some(Arc::new(move |_, _| {
            if slices.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 2 {
                verify.recv_timeout(Duration::from_secs(15)).expect("second verification released");
            }
        })),
        after_group_save: Some(Arc::new(move |n| {
            let _ = saved.send(n);
        })),
        before_group_install: Some(Arc::new(move |first| {
            if first == 0 {
                paused.send(()).unwrap();
                let _ = resume.recv_timeout(Duration::from_secs(20));
            }
        })),
        ..Default::default()
    };
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            let result = save_groups(&a, &root, &options, vec![0..2, 2..4, 4..6]);
            a.finish_reader_work(result, &options)
        });
        parked.recv_timeout(Duration::from_secs(10)).expect("first install parked");
        assert_eq!(completions.recv_timeout(Duration::from_secs(5)), Ok(2));
        assert_eq!(raw(&a).iter().zip(&original).filter(|(x, y)| x != y).count(), 2);
        allow.send(()).unwrap();
        let second = completions.recv_timeout(Duration::from_secs(3));
        if second.is_err() {
            release.send(()).unwrap();
            let _ = worker.join().unwrap();
            panic!("second Evidence completion waited for the first install");
        }
        assert_eq!(second.unwrap(), 2);
        let current = raw(&a);
        assert_eq!(current.iter().zip(&original).filter(|(x, y)| x != y).count(), 4);
        assert_eq!(catalog(&a), original);
        assert_eq!(memberships(&a), original);
        let freshness = heads(
            &a,
            Db::AgentHistoryReadModel,
            "SELECT s.id,s.raw_head_current+c.complete FROM ah_sessions s JOIN ah_coverage c ON c.source_id=s.id ORDER BY s.id",
        );
        assert_eq!(freshness.len(), original.len());
        for (((id, bits), now), old) in freshness.iter().zip(&current).zip(&original) {
            assert_eq!(id, &now.0);
            assert_eq!(*bits, if now == old { 2 } else { 0 });
        }
        if action == Boundary::Exit {
            std::process::exit(73);
        }
        if action == Boundary::Stop {
            options.cancel.cancel();
        }
        release.send(()).unwrap();
        let result = worker.join().unwrap();
        if action == Boundary::Stop {
            assert!(matches!(
                result,
                Err(Error::Cancelled | Error::Store(vault_store::Error::Cancelled { .. }))
            ));
            assert_eq!(raw(&a), current);
        } else {
            result.unwrap();
            assert_eq!(raw(&a).iter().zip(&original).filter(|(x, y)| x != y).count(), 6);
        }
        assert_eq!(catalog(&a), raw(&a));
        assert_eq!(memberships(&a), raw(&a));
    });
}

#[test]
fn disjoint_completions_run_ahead_of_install() {
    let dir = tempfile::tempdir().unwrap();
    exercise(dir.path(), Boundary::Continue);
}

#[test]
fn stop_drains_every_acknowledged_install() {
    let dir = tempfile::tempdir().unwrap();
    exercise(dir.path(), Boundary::Stop);
}

#[test]
fn reopen_recovers_multiple_acknowledged_groups_without_sources() {
    const CHILD: &str = "PATHKEEP_TEST_CRASH_AFTER_COMPLETIONS";
    if let Some(dir) = std::env::var_os(CHILD) {
        exercise(Path::new(&dir), Boundary::Exit);
        unreachable!();
    }
    let dir = tempfile::tempdir().unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            concat!(
                module_path!(),
                "::reopen_recovers_multiple_acknowledged_groups_without_sources"
            )
            .split_once("::")
            .unwrap()
            .1,
            "--nocapture",
        ])
        .env(CHILD, dir.path())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(73), "child must terminate at the durable boundary");
    fs::rename(dir.path().join("claude"), dir.path().join("offline")).unwrap();
    let reopened = Archive::open(&dir.path().join("archive"), b"").unwrap();
    let saved = raw(&reopened);
    assert_eq!(saved.iter().filter(|(_, r)| *r > 6).count(), 4);
    reopened.maintain_retained_heads().unwrap();
    assert_eq!(catalog(&reopened), saved);
    assert_eq!(memberships(&reopened), saved);
}
