//! A visible archive can arrive without its disposable index. The owner starts
//! this work. Searches and new backups wait. Browsing and inventory remain available.
use crate::{Archive, Result};
use std::sync::{Arc, Condvar, Mutex};
use vault_store::{CancelToken, Db};

#[derive(Default)]
pub(crate) struct InitialSearch {
    state: Mutex<State>,
    ready: Condvar,
}
#[derive(Default)]
struct State {
    active: Option<Arc<CancelToken>>,
    retry: bool,
}

struct Attempt {
    owner: Arc<Archive>,
    token: Arc<CancelToken>,
    complete: bool,
}
impl Drop for Attempt {
    fn drop(&mut self) {
        let preparation = &self.owner.initial_search;
        let mut state = preparation.state.lock().unwrap();
        if state.active.as_ref().is_some_and(|t| Arc::ptr_eq(t, &self.token)) {
            state.active = None;
            state.retry = !self.complete;
            preparation.ready.notify_all();
        }
    }
}

impl Archive {
    /// Prepare an omitted index at the owner's visibility transition. A present
    /// but unreadable index stays on the explicit repair path.
    pub fn prepare_visible_search(self: &Arc<Self>) -> Result<()> {
        let mut state = self.initial_search.state.lock().unwrap();
        if state.active.as_ref().is_some_and(|t| t.check().is_ok()) {
            return Ok(());
        }
        // Hold the generation through the watermark check too. Maintenance may
        // retire the index and its key as soon as the last lease is dropped.
        let lease = self.jobs.enter(None)?;
        let resume = state.retry || state.active.is_some();
        // A current commit needs neither a worker nor a waiting search.
        if !resume && !self.needs_preparation()? {
            return Ok(());
        }
        let token = Arc::new(CancelToken::new());
        state.active = Some(token.clone());
        drop(state);
        let mut attempt = Attempt { owner: self.clone(), token, complete: false };
        std::thread::Builder::new().name("retained-conversation-search".into()).spawn(
            move || {
                let _lease = lease;
                let result = attempt.owner.prepare_retained_index(&attempt.token);
                attempt.complete = result.is_ok();
                if let Err(error) = result
                    && !matches!(error, crate::Error::Cancelled)
                {
                    eprintln!("PathKeep could not prepare retained conversation search: {error}");
                }
                drop(attempt);
            },
        )?;
        Ok(())
    }
    fn needs_preparation(&self) -> Result<bool> {
        if !self.search_path.try_exists()? {
            return Ok(true);
        }
        let pending = self.store.read(Db::AgentHistoryReadModel, |s| {
            s.query_one(
                "SELECT EXISTS(SELECT 1 FROM ah_meta WHERE key='initial_search_pending')",
                (),
                |r| Ok(r.get::<i64>(0)? != 0),
            )
        })?;
        if pending {
            return Ok(true);
        }
        match super::index::open(self) {
            Ok(index) => {
                let behind =
                    index.watermark < self.projection_generation()? || self.search_cards_dirty()?;
                Ok(behind && !self.last_index_update_paused()?)
            }
            Err(crate::Error::IndexBehind) => {
                Ok(super::index::superseded_generation(self).unwrap_or(false))
            }
            _ => Ok(false),
        }
    }

