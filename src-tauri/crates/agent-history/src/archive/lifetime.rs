//! Coordinates work that can outlive a single store transaction, including cached raw reads.
//! The storage owner decides when to pause or retire a generation and closes the store itself.

use super::Archive;
use crate::Result;
use std::sync::{Arc, Condvar, Mutex};
use vault_store::CancelToken;

#[derive(Default)]
struct State {
    closed: bool,
    pauses: usize,
    active: usize,
    decoders: usize,
    queue: std::collections::VecDeque<(Arc<CancelToken>, bool)>,
    gc_requested: bool,
    gc_owner: std::sync::Weak<Archive>,

    scanning: bool,
    // Backup and reparse share one producer slot.
    capture: Option<CancelToken>,
    maintaining: bool,
    waiting_producers: usize,
    readers: Vec<Arc<CancelToken>>,
}

pub(crate) struct Jobs {
    #[cfg(test)]
    pub(crate) evidence_bytes: std::sync::atomic::AtomicU64,
    store: Arc<vault_store::Store>,
    epochs: Mutex<std::collections::BTreeMap<i64, usize>>,
    state: Mutex<State>,
    idle: Condvar,
}

impl State {
    fn check_admission(&self) -> Result<()> {
        if self.closed {
            return Err(vault_store::Error::Closed.into());
        }
        if self.pauses > 0 {
            return Err(crate::Error::Cancelled);
        }
        Ok(())
    }
}

