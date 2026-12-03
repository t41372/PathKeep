//! Accumulate native phase durations while a backup holds the producer lease.
//! UI progress and the end-to-end wall clock are measured by the desktop.
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Reader work can overlap file capture on the publication thread.
#[derive(Clone, Copy, Default)]
pub struct BackupPhaseTimes {
    pub membership: Duration,
    pub reader_publication: Duration,
}

#[derive(Default)]
pub(crate) struct PhaseTimer(Mutex<Duration>);

impl PhaseTimer {
    pub(super) fn measure<T>(&self, work: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let result = work();
        let elapsed = start.elapsed();
        *self.0.lock().expect("backup phase timer") += elapsed;
        result
    }

    pub(super) fn elapsed(&self) -> Duration {
        *self.0.lock().expect("backup phase timer")
    }
}
