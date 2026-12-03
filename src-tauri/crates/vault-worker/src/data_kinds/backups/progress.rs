//! Live progress counts committed native units. Identity announcements come from
//! the run-local unique insert. A first save has no known denominator.
use agent_history::capture::{BackupPhaseTimes, BackupProgress};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Units {
    found: u64,
    files: u64,
    bytes: u64,
    roots: u64,
    updated: u64,
    children: u64,
}
impl Units {
    fn apply(&mut self, p: &BackupProgress) {
        match p.phase.as_str() {
            "file_found" => self.found += 1,
            "raw_committed" => {
                self.files += 1;
                self.bytes += p.bytes;
            }
            "new-root" => self.roots += 1,
            "updated-root" => self.updated += 1,
            "new-child" => self.children += 1,
            _ => {}
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolProgress<'a> {
    tool: &'a str,
    files_found: String,
    files_committed: String,
    bytes_committed: String,
    new_roots: String,
    updated_roots: String,
    new_children: String,
}

#[derive(Default)]
pub(super) struct Progress {
    timing: Option<PhaseTimes>,
    sum: Units,
    tools: BTreeMap<&'static str, Units>,
    last: Option<Instant>,
    first_commit: bool,
}
impl Progress {
    pub fn advance(&mut self, p: &BackupProgress) -> Option<Value> {
        self.sum.apply(p);
        if let Some(tool) = p.harness {
            self.tools.entry(tool.as_str()).or_default().apply(p);
        }
        let commit = p.phase == "raw_committed" && !self.first_commit;
        self.first_commit |= commit;
        let display = match p.phase.as_str() {
            "file_found" if self.first_commit => Some(("capture", "files", self.sum.files)),
            "file_found" => Some(("discovery", "files", self.sum.found)),
            "raw_committed" => Some(("capture", "bytes", self.sum.bytes)),
            "new-root" | "updated-root" => {
                Some(("capture", "conversations", self.sum.roots + self.sum.updated))
            }
            "new-child" => Some(("capture", "children", self.sum.children)),
            "index" => Some(("index", "files", self.sum.files)),
            "finishing" => Some(("finishing", "files", self.sum.files)),
            _ => None,
        };
        if let Some(timing) = &mut self.timing {
            timing.observe(&p.phase, display.map(|(phase, _, _)| phase));
        }
        let (phase, unit, done) = display?;
        if !commit
            && !matches!(p.phase.as_str(), "index" | "finishing")
            && self.last.is_some_and(|last| last.elapsed() < Duration::from_millis(100))
        {
            return None;
        }
        self.last = Some(Instant::now());
        let per_tool = self
            .tools
            .iter()
            .map(|(tool, u)| ToolProgress {
                tool,
                files_found: u.found.to_string(),
                files_committed: u.files.to_string(),
                bytes_committed: u.bytes.to_string(),
                new_roots: u.roots.to_string(),
                updated_roots: u.updated.to_string(),
                new_children: u.children.to_string(),
            })
            .collect::<Vec<_>>();
        Some(
            json!({"phase":phase,"unit":unit,"done":done.to_string(),"total":null,"perTool":per_tool}),
        )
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
        let captured =
            count("filesCaptured").or_else(|| report.map(|r| r.captured)).unwrap_or(self.sum.files);
        let unchanged = count("filesUnchanged").or_else(|| report.map(|r| r.unchanged));
        let found = self.sum.found;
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
