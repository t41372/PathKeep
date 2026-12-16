//! Measure queue latency and star edits separately from the throughput trials.
use super::*;
use std::{sync::mpsc, thread};
use vault_store::{Db, OptionalRow, Priority, Store};

pub fn during<T>(archive: &Archive, store: &Store, capture: impl FnOnce() -> T) -> T {
    thread::scope(|scope| {
        let (done, stop) = mpsc::channel::<()>();
        let probe = scope.spawn(move || {
            let mut waits: [Vec<Duration>; 4] = Default::default();
            let mut live = None;
            let mut errors = 0;
            while let Err(mpsc::RecvTimeoutError::Timeout) =
                stop.recv_timeout(Duration::from_millis(75))
            {
                for (index, db) in
                    [Db::AgentHistoryEvidence, Db::AgentHistoryReadModel].into_iter().enumerate()
                {
                    let tick = Instant::now();
                    store
                        .write(db, Priority::Interactive, |_| Ok(()))
                        .expect("interactive barrier");
                    waits[index].push(tick.elapsed());
                }
                if live.is_none() {
                    live = store
                        .read(Db::AgentHistoryReadModel, |s| {
                            s.query_one(
                                "SELECT conversation FROM ah_reader_head LIMIT 1",
                                (),
                                |r| Ok(r.get::<String>(0)?),
                            )
                            .optional()
                        })
                        .expect("published benchmark conversation");
                }
                if let Some(id) = &live {
                    let tick = Instant::now();
                    let header = archive.reader_header(id).expect("open benchmark conversation");
                    archive
                        .reader_window(&header, None, 0, 20, &Default::default())
                        .expect("read benchmark conversation");
                    waits[3].push(tick.elapsed());
                    let edit = agent_history::archive::ConversationMark {
                        starred: Some(waits[2].len() % 2 == 0),
                        ..Default::default()
                    };
                    let tick = Instant::now();
                    if archive.mark_conversation(id, &edit, true).is_ok() {
                        waits[2].push(tick.elapsed());
                    } else {
                        errors += 1;
                    }
                }
            }
            println!("interactive mark_errors={errors}");
            for (role, mut samples) in ["E", "R", "star", "open"].into_iter().zip(waits) {
                samples.sort_unstable();
                if samples.is_empty() {
                    continue;
                }
                let us = |p: usize| samples[(samples.len() - 1) * p / 100].as_micros();
                println!(
                    "interactive {role} n={} p50_us={} p95_us={} p99_us={} max_us={}",
                    samples.len(),
                    us(50),
                    us(95),
                    us(99),
                    us(100)
                );
            }
        });
        let result = capture();
        drop(done);
        probe.join().expect("latency sampler");
        result
    })
}