/// Two decoder workers share the archive. One background scan leaves a slot for
/// an interactive read. The outer operation keeps its permit through row assembly and
/// delivery. Nested evidence and page reads use the same worker.
const DECODER_SLOTS: usize = 2;
impl Jobs {
    pub fn new(store: Arc<vault_store::Store>) -> Self {
        Self {
            store,
            #[cfg(test)]
            evidence_bytes: Default::default(),
            epochs: Default::default(),
            state: Default::default(),
            idle: Default::default(),
        }
    }
    pub(crate) fn request_collection(self: &Arc<Self>) {
        let work = {
            let mut state = self.state.lock().unwrap();
            state.gc_requested = true;
            self.take_idle_job(&mut state)
        };
        Self::run_idle_job(work);
    }
    fn take_idle_job(self: &Arc<Self>, state: &mut State) -> Option<(Arc<Archive>, Job)> {
        if state.active != 0 || state.pauses != 0 || state.closed || !state.gc_requested {
            return None;
        }
        let archive = state.gc_owner.upgrade()?;
        state.gc_requested = false;
        state.active += 1;
        Some((archive, Job { jobs: self.clone(), capture: false, reader: None }))
    }
    fn run_idle_job(work: Option<(Arc<Archive>, Job)>) {
        let Some((archive, lease)) = work else { return };
        let started =
            std::thread::Builder::new().name("conversation-reader-gc".into()).spawn(move || {
                if let Err(error) = archive.collect_search_selectors() {
                    eprintln!("Conversation search cleanup: {error}");
                }
                let result = archive
                    .resume_reader_finalization()
                    .and_then(|()| archive.collect_reader_garbage(&CancelToken::new()));
                match result {
                    Err(crate::Error::Cancelled) => archive.jobs.request_collection(),
                    Err(error) => eprintln!("Conversation reader cleanup: {error}"),
                    Ok(()) => {}
                }
                drop(lease)
            });
        if let Err(error) = started {
            eprintln!("Starting conversation reader cleanup: {error}");
        }
    }
    fn retirement_epoch(&self) -> Result<i64> {
        Ok(self.store.read(vault_store::Db::AgentHistoryReadModel,|tx|tx.query_one("SELECT coalesce((SELECT seq FROM sqlite_sequence WHERE name='ah_reader_retired'),0)",(),|r|Ok(r.get(0)?)))?)
    }
    pub(crate) fn collection_cutoff(&self) -> Result<i64> {
        let pins = self.epochs.lock().unwrap();
        match pins.first_key_value() {
            Some((&epoch, _)) => Ok(epoch),
            None => self.retirement_epoch(),
        }
    }
    pub(crate) fn enter_window(self: &Arc<Self>, cancel: &CancelToken) -> Result<DecoderPermit> {
        self.decoder(cancel, false)
    }
    pub(crate) fn pin_publication(&self) -> Result<PublicationPin<'_>> {
        let mut pins = self.epochs.lock().unwrap();
        let epoch = self.retirement_epoch()?;
        *pins.entry(epoch).or_default() += 1;
        Ok(PublicationPin { jobs: self, epoch })
    }
    pub(crate) fn enter_scan(self: &Arc<Self>, cancel: &CancelToken) -> Result<DecoderPermit> {
        self.decoder(cancel, true)
    }
    fn decoder(self: &Arc<Self>, cancel: &CancelToken, scan: bool) -> Result<DecoderPermit> {
        let mut state = self.state.lock().unwrap();
        state.check_admission()?;
        let token = Arc::new(cancel.clone());
        state.queue.push_back((token.clone(), scan));
        state.readers.push(token.clone());
        state.active += 1;
        // Lay the job guard below the mutex guard so an error releases the lock before Drop.
        drop(state);
        let job = Job { jobs: self.clone(), capture: false, reader: Some(token.clone()) };
        let mut state = self.state.lock().unwrap();
        loop {
            state.check_admission()?;
            cancel.check().map_err(|_| crate::Error::Cancelled)?;
            let eligible =
                state.queue.iter().position(|(_, wants_scan)| !wants_scan || !state.scanning);
            if eligible.is_some_and(|index| Arc::ptr_eq(&state.queue[index].0, &token))
                && state.decoders < DECODER_SLOTS
                && !(scan && state.scanning)
            {
                state.queue.remove(eligible.expect("eligible waiter"));
                self.idle.notify_all();
                state.decoders += 1;
                state.scanning |= scan;
                return Ok(DecoderPermit { job, scan });
            }
            // External tokens are atomic and have no condition-variable notification.
            state = self.idle.wait_timeout(state, std::time::Duration::from_millis(10)).unwrap().0;
        }
    }

    /// Keep a cancellable publication alive across its ready probe and pointer switch.
    pub(crate) fn track(self: &Arc<Self>, cancel: &CancelToken) -> Result<Job> {
        let mut state = self.state.lock().unwrap();
        state.check_admission()?;
        cancel.check().map_err(|_| crate::Error::Cancelled)?;
        let token = Arc::new(cancel.clone());
        state.readers.push(token.clone());
        state.active += 1;
        Ok(Job { jobs: self.clone(), capture: false, reader: Some(token) })
    }
    pub(crate) fn enter(self: &Arc<Self>, capture: Option<&CancelToken>) -> Result<Job> {
        let mut state = self.state.lock().unwrap();
        state.check_admission()?;
        if let Some(token) = capture {
            if state.maintaining {
                state.capture.as_ref().expect("maintenance producer").cancel();
                state.waiting_producers += 1;
                state = self.idle.wait_while(state, |s| s.maintaining).unwrap();
                state.waiting_producers -= 1;
                self.idle.notify_all();
                state.check_admission()?;
            }
            if state.capture.is_some() {
                return Err(crate::Error::InvalidInput(
                    "another backup already owns this archive".into(),
                ));
            }
            state.capture = Some(token.clone());
        }
        state.active += 1;
        Ok(Job { jobs: self.clone(), capture: capture.is_some(), reader: None })
    }

    pub(crate) fn maintenance_batch(self: &Arc<Self>, cancel: &CancelToken) -> Result<Job> {
        let mut state = self
            .idle
            .wait_while(self.state.lock().unwrap(), |state| {
                !state.closed
                    && (state.pauses != 0
                        || state.capture.is_some()
                        || state.waiting_producers != 0)
            })
            .unwrap();
        if state.closed {
            return Err(crate::Error::Cancelled);
        }
        state.capture = Some(cancel.clone());
        state.maintaining = true;
        state.active += 1;
        Ok(Job { jobs: self.clone(), capture: true, reader: None })
    }

    pub(crate) fn stopping(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.closed || state.pauses > 0
    }

    fn drain(&self, permanent: bool) {
        let mut state = self.state.lock().unwrap();
        if permanent {
            state.closed = true;
        } else {
            state.pauses += 1;
        }
        if let Some(token) = &state.capture {
            token.cancel();
        }
        for reader in &state.readers {
            reader.cancel()
        }
        self.idle.notify_all();
        drop(self.idle.wait_while(state, |state| state.active > 0).unwrap());
    }
}

