//! Chooses when the writer should checkpoint. Reader admission and SQL live in the parent module.
use super::{Gate, Metrics, READER_DRAIN, run};
use crate::{Result, engine::Engine};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use turso::core::storage::sqlite3_ondisk::{WAL_FRAME_HEADER_SIZE, WAL_HEADER_SIZE};

/// SQLite's default of 1,000 pages bounds normal growth to about 4 MiB plus one transaction.
const CHECKPOINT_FRAMES: u64 = 1_000;
/// Wait through the gaps between a backup's synchronous writes, then reclaim its remaining WAL.
const IDLE_GRACE: Duration = Duration::from_secs(1);

/// Tracks growth since backfill while a long snapshot prevents truncation.
pub(crate) struct Schedule {
    wal: PathBuf,
    frame_bytes: u64,
    last_checkpoint: u64,
    deferred: bool,
    deadline: Option<Instant>,
}

impl Schedule {
    fn length(&self) -> io::Result<u64> {
        match fs::metadata(&self.wal) {
            Ok(meta) => Ok(meta.len()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
            Err(error) => Err(error),
        }
    }

    #[cfg(test)]
    fn frames(&self) -> io::Result<u64> {
        Ok(self.length()?.saturating_sub(WAL_HEADER_SIZE as u64) / self.frame_bytes)
    }

    pub(crate) fn new(engine: &Engine, db: &Path) -> Result<Self> {
        let page_size = engine.rt.block_on(async {
            let mut rows = engine.conn.query("PRAGMA main.page_size", ()).await?;
            let row = rows.next().await?.ok_or(turso::Error::QueryReturnedNoRows)?;
            row.get::<i64>(0)
        })? as u64;
        let mut wal = db.to_path_buf();
        wal.as_mut_os_string().push("-wal");
        Ok(Self {
            wal,
            frame_bytes: page_size + WAL_FRAME_HEADER_SIZE as u64,
            last_checkpoint: 0,
            deferred: false,
            // Startup migrations can leave frames even if nobody submits a job.
            deadline: Some(Instant::now() + IDLE_GRACE),
        })
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    pub(crate) fn job_finished(&mut self) {
        self.deadline = Some(Instant::now() + IDLE_GRACE);
    }

    pub(crate) fn due(&self) -> bool {
        self.deferred || self.deadline.is_some_and(|end| Instant::now() >= end)
    }

    pub(crate) fn service(
        &mut self,
        engine: &Engine,
        gate: &Gate,
        quarantine: &AtomicBool,
        metrics: &Mutex<Metrics>,
    ) {
        let idle = self.deadline.is_some_and(|end| Instant::now() >= end);
        if idle {
            self.deadline = None;
        }
        if quarantine.load(Ordering::Acquire) {
            self.deadline = None;
            self.deferred = false;
            return;
        }
        let length = match self.length() {
            Ok(length) => length,
            Err(error) => {
                metrics.lock().unwrap().last_checkpoint_error = Some(Arc::new(error.into()));
                self.deadline = Some(Instant::now() + IDLE_GRACE);
                return;
            }
        };
        if length == 0 {
            self.deadline = None;
            self.deferred = false;
            self.last_checkpoint = 0;
            return;
        }
        let frames = length.saturating_sub(WAL_HEADER_SIZE as u64) / self.frame_bytes;
        // A write that changed nothing still leaves the WAL's header (opening an archive makes
        // such writes). There is nothing to backfill, so it goes now rather than after the idle
        // grace: an archive opened and left alone keeps its files as they were.
        let header_only = frames == 0;
        let grown = frames.saturating_sub(self.last_checkpoint) >= CHECKPOINT_FRAMES;
        if !grown && !idle && !self.deferred && !header_only {
            return;
        }
        if let Some(guard) = gate.reserve_truncate() {
            if guard.wait_for_readers(READER_DRAIN) {
                if !quarantine.load(Ordering::Acquire) {
                    if run(engine, true, metrics) {
                        self.deadline = None;
                        self.last_checkpoint = 0;
                    } else {
                        self.deadline = Some(Instant::now() + IDLE_GRACE);
                        self.last_checkpoint = frames;
                    }
                }
                self.deferred = false;
                return;
            }
            metrics.lock().unwrap().truncates_put_off += 1;
        }
        // Release admission before backfilling. A pinned WAL keeps growing after PASSIVE,
        // so backfill again only once another threshold's worth of frames has arrived.
        if (grown || !self.deferred) && !quarantine.load(Ordering::Acquire) {
            run(engine, false, metrics);
            self.last_checkpoint = frames;
        }
        self.deferred = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, Db, engine::Settings, session::transaction};

    #[test]
    fn file_length_counts_frames_across_empty_writes_and_passive_backfill() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::new(dir.path());
        let mut settings = Settings::new(&config, Db::Archive);
        settings.scratch = None;
        let engine = Engine::open(&settings, Default::default()).unwrap();
        let session = engine.session(false);
        session.execute("CREATE TABLE visits(id INTEGER PRIMARY KEY)", ()).unwrap();
        let schedule = Schedule::new(&engine, &settings.path).unwrap();
        let metrics = Mutex::new(Metrics::default());
        assert!(run(&engine, true, &metrics));
        transaction(&session, |s| s.execute("DELETE FROM visits WHERE id=1", ()).map(drop))
            .unwrap();
        assert_eq!(schedule.frames().unwrap(), 0);
        transaction(&session, |s| s.execute("INSERT INTO visits VALUES (1)", ()).map(drop))
            .unwrap();
        let frames = schedule.frames().unwrap();
        assert!(frames > 0);
        assert!(run(&engine, false, &metrics));
        assert_eq!(metrics.lock().unwrap().last_checkpoint_frames, Some(frames as i64));
        assert_eq!(schedule.frames().unwrap(), frames);
        assert!(run(&engine, true, &metrics));
        assert_eq!(schedule.frames().unwrap(), 0);
    }
}
