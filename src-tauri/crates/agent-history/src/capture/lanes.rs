//! Prepare native inputs independently; each lane owns a bounded ready queue.
//! Oversized files can stage only at the ordinal requested by the coordinator.
use crate::{Error, Result};
use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, RecvTimeoutError, sync_channel},
    },
    time::Duration,
};
use vault_store::CancelToken;

const BYTES_PER_LANE: usize = 32 << 20;
const MIN_POOL_BYTES: usize = 128 << 20;

/// The pool shares a bounded output allowance between preparation lanes. Beyond that
/// allowance only the file requested by the ordered consumer can continue.
#[derive(Clone)]
pub(crate) struct OutputBudget {
    ordinal: usize,
    pool_limit: usize,
    decoding: bool,
    waiting: Arc<AtomicUsize>,
    charge: Arc<Charge>,
    requested: Arc<(Mutex<usize>, Condvar)>,
    stop: CancelToken,
    cancel: CancelToken,
}
struct Charge {
    requested: Arc<(Mutex<usize>, Condvar)>,
    used: AtomicUsize,
    pool: Arc<AtomicUsize>,
}
impl Drop for Charge {
    fn drop(&mut self) {
        self.pool.fetch_sub(*self.used.get_mut(), Ordering::Relaxed);
        self.requested.1.notify_all();
    }
}
impl OutputBudget {
    pub fn charge(&self, bytes: usize) -> Result<()> {
        // Reserving before allocation keeps waiters from spending one another's credits.
        let try_reserve = || {
            self.charge
                .pool
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                    used.checked_add(bytes).filter(|&total| total <= self.pool_limit)
                })
                .is_ok()
        };
        if !try_reserve() {
            let (requested, wake) = &*self.requested;
            let mut next = requested.lock().expect("ordered preparation");
            loop {
                self.stop.check()?;
                self.cancel.check()?;
                if *next > self.ordinal {
                    self.charge.pool.fetch_add(bytes, Ordering::Relaxed);
                    break;
                }
                if self.decoding {
                    return Err(Error::LimitExceeded("retained preparation budget".into()));
                }
                if try_reserve() {
                    break;
                }
                self.waiting.store(self.ordinal, Ordering::Release);
                next = wake
                    .wait_timeout(next, Duration::from_millis(20))
                    .expect("ordered preparation")
                    .0;
            }
            self.waiting.store(usize::MAX, Ordering::Release);
        }
        self.charge.used.fetch_add(bytes, Ordering::Relaxed);
        Ok(())
    }

    /// A live stream owns codec buffers and the current parser record in addition to
    /// its queued result. Release this reservation as soon as the inspection finishes.
    pub(super) fn stream_workspace(&self, length: u64, max_record: usize) -> Result<Workspace<'_>> {
        let length = usize::try_from(length).unwrap_or(usize::MAX);
        let slice = length.min(crate::archive::SLICE_BYTES);
        let bytes = (2 << 20) + 4 * slice + length.saturating_mul(3).min(max_record);
        self.charge(bytes)?;
        Ok(Workspace { budget: self, bytes })
    }

    pub fn decoding(&self) -> Self {
        Self { decoding: true, ..self.clone() }
    }

    pub fn wait_for_turn(&self) -> Result<()> {
        self.waiting.store(self.ordinal, Ordering::Release);
        let (requested, wake) = &*self.requested;
        let mut next = requested.lock().expect("ordered preparation");
        while *next <= self.ordinal {
            self.stop.check()?;
            self.cancel.check()?;
            next =
                wake.wait_timeout(next, Duration::from_millis(20)).expect("ordered preparation").0;
        }
        Ok(())
    }
}

pub(super) struct Workspace<'a> {
    budget: &'a OutputBudget,
    bytes: usize,
}
impl Drop for Workspace<'_> {
    fn drop(&mut self) {
        self.budget.charge.used.fetch_sub(self.bytes, Ordering::Relaxed);
        self.budget.charge.pool.fetch_sub(self.bytes, Ordering::Relaxed);
        self.budget.requested.1.notify_all();
    }
}

/// Batches share one file's byte allowance across slices, pages and lookup runs.
pub(crate) struct Queued<T> {
    pub items: Vec<T>,
    pub budget: OutputBudget,
}
impl<T> Queued<T> {
    pub fn new(budget: &OutputBudget) -> Self {
        Self { items: Vec::new(), budget: budget.clone() }
    }
    pub fn push(&mut self, item: T, bytes: usize) -> Result<()> {
        self.budget.charge(bytes)?;
        self.items.push(item);
        Ok(())
    }
}
struct Lane<T> {
    waiting: Arc<AtomicUsize>,
    result: Receiver<(Result<Option<T>>, OutputBudget)>,
}
pub(super) struct Lanes<'a, T> {
    active: &'a [bool],
    cancel: &'a CancelToken,
    workers: Vec<Lane<T>>,
    stop: CancelToken,
    requested: Arc<(Mutex<usize>, Condvar)>,
}
impl<T> Drop for Lanes<'_, T> {
    fn drop(&mut self) {
        self.stop.cancel();
        self.requested.1.notify_all();
    }
}
pub(super) struct LaneOutput<T> {
    pub item: Option<T>,
    pub credit: Option<OutputBudget>,
}

