//! Live progress counts committed native units. Identity announcements come from
//! the run-local unique insert. A first save has no known denominator.
mod display;
use agent_history::capture::{BackupPhaseTimes, BackupProgress};
use display::DisplayProgress;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Progress {
    timing: Option<PhaseTimes>,
    display: DisplayProgress,
}

impl Progress {
    pub fn advance(&mut self, p: &BackupProgress) -> Option<Value> {
        let frame = self.display.advance(p);
        if let Some(timing) = &mut self.timing {
            timing.observe(&p.phase, self.display.phase());
        }
        frame
    }
}

// Durations are time between native boundaries. A file with a cached revision
// has no raw/staged/published transition, so its checks stay in raw_or_cached.
struct PhaseTimes {
    start: Instant,
    since: Instant,
    phase: &'static str,
    detail: Option<&'static str>,
    times: BTreeMap<&'static str, Duration>,
}

impl PhaseTimes {
    fn account_until(&mut self, at: Instant) {
        let elapsed = at.duration_since(self.since);
        *self.times.entry(self.phase).or_default() += elapsed;
        if let Some(detail) = self.detail {
            *self.times.entry(detail).or_default() += elapsed;
        }
        self.since = at;
    }
    fn observe(&mut self, event: &str, display: Option<&'static str>) {
        let detail = match event {
            "file_found" => Some("raw_or_cached"),
            "raw_committed" => Some("projection"),
            "projection_staged" => Some("source_publication"),
            "projection_published" => None,
            "new-root" | "updated-root" | "new-child" => Some("between_files"),
            "index" | "finishing" => None,
            _ => return,
        };
        let phase = display.unwrap_or(self.phase);
        if phase != self.phase || detail != self.detail {
            self.account_until(Instant::now());
            self.phase = phase;
            self.detail = detail;
        }
    }
    fn seconds(&self, phase: &str) -> f64 {
        self.times.get(phase).copied().unwrap_or_default().as_secs_f64()
    }
}

impl Progress {
    pub fn begin(&mut self) {
        let now = Instant::now();
        self.timing = Some(PhaseTimes {
            start: now,
            since: now,
            phase: "discovery",
            detail: None,
            times: BTreeMap::new(),
        });
    }
    pub fn log_summary(
        &mut self,
        trigger: &str,
        end: Instant,
        bytes: u64,
        native: BackupPhaseTimes,
        report: Option<&agent_history::capture::BackupReport>,
        totals: Option<&Value>,
    ) {
        let mut timing = self.timing.take().expect("backup timer started");
        timing.account_until(end);
        let count = |key: &str| totals?.get(key)?.as_str()?.parse::<u64>().ok();
        let captured = count("filesCaptured")
            .or_else(|| report.map(|r| r.captured))
            .unwrap_or(self.display.files());
        let unchanged = count("filesUnchanged").or_else(|| report.map(|r| r.unchanged));
        let found = self.display.found();
        let visited = count("filesVisited");
        // Discovery announces root artifacts. The receipt also accounts for references.
        let deferred = visited
            .zip(unchanged)
            .map(|(seen, same)| seen.saturating_sub(captured.saturating_add(same)));
        // A destination failure can also make the receipt unavailable.
        let numeric = |n: Option<u64>| n.map_or(-1, i128::from);
        let (visited, unchanged, deferred) =
            (numeric(visited), numeric(unchanged), numeric(deferred));
        let trigger = match trigger {
            "manual" | "menu-bar" | "enable" | "scheduled" | "retry" => trigger,
            _ => "other",
        };
        let seconds = |p| timing.seconds(p);
        let wall = end.duration_since(timing.start).as_secs_f64();
        let capture = seconds("capture");
        log::info!(
            target: "pathkeep::agent_backup",
            "agent backup trigger={trigger} files_found={found} visited={visited} captured={captured} \
             unchanged={unchanged} deferred={deferred} source_bytes_read={bytes} wall_s={wall:.3} \
             discovery_s={:.3} capture_s={capture:.3} raw_or_cached_s={:.3} projection_s={:.3} \
             source_publication_s={:.3} membership_s={:.3} reader_publication_s={:.3} between_files_s={:.3} \
             index_s={:.3} finishing_s={:.3}",
            seconds("discovery"), seconds("raw_or_cached"), seconds("projection"),
            seconds("source_publication"), native.membership.as_secs_f64(), native.reader_publication.as_secs_f64(), seconds("between_files"),
            seconds("index"), seconds("finishing"),
        );
    }
}