    // A pause defers catch-up only while the previous commit can serve searches.
    // Closing interrupts the task, but its acknowledged controls survive.
    fn last_index_update_paused(&self) -> Result<bool> {
        Ok(self.store.read(Db::AgentHistoryEvidence, |s| {
            s.query_one(
                "SELECT coalesce((SELECT decision='pause' FROM ah_backup_deliveries
                 WHERE task_id=(SELECT task_id FROM ah_desktop_backups ORDER BY run_id DESC LIMIT 1)
                 AND decision IN ('pause','resume','cancel') ORDER BY rowid DESC LIMIT 1),0)",
                (),
                |row| Ok(row.get::<i64>(0)? != 0),
            )
        })?)
    }

    fn prepare_retained_index(&self, token: &CancelToken) -> Result<()> {
        // The index writer serializes commits, but a backup can also change
        // the projection generation before it reaches that writer.
        let _publication = self
            .publication_gate
            .lock()
            .map_err(|_| crate::Error::Integrity("publication lock".into()))?;
        let report = self.synchronize_search_with_cancel(&|| token.check().is_err())?;
        // A previous attempt could have committed before clearing its intent.
        if !report.rebuilt {
            self.clear_search_intent()?;
        }
        Ok(())
    }

    /// The same build may be started by a backup or the visibility worker.
    /// Record intent under the writer gate before either can remove v4.
    pub(super) fn save_search_intent(&self) -> Result<()> {
        self.store.write(
            vault_store::Db::AgentHistoryReadModel,
            vault_store::Priority::Batch,
            |s| {
                s.execute(
                    "INSERT OR IGNORE INTO ah_meta(key,value) VALUES('initial_search_pending','1')",
                    (),
                )?;
                Ok(())
            },
        )?;
        Ok(())
    }

    pub(super) fn clear_search_intent(&self) -> Result<()> {
        self.store.write(
            vault_store::Db::AgentHistoryReadModel,
            vault_store::Priority::Batch,
            |s| {
                s.execute("DELETE FROM ah_meta WHERE key='initial_search_pending'", ())?;
                Ok(())
            },
        )?;
        Ok(())
    }

    /// An explicit retry after a failed upgrade should not require relocking.
    pub fn retry_search_preparation(self: &Arc<Self>) -> Result<()> {
        if self.initial_search.state.lock().unwrap().retry {
            self.prepare_visible_search()?;
        }
        Ok(())
    }

    /// Reader repair needs a settled checkpoint. A new backup needs the publication
    /// lock. Either caller can stop waiting without cancelling the shared rebuild.
    pub fn wait_for_search_preparation(&self, cancel: &CancelToken) -> Result<()> {
        let pending = &self.initial_search;
        let mut state = pending.state.lock().unwrap();
        loop {
            cancel.check().map_err(|_| crate::Error::Cancelled)?;
            if state.active.is_none() {
                return Ok(());
            }
            state =
                pending.ready.wait_timeout(state, std::time::Duration::from_millis(100)).unwrap().0;
        }
    }
    /// Revoking visibility stops the owner-started build at a bounded batch.
    pub fn cancel_visible_search(&self) {
        if let Some(token) = &self.initial_search.state.lock().unwrap().active {
            token.cancel();
        }
    }
}
impl InitialSearch {
    /// Waiting belongs to the request. Cancelling it leaves the archive's
    /// owner free to finish rebuilding for subsequent callers.
    pub(super) fn wait_for_stream(
        &self,
        cancel: &CancelToken,
        mut progress: impl FnMut() -> Result<()>,
    ) -> Result<()> {
        loop {
            cancel.check()?;
            let state = self.state.lock().unwrap();
            if state.active.is_none() {
                return if state.retry { Err(crate::Error::IndexPrepareFailed) } else { Ok(()) };
            }
            drop(state);
            progress()?;
            let state = self.state.lock().unwrap();
            if state.active.is_some() {
                drop(
                    self.ready.wait_timeout(state, std::time::Duration::from_millis(100)).unwrap(),
                );
            }
        }
    }
    #[cfg(test)]
    pub(super) fn wait(&self) {
        drop(self.ready.wait_while(self.state.lock().unwrap(), |s| s.active.is_some()).unwrap());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Harness, SearchQuery, SourceRoot, capture::BackupOptions};
    #[test]
    fn owner_loss_before_the_first_watermark_resumes_from_retained_bytes() {
        const CHILD: &str = "PATHKEEP_INITIAL_INDEX_CRASH_FIXTURE";
        if let Some(root) = std::env::var_os(CHILD) {
            let archive = Arc::new(Archive::open(std::path::Path::new(&root), b"").unwrap());
            archive.prepare_visible_search().unwrap();
            archive.initial_search.wait();
            panic!("did not stop at initial index creation");
        }
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("archive");
        let native = tmp.path().join("pi");
        std::fs::create_dir_all(native.join("sessions")).unwrap();
        std::fs::write(
            native.join("sessions/one.jsonl"),
            br#"{"type":"session","version":3,"id":"saved","cwd":"/fixture"}
{"type":"message","id":"m","message":{"role":"user","content":"indexcrashneedle"}}
"#,
        )
        .unwrap();
        {
            let archive = Archive::create_unencrypted(&root).unwrap();
            archive
                .backup(
                    &[SourceRoot { root: native.clone(), harness: Harness::Pi }],
                    &BackupOptions::default(),
                )
                .unwrap();
            std::fs::remove_dir_all(&archive.search_path).unwrap();
        }
        std::fs::remove_dir_all(native).unwrap();
        let name = std::thread::current().name().unwrap().to_owned();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name])
            .env(CHILD, &root)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(76));
        let archive = Arc::new(Archive::open(&root, b"").unwrap());
        archive.prepare_visible_search().unwrap();
        assert_eq!(
            archive
                .search(&SearchQuery {
                    text: "indexcrashneedle".into(),
                    harness: None,
                    project_path: None,
                    limit: 5
                })
                .unwrap()
                .total,
            1
        );
    }
}