impl<T> Lanes<'_, T> {
    pub fn take(&self, index: usize) -> Result<Option<T>> {
        Ok(self.take_charged(index)?.item)
    }
    pub fn take_charged(&self, index: usize) -> Result<LaneOutput<T>> {
        self.receive(index, false, false)?.ok_or(Error::Cancelled)
    }
    pub fn gather(&self, index: usize, partial: bool) -> Result<Option<LaneOutput<T>>> {
        self.receive(index, true, partial)
    }
    fn receive(
        &self,
        index: usize,
        speculative: bool,
        partial: bool,
    ) -> Result<Option<LaneOutput<T>>> {
        if self.workers.is_empty() || !self.active[index] {
            return Ok(Some(LaneOutput { item: None, credit: None }));
        }
        let lane = &self.workers[index % self.workers.len()];
        if !speculative {
            *self.requested.0.lock().expect("ordered preparation") = index + 1;
            self.requested.1.notify_all();
        }
        loop {
            if self.cancel.check().is_err() {
                self.stop.cancel();
                return Err(Error::Cancelled);
            }
            if speculative && lane.waiting.load(Ordering::Acquire) == index {
                return Ok(None);
            }
            match lane.result.recv_timeout(Duration::from_millis(10)) {
                Ok((item, budget)) => {
                    return item.map(|item| Some(LaneOutput { item, credit: Some(budget) }));
                }
                Err(RecvTimeoutError::Timeout) if partial => return Ok(None),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err(Error::Cancelled),
            }
        }
    }
}

pub(super) fn ordered<T: Send, R>(
    active: &[bool],
    cancel: &CancelToken,
    prepare: impl Fn(usize, &CancelToken, &OutputBudget) -> Result<Option<T>> + Sync,
    run: impl FnOnce(&Lanes<'_, T>) -> Result<R>,
) -> Result<R> {
    std::thread::scope(|scope| {
        let mut lanes = Lanes {
            active,
            cancel,
            workers: Vec::new(),
            stop: CancelToken::new(),
            requested: Default::default(),
        };
        let width = std::thread::available_parallelism()
            .map_or(1, |cores| cores.get().saturating_sub(1).clamp(1, 16));
        let pool = Arc::<AtomicUsize>::default();
        let count = active.iter().filter(|enabled| **enabled).take(width).count();
        let pool_limit = MIN_POOL_BYTES.max(count * BYTES_PER_LANE);
        if count > 0 {
            for lane in 0..count {
                // Tiny files can fill the next transaction while the previous one
                // commits. Byte credits still govern large prepared results.
                let (results, result) = sync_channel(128_usize.div_ceil(count));
                let stop = lanes.stop.clone();
                let prepare = &prepare;
                let requested = lanes.requested.clone();
                let waiting = Arc::new(AtomicUsize::new(usize::MAX));
                let blocked = waiting.clone();
                let bytes = pool.clone();
                let worker = std::thread::Builder::new()
                    .name("capture-prepare".into())
                    .spawn_scoped(scope, move || {
                        for index in (lane..active.len()).step_by(count).filter(|&i| active[i]) {
                            if stop.check().is_err() {
                                break;
                            }
                            let budget = OutputBudget {
                                ordinal: index,
                                pool_limit,
                                decoding: false,
                                waiting: blocked.clone(),
                                charge: Arc::new(Charge {
                                    requested: requested.clone(),
                                    used: Default::default(),
                                    pool: bytes.clone(),
                                }),
                                requested: requested.clone(),
                                stop: stop.clone(),
                                cancel: cancel.clone(),
                            };
                            let prepared = prepare(index, &stop, &budget);
                            if results.send((prepared, budget)).is_err() {
                                break;
                            }
                        }
                    });
                if worker.is_err() {
                    return Err(Error::Integrity("could not start native preparation lane".into()));
                }
                lanes.workers.push(Lane { result, waiting });
            }
        }
        run(&lanes)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lane_can_use_idle_pool_credit_before_its_ordered_turn() {
        let (ready, observed) = std::sync::mpsc::channel();
        ordered(
            &[true; 3],
            &CancelToken::new(),
            |index, _, budget| {
                if index == 2 {
                    budget.charge(80 << 20)?;
                    ready.send(()).unwrap();
                }
                Ok(Some(()))
            },
            |lanes| {
                let early = observed.recv_timeout(Duration::from_secs(2));
                for index in 0..3 {
                    lanes.take(index)?;
                }
                assert!(early.is_ok(), "a speculative file waited for idle lanes' credit");
                Ok(())
            },
        )
        .unwrap();
    }
}
