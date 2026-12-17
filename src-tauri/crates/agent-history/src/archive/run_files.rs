//! The active producer's per-source accounting. Only transitions and exceptions
//! need individual durable receipts. Totals commit with the corresponding work.
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct RunFiles {
    run: Option<i64>,
    pub resume_sealed: bool,
    pub codex_bases: Option<std::collections::HashSet<String>>,
    pub windows: u64,
    pub groups: u64,
    summaries: HashMap<i64, crate::chats::NativeSummary>,
    summary_bytes: usize,
    pub launch_calls: HashMap<i64, Option<String>>,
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
    fn select_run(&mut self, run: Option<i64>) {
        if self.run != run {
            self.run = run;
            self.files.clear();
            self.launch_calls.clear();
            self.summaries.clear();
            self.summary_bytes = 0;
            self.sightings.clear();
        }
    }
    pub fn file(&mut self, run: i64, id: &str) -> &mut File {
        self.select_run(Some(run));
        self.files.entry(id.to_owned()).or_default()
    }

    /// A raw transaction can roll back on Stop. Stage just the affected accounting
    /// rows, then merge them after commit alongside the durable receipts.
    pub(super) fn transaction<'a>(&self, run: i64, sources: impl Iterator<Item = &'a str>) -> Self {
        let files = sources
            .filter_map(|id| {
                self.files
                    .get(id)
                    .filter(|_| self.run == Some(run))
                    .map(|file| (id.to_owned(), *file))
            })
            .collect();
        Self { run: Some(run), files, ..Default::default() }
    }

    pub(super) fn committed(&mut self, delta: Self) {
        self.select_run(delta.run);
        self.files.extend(delta.files);
        for (scope, sightings) in delta.sightings {
            self.sightings.entry(scope).or_default().extend(sightings);
        }
    }

    /// An unresolved parent can outlive the lane's batch. Keep only bounded
    /// reductions for immutable projection attempts; a cache miss uses its pages.
    pub fn keep_summary(&mut self, attempt: i64, summary: crate::chats::NativeSummary) {
        let bytes = summary.bytes() + 1024;
        if self.summary_bytes + bytes <= 64 << 20 {
            self.summary_bytes += bytes;
            self.summaries.insert(attempt, summary);
        }
    }
    pub fn summary_size(&self, attempt: i64) -> usize {
        self.summaries.get(&attempt).map_or(0, |s| s.bytes())
    }

    pub fn take_summary(&mut self, attempt: i64) -> Option<crate::chats::NativeSummary> {
        let summary = self.summaries.remove(&attempt)?;
        self.summary_bytes -= summary.bytes() + 1024;
        Some(summary)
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
        let sightings = std::mem::take(&mut self.run_files.lock().expect("run files").sightings);
        let mut pending = sightings.into_values().flatten();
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
