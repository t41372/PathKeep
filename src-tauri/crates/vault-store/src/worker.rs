//! Responsibilities: start, service and join connection-owning reader/writer threads.
//! Not responsible for: application work or async APIs outside this crate.
//! Failure modes: connections cross threads; panic kills an owner; startup failure
//! leaks threads; interactive jobs wait behind queued batches; a writer waiting to
//! checkpoint keeps readers and later writes waiting behind a read that is still running.
//! Tests: concurrency, opening, admission.
use crate::{
    Db, Error, Metrics, Priority, Result, Session,
    checkpoint::Gate,
    engine::{Engine, Settings},
    migration::Plan,
    queue::{Next, Queue},
};
use std::{
    cell::Cell,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

/// How long a writer that wants to truncate the WAL keeps new readers out while the readers
/// already inside finish. Reads are short (`Store::read`), so they normally leave within it.
/// One that does not must not hold up every other read: the writer lets readers in again and
/// truncates later.
const READER_DRAIN: Duration = Duration::from_millis(50);

type Reply = Box<dyn FnOnce() + Send>;
type Job = Box<dyn FnOnce(&Engine, Option<&Gate>, Option<&Gate>) -> Reply + Send>;
thread_local! {static IN_OWNER:Cell<bool>=const{Cell::new(false)};}
pub(crate) fn check_caller() -> Result<()> {
    if IN_OWNER.with(Cell::get) { Err(Error::Reentrant) } else { Ok(()) }
}

/// Allocated only for roles with consumers caching derived data. Readers of one
/// committed generation share an identity. A successful writer expires it.
#[derive(Default)]
pub(crate) struct ReadToken(std::sync::OnceLock<Mutex<Option<Arc<()>>>>);
impl ReadToken {
    pub(crate) fn snapshot(&self) -> Arc<()> {
        self.0
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .get_or_insert_with(|| Arc::new(()))
            .clone()
    }
    fn invalidate(&self) {
        if let Some(slot) = self.0.get() {
            slot.lock().unwrap().take();
        }
    }
}
pub(crate) type HeldFiles = Vec<(String, std::fs::File)>;

pub(crate) struct Workers {
    pub quarantine: Arc<std::sync::atomic::AtomicBool>,
    pub inspect_seal: Arc<std::sync::atomic::AtomicBool>,
    pub encrypted: bool,
    pub held_files: HeldFiles,
    pub held_saved: Mutex<bool>,
    pub file_id: Option<turso::core::io::FileId>,
    pub plans: Arc<crate::query_plans::PlanCapture>,
    writer: Arc<Queue<Job>>,
    readers: Arc<Queue<Job>>,
    threads: Vec<JoinHandle<()>>,
    pub gate: Arc<Gate>,
    metrics: Arc<Mutex<Metrics>>,
    compiled: Arc<AtomicU64>,
    /// Jobs callers sent, reads and writes. See `Metrics::read_jobs`.
    jobs: [AtomicU64; 2],
    pub(crate) read_token: Arc<ReadToken>,
}
impl Workers {
    pub fn start(
        db: Db,
        settings: Settings,
        plan: Plan,
        reader_count: usize,
        capacity: usize,
        scratch_gate: Option<Arc<Gate>>,
        archive_gate: Option<Arc<Gate>>,
    ) -> Result<Self> {
        let writer = Arc::new(Queue::<Job>::new(capacity));
        let readers = Arc::new(Queue::<Job>::new(capacity));
        let wake = Arc::downgrade(&writer);
        let gate = Arc::new(Gate::new(move || {
            if let Some(q) = wake.upgrade() {
                q.wake();
            }
        }));
        let metrics = Arc::new(Mutex::new(Metrics::default()));
        let compiled = Arc::new(AtomicU64::new(0));
        let quarantine = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut owners = Self {
            quarantine: quarantine.clone(),
            encrypted: settings.key.is_some(),
            inspect_seal: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            file_id: None,
            held_files: Vec::new(),
            held_saved: Default::default(),
            plans: Arc::default(),
            writer: writer.clone(),
            readers: readers.clone(),
            threads: Vec::new(),
            gate: gate.clone(),
            metrics: metrics.clone(),
            compiled: compiled.clone(),
            jobs: Default::default(),
            read_token: Default::default(),
        };
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let write_settings = settings.clone();
        let write_scratch = scratch_gate.clone();
        let write_compiled = compiled.clone();
        let write_archive = archive_gate.clone();
        let migration_gate = gate.clone();
        let migration_metrics = metrics.clone();
        owners.threads.push(thread::Builder::new().name(format!("store-{db:?}-writer")).spawn(
            move || {
                IN_OWNER.with(|v| v.set(true));
                let opened = crate::session::catch_job(|| {
                    let file = write_settings.path.to_str().expect("validated database path");
                    let before = match turso::core::io::get_file_id(file) {
                        Ok(id) => Some(id),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                        Err(e) => return Err(e.into()),
                    };
                    let engine = Engine::open(&write_settings, write_compiled)?;
                    let id = turso::core::io::get_file_id(file)?;
                    if before.is_some_and(|original| original != id) {
                        return Err(Error::ReplacedFile(write_settings.path.clone()));
                    }
                    crate::migration::apply(
                        &engine
                            .session(false)
                            .with_scratch(write_scratch.as_deref())
                            .with_archive(write_archive.as_deref()),
                        db,
                        &plan,
                        || {
                            // No read pool or ready signal exists yet. Truncating between batches
                            // also bounds retained WAL state as the migrated corpus grows.
                            let admission = migration_gate
                                .reserve_truncate()
                                .filter(|admission| admission.wait_for_readers(READER_DRAIN));
                            if admission.is_none()
                                || !crate::checkpoint::run(&engine, true, &migration_metrics)
                            {
                                let metrics = migration_metrics.lock().unwrap();
                                return Err(Error::Operation(
                                    std::io::Error::other(format!(
                                        "startup backfill checkpoint failed: {:?}",
                                        metrics.last_checkpoint_error
                                    ))
                                    .into(),
                                ));
                            }
                            Ok(())
                        },
                    )
                    .map_err(|e| e.at_file(db, crate::OpenStage::Migrate, &write_settings.path))?;
                    let stamped = crate::opening::conversation_role(db)
                        && crate::pair::ticket(&engine.session(true))?.is_some();
                    Ok((engine, id, stamped))
                });
                let (engine, id, stamped) = match opened {
                    Ok(engine) => engine,
                    Err(error) => {
                        let _ = ready_tx.send(Err(error));
                        return;
                    }
                };
                if ready_tx.send(Ok((engine.database.clone(), id, stamped))).is_err() {
                    return;
                }
                let mut dirty = true;
                loop {
                    let mut completion = None;
                    match writer.next() {
                        Next::Job(priority, job) => {
                            let reply =
                                job(&engine, write_scratch.as_deref(), write_archive.as_deref());
                            dirty = true;
                            if priority == Priority::Batch && !quarantine.load(Ordering::Acquire) {
                                crate::checkpoint::run(&engine, false, &metrics);
                            }
                            completion = Some(reply);
                        }
                        // Some reader was the last to leave. That may have been a while ago,
                        // with others inside since: the gate knows, and is asked below.
                        Next::Maintenance => {}
                        Next::Closed => {
                            if !quarantine.load(Ordering::Acquire)
                                && let Some(_guard) = gate.try_truncate()
                            {
                                crate::checkpoint::run(&engine, true, &metrics);
                            }
                            break;
                        }
                    }
                    // No guard while a read the writer already waited for is still running:
                    // once per long read is enough.
                    if dirty
                        && !quarantine.load(Ordering::Acquire)
                        && writer.pending() == (0, 0)
                        && let Some(guard) = gate.reserve_truncate()
                    {
                        // Acknowledgement belongs to COMMIT, not to maintenance.
                        // In particular, an active reader may depend on this reply.
                        if let Some(reply) = completion.take() {
                            reply();
                        }
                        if guard.wait_for_readers(READER_DRAIN) {
                            dirty = !crate::checkpoint::run(&engine, true, &metrics);
                        } else {
                            // A read is running long. Its snapshot pins the WAL whatever this
                            // thread does, so waiting on gains nothing and would keep every
                            // other read, and the next write, waiting with it. Dropping the
                            // guard lets readers in again.
                            metrics.lock().unwrap().truncates_put_off += 1;
                        }
                    }
                    if let Some(reply) = completion {
                        reply();
                    }
                }
            },
        )?);
        let (database, id, stamped) = ready_rx.recv().map_err(|_| Error::Closed)??;
        if crate::opening::conversation_role(db) {
            for suffix in vault_layout::database_spec(db)
                .companions
                .suffixes(vault_layout::CompanionUse::Install)
            {
                let mut path = settings.path.as_os_str().to_owned();
                path.push(suffix);
                match std::fs::File::open(&path) {
                    Ok(file) => owners.held_files.push((suffix.to_string(), file)),
                    Err(error)
                        if !suffix.is_empty() && error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
            if turso::core::io::get_file_id(settings.path.to_str().unwrap())? != id {
                return Err(Error::ReplacedFile(settings.path.clone()));
            }
        }
        owners.file_id = Some(id);
        owners.inspect_seal.store(stamped, Ordering::Release);
        for index in 0..reader_count {
            let database = database.clone();
            let settings = settings.clone();
            let queue = readers.clone();
            let gate = owners.gate.clone();
            let scratch = scratch_gate.clone();
            let compiled = compiled.clone();
            let archive = archive_gate.clone();
            let (ready_tx, ready_rx) = mpsc::sync_channel(1);
            owners.threads.push(
                thread::Builder::new().name(format!("store-{db:?}-reader-{index}")).spawn(
                    move || {
                        IN_OWNER.with(|v| v.set(true));
                        let engine = match crate::session::catch_job(|| {
                            Engine::reader(database, &settings, compiled, index)
                        }) {
                            Ok(e) => e,
                            Err(error) => {
                                let _ = ready_tx.send(Err(error));
                                return;
                            }
                        };
                        if ready_tx.send(Ok(())).is_err() {
                            return;
                        }
                        loop {
                            match queue.next() {
                                Next::Job(_, job) => {
                                    let guard = gate.enter();
                                    let reply =
                                        job(&engine, scratch.as_deref(), archive.as_deref());
                                    drop(guard);
                                    reply();
                                }
                                Next::Maintenance => {}
                                Next::Closed => break,
                            }
                        }
                    },
                )?,
            );
            ready_rx.recv().map_err(|_| Error::Closed)??;
        }
        Ok(owners)
    }
    /// Turso can panic while stepping a corrupt b-tree. Independently read the
    /// file before attributing an application callback's panic to its database.
    pub(crate) fn integrity_check_failed(&self) -> bool {
        match self.request(true, Priority::Interactive, |s| s.integrity_check(), None) {
            Ok(messages) => messages != ["ok"],
            Err(Error::WrongKey { .. } | Error::Corrupt { .. } | Error::JobPanicked { .. }) => true,
            Err(_) => false,
        }
    }

    pub fn request<T: Send + 'static>(
        &self,
        read: bool,
        priority: Priority,
        work: impl FnOnce(&Session<'_>) -> Result<T> + Send + 'static,
        events: Option<Arc<crate::AvailabilityEvents>>,
    ) -> Result<T> {
        check_caller()?;
        let (tx, rx) = mpsc::sync_channel(1);
        let plans = self.plans.clone();
        let written = (!read).then(|| self.read_token.clone());
        let inspect_seal = self.inspect_seal.clone();
        let writer_events = events.clone();
        let job: Job = Box::new(move |engine, scratch, archive| {
            let mut changed = false;
            let reader_repair = Cell::new(None);
            let mut session =
                engine.session(read).with_scratch(scratch).with_archive(archive).with_plans(&plans);
            session.reader_repair = writer_events.as_ref().map(|_| &reader_repair);
            let result = crate::session::transaction(&session, |s| {
                if read || !inspect_seal.load(Ordering::Acquire) {
                    return work(s);
                }
                let before = crate::pair::changes(s)?;
                let value = work(s)?;
                if before != crate::pair::changes(s)? {
                    s.execute("DELETE FROM ah_pair_seal", ())?;
                    changed = true;
                }
                Ok(value)
            });
            if result.is_ok()
                && let Some(token) = written
            {
                token.invalidate();
            }
            if changed && result.is_ok() {
                inspect_seal.store(false, Ordering::Release);
            }
            let notify = result.is_ok()
                && writer_events.as_ref().is_some_and(|events| {
                    reader_repair.get().is_some_and(|next| {
                        events.reader_rebuild_required.swap(next, Ordering::AcqRel) != next
                    })
                });
            Box::new(move || {
                let _ = tx.send((result, notify));
            })
        });
        self.jobs[usize::from(!read)].fetch_add(1, Ordering::Relaxed);
        if read {
            self.readers.push(Priority::Interactive, job)?
        } else {
            self.writer.push(priority, job)?
        }
        let (result, notify) = rx.recv().map_err(|_| Error::Closed)?;
        if notify && let Some(events) = events {
            events.emit();
        }
        result
    }
    pub fn metrics(&self) -> Metrics {
        let mut m = self.metrics.lock().unwrap().clone();
        (m.interactive_pending, m.batch_pending) = self.writer.pending();
        m.statements_compiled = self.compiled.load(Ordering::Relaxed);
        m.read_jobs = self.jobs[0].load(Ordering::Relaxed);
        m.write_jobs = self.jobs[1].load(Ordering::Relaxed);
        m
    }

    // Only a Store maintenance guard can admit these non-transaction jobs. All
    // normal readers and writers have drained before its exclusive guard exists.
    pub(crate) fn maintenance<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Engine) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        check_caller()?;
        let (tx, rx) = mpsc::sync_channel(1);
        self.writer.push(
            Priority::Batch,
            Box::new(move |engine, _, _| {
                let result = crate::session::catch_job(|| work(engine));
                Box::new(move || {
                    let _ = tx.send(result);
                })
            }),
        )?;
        rx.recv().map_err(|_| Error::Closed)?
    }
}
impl Drop for Workers {
    fn drop(&mut self) {
        self.readers.close();
        self.writer.close();
        // Reader shutdown precedes the final writer checkpoint. The writer may
        // already have exited; all handles are joined before Store drops its lock.
        while let Some(thread) = self.threads.pop() {
            let _ = thread.join();
        }
    }
}
