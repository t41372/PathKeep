//! Schedule settled reader heads during capture, including while the producer is
//! reading a long file. The durable tickets and the publication gate belong to
//! the archive. This timer owns only the next deadline and the inventory cursor.
use super::{Archive, BackupOptions, Error, Result, publication::Pending};
use crate::Harness;
use std::{
    sync::{Condvar, Mutex},
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_millis(350);

struct State {
    due: Option<Instant>,
    stop: bool,
    error: Option<Error>,
}

pub(super) struct Publisher<'a> {
    archive: &'a Archive,
    options: &'a BackupOptions,
    pending: Mutex<Pending>,
    state: Mutex<State>,
    wake: Condvar,
}

impl Publisher<'_> {
    pub fn run<T>(
        archive: &Archive,
        options: &BackupOptions,
        pending: Pending,
        capture: impl FnOnce(&Publisher<'_>) -> Result<T>,
    ) -> Result<T> {
        let publisher = Publisher {
            archive,
            options,
            pending: Mutex::new(pending),
            state: Mutex::new(State { due: None, stop: false, error: None }),
            wake: Condvar::new(),
        };
        std::thread::scope(|scope| {
            let worker = std::thread::Builder::new()
                .name("reader-publication".into())
                .spawn_scoped(scope, || publisher.wait())?;
            // Wake the worker even if a caller's progress observer unwinds.
            struct Stop<'a>(&'a Publisher<'a>);
            impl Drop for Stop<'_> {
                fn drop(&mut self) {
                    self.0.state.lock().unwrap_or_else(|e| e.into_inner()).stop = true;
                    self.0.wake.notify_one();
                }
            }
            let stop = Stop(&publisher);
            let result = capture(&publisher);
            drop(stop);
            worker
                .join()
                .map_err(|_| Error::Integrity("reader publication worker panicked".into()))?;
            let error = publisher.state.lock().expect("publication timer").error.take();
            error.map_or(result, Err)
        })
    }

    fn wait(&self) {
        let mut state = self.state.lock().expect("publication timer");
        while !state.stop {
            match state.due {
                None => state = self.wake.wait(state).expect("publication timer"),
                Some(due) if due > Instant::now() => {
                    let wait = due.saturating_duration_since(Instant::now());
                    state = self.wake.wait_timeout(state, wait).expect("publication timer").0;
                }
                Some(_) => {
                    state.due = None;
                    drop(state);
                    let result = Pending::publish(&self.pending, self.archive, self.options);
                    state = self.state.lock().expect("publication timer");
                    if let Err(error) = result {
                        state.error = Some(error);
                        return;
                    }
                }
            }
        }
    }

    pub fn release_points(
        &self,
        harness: Harness,
        files: &[super::preparation::PlannedFile],
    ) -> std::collections::HashSet<usize> {
        self.pending.lock().expect("pending families").release_points(harness, files)
    }
    pub fn ready_in(
        &self,
        harness: Harness,
        files: &[super::preparation::PlannedFile],
        names: &[Option<Vec<String>>],
        groups: &[std::ops::Range<usize>],
    ) -> Vec<bool> {
        self.pending.lock().expect("pending families").ready_in(harness, files, names, groups)
    }
    pub fn finish(&self, harness: Harness, id: &str) {
        self.pending.lock().expect("pending families").finish(harness, id);
    }

    pub fn schedule(&self) -> Result<()> {
        let mut state = self.state.lock().expect("publication timer");
        if let Some(error) = state.error.take() {
            return Err(error);
        }
        if state.due.is_none() {
            state.due = Some(Instant::now() + INTERVAL);
            self.wake.notify_one();
        }
        Ok(())
    }

    pub fn flush(&self) -> Result<()> {
        let mut state = self.state.lock().expect("publication timer");
        if let Some(error) = state.error.take() {
            return Err(error);
        }
        state.due = None;
        drop(state);
        Pending::publish(&self.pending, self.archive, self.options)
    }
}
