//! Responsibilities: measure WAL and checkpoint behavior during a real import, and during a
//! run of small writes each waited for (how an Agent backup writes).
//! Not responsible for: bounding WAL under arbitrary long-running caller closures.
//! Failure modes: short readers pin WAL across the import; idle never truncates; the WAL grows
//! with the whole import; a checkpoint after every job, so a caller that waits for each of its
//! small writes pays one per write (2026-12-02: about 36 per saved file of an Agent backup);
//! auto-checkpoint is assumed configurable instead of observed.
mod support;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use vault_store::{Db, Priority};
/// How far the WAL may grow before the writer checkpoints, with one transaction's worth on top
/// (`writer-checkpoint-tradeoff.md`: a size threshold, not a checkpoint after every job).
const WAL_BOUND: u64 = 8 * 1024 * 1024;

fn wait_for_idle_truncate(wal: &std::path::Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::fs::metadata(wal).unwrap().len() != 0 {
        assert!(Instant::now() < deadline, "idle writer did not truncate");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn wal_is_bounded_across_100_batch_commits_with_active_readers() {
    let (dir, store) = support::open();
    let store = Arc::new(store);
    let stop = Arc::new(AtomicBool::new(false));
    let worker = store.clone();
    let done = stop.clone();
    let reader = thread::spawn(move || {
        let mut reads = 0;
        while !done.load(Ordering::Acquire) {
            support::count(&worker);
            reads += 1;
        }
        reads
    });
    let wal = dir.path().join("archive/history-vault.db-wal");
    let mut peak = 0;
    // About 30 MB in all, several times the bound, so a WAL that grows with the import fails.
    for batch in 0..100 {
        store.write(Db::Archive,Priority::Batch,move |tx|{
            tx.execute("WITH RECURSIVE seq(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM seq WHERE x<300) INSERT INTO visits(id,url,title,visited_at) SELECT ?1+x,'https://example.test',hex(zeroblob(500)),x FROM seq",[batch*300])?;Ok(())
        }).unwrap();
        peak = peak.max(std::fs::metadata(&wal).unwrap().len());
    }
    stop.store(true, Ordering::Release);
    assert!(reader.join().unwrap() > 0);
    wait_for_idle_truncate(&wal);
    assert_eq!(support::count(&store), 30000);
    assert!(peak < WAL_BOUND, "WAL grew with total import: {peak}");
    let metrics = store.metrics(Db::Archive);
    assert!(metrics.truncate_checkpoints > 0);
    assert!(
        metrics.passive_checkpoints + metrics.truncate_checkpoints < 50,
        "checkpointed after every batch: {metrics:?}"
    );
    println!("wal_peak_bytes={peak} metrics={metrics:?}");
}

/// An Agent backup sends a file's work as small writes and waits for each, so the writer's
/// queue is empty after every one. That is not the end of the work.
#[test]
fn small_writes_each_waited_for_checkpoint_by_wal_size_not_per_write() {
    let (dir, store) = support::open();
    let wal = dir.path().join("archive/history-vault.db-wal");
    let mut peak = 0;
    for id in 0..2000 {
        support::insert(&store, id).unwrap();
        peak = peak.max(std::fs::metadata(&wal).unwrap().len());
    }
    let metrics = store.metrics(Db::Archive);
    assert_eq!(metrics.write_jobs, 2000);
    assert!(
        metrics.passive_checkpoints + metrics.truncate_checkpoints <= 10,
        "a checkpoint per write: {metrics:?}"
    );
    assert!(peak < WAL_BOUND, "WAL grew with every write: {peak}");
    wait_for_idle_truncate(&wal);
    assert_eq!(support::count(&store), 2000);
    println!("wal_peak_bytes={peak} metrics={metrics:?}");
}