pub(crate) struct PublicationPin<'a> {
    jobs: &'a Jobs,
    epoch: i64,
}
impl Drop for PublicationPin<'_> {
    fn drop(&mut self) {
        let mut pins = self.jobs.epochs.lock().unwrap();
        let count = pins.get_mut(&self.epoch).expect("registered publication epoch");
        *count -= 1;
        if *count == 0 {
            pins.remove(&self.epoch);
        }
    }
}

pub(crate) struct DecoderPermit {
    job: Job,
    scan: bool,
}
impl Drop for DecoderPermit {
    fn drop(&mut self) {
        let mut state = self.job.jobs.state.lock().unwrap();
        state.decoders -= 1;
        if self.scan {
            state.scanning = false;
        }
        self.job.jobs.idle.notify_all();
    }
}

pub(crate) struct Job {
    jobs: Arc<Jobs>,
    capture: bool,
    reader: Option<Arc<CancelToken>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        let mut state = self.jobs.state.lock().unwrap();
        state.active -= 1;
        if let Some(reader) = &self.reader {
            state.queue.retain(|(other, _)| !Arc::ptr_eq(other, reader));
            self.jobs.idle.notify_all();
            state.readers.retain(|other| !Arc::ptr_eq(other, reader));
        }
        if self.capture {
            state.capture = None;
            state.maintaining = false;
            self.jobs.idle.notify_all();
        }
        if state.active == 0 {
            self.jobs.idle.notify_all();
            let work = self.jobs.take_idle_job(&mut state);
            drop(state);
            Jobs::run_idle_job(work);
        }
    }
}

/// Holds the committed capture boundary across a copy or a generation replacement.
pub struct ArchivePause(Arc<Jobs>);

impl Drop for ArchivePause {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap();
        state.pauses -= 1;
        self.0.idle.notify_all();
        let work = self.0.take_idle_job(&mut state);
        drop(state);
        Jobs::run_idle_job(work);
    }
}

impl Archive {
    /// Attach low-priority reader reclamation to this owner's generation and maintenance barrier.
    pub fn enable_idle_reader_collection(self: &Arc<Self>) {
        self.jobs.state.lock().unwrap().gc_owner = Arc::downgrade(self);
    }
    /// Cancels and drains producers before the owner freezes databases. Dropping the
    /// guard resumes admission after maintenance, including a failed replacement.
    pub fn pause_jobs(&self) -> ArchivePause {
        self.jobs.drain(false);
        ArchivePause(self.jobs.clone())
    }

    /// Permanently drains file users and releases the search subkey before store shutdown.
    pub fn stop_jobs(&self) {
        self.jobs.drain(true);
        self.search_key.lock().unwrap().take();
    }
}

