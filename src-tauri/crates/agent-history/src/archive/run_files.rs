//! The active producer's per-source accounting. Only transitions and exceptions
//! need individual durable receipts. Totals commit with the corresponding work.
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct RunFiles {
    run: Option<i64>,
    files: HashMap<String, File>,
    sightings: HashMap<(String, String), HashMap<String, i64>>,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct File {
    pub visited: bool,
    pub seen: bool,
    pub absent: bool,
    /// Counted byte length and whether this run saved a changed revision.
    pub saved: Option<(i64, bool)>,
    pub classified: bool,
}

impl RunFiles {
    pub fn file(&mut self, run: i64, id: &str) -> &mut File {
        if self.run != Some(run) {
            self.files.clear();
            self.sightings.clear();
            self.run = Some(run);
        }
        self.files.entry(id.to_owned()).or_default()
    }

    pub fn seen(&self, run: i64, id: &str) -> bool {
        self.run == Some(run) && self.files.get(id).is_some_and(|f| f.seen)
    }

    pub fn sighting(&mut self, tool: &str, root: &str, id: &str, at: i64) {
        self.sightings
            .entry((tool.to_owned(), root.to_owned()))
            .or_default()
            .insert(id.to_owned(), at);
    }
    pub fn listed(&mut self, tool: &str, root: &str) {
        self.sightings.remove(&(tool.to_owned(), root.to_owned()));
    }
}

impl super::Archive {
    /// A cancelled or incomplete listing cannot advance the clock for the entire
    /// root. Preserve just the sightings its clock could not account for.
    pub(crate) fn finish_sightings(&self) -> crate::Result<()> {
        let state = std::mem::take(&mut *self.run_files.lock().expect("run files"));
        let mut pending = state.sightings.into_values().flatten();
        loop {
            let page: Vec<_> = pending.by_ref().take(128).collect();
            if page.is_empty() {
                return Ok(());
            }
            self.store.write(vault_store::Db::AgentHistoryEvidence,vault_store::Priority::Batch,move |tx| {
                for (id,at) in page {
                    tx.execute("UPDATE ah_sources SET last_seen_at=?2 WHERE id=?1 AND missing_since IS NULL
                        AND (last_seen_at IS NULL OR last_seen_at<?2)",vault_store::params![id,at])?;
                }
                Ok(())
            })?;
        }
    }
}