#[cfg(test)]
mod admission_tests {
    use super::*;
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };
    #[test]
    fn cancelling_parser_change_releases_retained_scan_waiters() {
        use crate::{Harness, SourceRoot, capture::BackupOptions, query::SourceQuery};

        if !std::thread::available_parallelism().is_ok_and(|cores| cores.get() >= 4) {
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
        let root = SourceRoot { harness: Harness::ClaudeCode, root: temp.path().join("claude") };
        let project = root.root.join("projects/project");
        std::fs::create_dir_all(&project).unwrap();
        for id in ["one", "two"] {
            let message = serde_json::json!({"type":"user","sessionId":id,"uuid":id,
                "message":{"role":"user","content":"cancel while waiting"}});
            std::fs::write(project.join(format!("{id}.jsonl")), format!("{message}\n")).unwrap();
        }
        // Stable native facts schedule a retained scan after the parser budget changes.
        std::thread::sleep(Duration::from_millis(2100));
        archive.backup(std::slice::from_ref(&root), &BackupOptions::default()).unwrap();
        let (found, first_file) = mpsc::channel();
        let options = BackupOptions {
            max_record_bytes: 1024 * 1024,
            progress: Some(Arc::new(move |p| {
                if p.phase == "file_found" {
                    let _ = found.send(());
                }
            })),
            ..Default::default()
        };
        let occupied = archive.jobs.enter_scan(&CancelToken::new()).unwrap();
        std::thread::scope(|scope| {
            let (done, stopped) = mpsc::channel();
            let (a, source, settings) = (&archive, &root, &options);
            let handle = scope.spawn(move || {
                let result = a.backup(std::slice::from_ref(source), settings);
                done.send(()).unwrap();
                result
            });
            let announced = first_file.recv_timeout(Duration::from_secs(10)).is_ok();
            let deadline = Instant::now() + Duration::from_secs(10);
            while archive.jobs.state.lock().unwrap().queue.is_empty() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            let queued = archive.jobs.state.lock().unwrap().queue.len();
            options.cancel.cancel();
            let prompt = stopped.recv_timeout(Duration::from_secs(1)).is_ok();
            // Release the slot even on the failing implementation, so the test can join.
            drop(occupied);
            let result = handle.join().unwrap();
            assert!(announced, "coordinator must reach the first ordered file");
            assert!(queued >= 1, "re-reading the archive must wait for the scan permit");
            assert!(prompt, "cancel waited for an unrelated scan to release its slot");
            assert!(matches!(result, Err(crate::Error::Cancelled)));
        });
        let saved = 2;
        assert_eq!(archive.list_sources(&SourceQuery::default()).unwrap().items.len(), saved);
        let revisions = archive
            .store
            .read(vault_store::Db::AgentHistoryEvidence, |tx| {
                tx.query_one("SELECT count(*) FROM ah_revisions", (), |r| Ok(r.get::<i64>(0)?))
            })
            .unwrap();
        assert_eq!(revisions, saved as i64, "cancellation left a staged or complete revision");
        let report = archive.backup(&[root], &BackupOptions::default()).unwrap();
        assert_eq!(report.status, "complete");
        assert_eq!(report.captured, 2 - saved as u64);
        assert_eq!(report.unchanged, saved as u64);
    }

    #[test]
    fn queued_scan_reserves_scan_slot_while_window_uses_spare_slot() {
        let t = tempfile::tempdir().unwrap();
        let a = Archive::create_unencrypted(t.path()).unwrap();
        let busy = a.jobs.enter_scan(&CancelToken::new()).unwrap();
        std::thread::scope(|s| {
            s.spawn(|| drop(a.jobs.enter_scan(&CancelToken::new()).unwrap()));
            let deadline = Instant::now() + Duration::from_secs(2);
            while a.jobs.state.lock().unwrap().readers.len() < 2 {
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
            let (sent, received) = mpsc::channel();
            let jobs = a.jobs.clone();
            s.spawn(move || {
                let _permit = jobs.enter_window(&CancelToken::new()).unwrap();
                sent.send(()).unwrap();
            });
            let early = received.recv_timeout(Duration::from_millis(100)).is_ok();
            drop(busy);
            if !early {
                received.recv_timeout(Duration::from_secs(2)).unwrap();
            }
            assert!(early, "eligible window could not use the second slot");
        });
    }
}
