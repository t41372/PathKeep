//! Assemble grant-checked native files in discovery order. Lanes prepare the
//! following files while the database writers install this group's receipts.
mod commit;
#[cfg(test)]
mod group_tests;
mod model;
mod pipeline;
mod prior;
use super::{
    BackupOptions,
    lanes::Lanes,
    preparation::{PlannedFile, Prepared, PreparedSlices},
    writer,
};
use crate::{Archive, ArtifactKind, Error, Result, SourceRoot, archive::BatchFile};
use std::{collections::VecDeque, time::Duration};
use vault_store::Db;

const GROUP_MODEL_BYTES: usize = 4 * super::WRITE_BYTES;
const GROUP_WORK: usize = 8_192;
const MAX_GROUPS: usize = 8;

/// Store workers may finish work while the ordered consumer is gathering another file.
/// Deliver optional observations outside both the transaction and the publication lock.
#[derive(Clone)]
struct Notices {
    send: std::sync::mpsc::Sender<super::BackupProgress>,
}
impl Notices {
    fn committed(&self, harness: crate::Harness, revision: &crate::archive::RevisionInfo) {
        let _ = self.send.send(super::BackupProgress {
            phase: "evidence_written".into(),
            harness: Some(harness),
            source_id: revision.source_id.clone(),
            revision_id: Some(revision.id),
            units: None,
            bytes: revision.byte_len,
        });
    }
}

struct Window {
    // Keep lane output charged through the last durable file receipt.
    _credits: Vec<super::lanes::OutputBudget>,
    first: usize,
    queue: VecDeque<Option<Prepared>>,
    groups: Vec<std::ops::Range<usize>>,
}

pub(super) struct Files<'a, 'b> {
    files: &'a [PlannedFile],
    lanes: &'a Lanes<'b, Prepared>,
    ordinal: usize,
    ready: VecDeque<Option<Prepared>>,
    lookahead: Option<Candidate>,
    lane_error: Option<Error>,
    release_points: std::collections::HashSet<usize>,
    pending: Option<Window>,
    outstanding: usize,
    requests: crossbeam_channel::Sender<Window>,
    receipts: crossbeam_channel::Receiver<Window>,
    file_delay: Duration,
    harness: crate::Harness,
    options: &'a BackupOptions,
}

#[derive(Clone, Copy)]
pub(super) struct Destination<'a> {
    pub archive: &'a Archive,
    pub root: &'a SourceRoot,
    pub root_id: &'a str,
    pub run: i64,
}

impl<'a, 'b> Files<'a, 'b> {
    pub fn run<T>(
        destination: Destination<'_>,
        options: &'a BackupOptions,
        files: &'a [PlannedFile],
        lanes: &'a Lanes<'b, Prepared>,
        publisher: &super::publication_timer::Publisher<'_>,
        consume: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let root = destination.root;
        std::thread::scope(|scope| {
            let (requests, work) = crossbeam_channel::bounded::<Window>(2);
            let (results, receipts) = crossbeam_channel::unbounded();
            let notices = options.progress.as_ref().map(|observe| {
                let (send, events) = std::sync::mpsc::channel();
                scope.spawn(move || {
                    for event in events {
                        observe(event);
                    }
                });
                Notices { send }
            });
            let worker = scope.spawn(move || {
                pipeline::run(
                    destination,
                    options,
                    files,
                    publisher,
                    notices.as_ref(),
                    work,
                    results,
                )
            });
            let mut stream = Self {
                files,
                lanes,
                options,
                harness: root.harness,
                ordinal: 0,
                ready: VecDeque::new(),
                lookahead: None,
                lane_error: None,
                release_points: publisher.release_points(root.harness, files),
                pending: None,
                outstanding: 0,
                requests,
                receipts,
                file_delay: crate::debug_delay::configured(
                    "PATHKEEP_TEST_AGENT_CAPTURE_FILE_DELAY_US",
                ),
            };
            let result = consume(&mut stream);
            drop(stream);
            worker.join().map_err(|_| Error::Integrity("capture writer stopped".into()))??;
            result
        })
    }

    fn announce(&self) -> Result<()> {
        super::notify_phase(self.options, "file_found", Some(self.harness));
        super::check_cancel(self.options)?;
        crate::debug_delay::wait(self.file_delay, &self.options.cancel)
    }

    pub fn next(&mut self) -> Result<Option<Prepared>> {
        if let Some(item) = self.ready.pop_front() {
            return Ok(item);
        }
        if self.outstanding == 0 {
            let window = if let Some(window) = self.pending.take() {
                self.announce_window(&window)?;
                window
            } else {
                self.gather(false)?.expect("leading window")
            };
            if window.groups.is_empty() {
                self.ready = window.queue;
                return Ok(self.ready.pop_front().flatten());
            }
            super::check_cancel(self.options)?;
            self.submit(window)?;
        }
        if self.ordinal < self.files.len() && self.pending.is_none() {
            self.pending = self.gather(true)?;
        }
        if let Some(next) = self.pending.take() {
            // The first receipt and waiting cross-root families are user-visible
            // publication boundaries. Hand them to the consumer before reading ahead.
            let barrier = self.release_points.contains(&next.first)
                || next.first == 1
                || self.release_points.contains(&next.first.saturating_sub(1));
            if next.groups.is_empty() || barrier {
                self.pending = Some(next);
            } else {
                self.announce_window(&next)?;
                self.submit(next)?;
            }
        }
        let window = self
            .receipts
            .recv()
            .map_err(|_| Error::Integrity("capture writer disconnected".into()))?;
        self.outstanding -= 1;
        self.ready = window.queue;
        Ok(self.ready.pop_front().flatten())
    }

    fn submit(&mut self, window: Window) -> Result<()> {
        self.requests
            .send(window)
            .map_err(|_| Error::Integrity("capture writer disconnected".into()))?;
        self.outstanding += 1;
        Ok(())
    }

    fn announce_window(&self, window: &Window) -> Result<()> {
        for _ in &window.queue {
            self.announce()?;
        }
        Ok(())
    }

    fn gather(&mut self, speculative: bool) -> Result<Option<Window>> {
        if self.lane_error.is_some() {
            return if speculative {
                Ok(None)
            } else {
                Err(self.lane_error.take().expect("lane error"))
            };
        }
        if !speculative {
            self.announce()?;
        }
        let first = self.ordinal;
        let mut queue = VecDeque::new();
        let mut credits = Vec::new();
        let mut window_bytes = 0;
        let mut evidence_bytes = 0;
        let mut bytes = 0;
        let mut work = 0;
        let mut groups = Vec::new();
        let mut group_start = 0;
        while self.ordinal < self.files.len() {
            // A later root may supply the parent of an already committed child.
            // Give that source its own publication boundary; other files share windows.
            if !queue.is_empty() && self.release_points.contains(&self.ordinal) {
                break;
            }
            let candidate = if let Some(next) = self.lookahead.take() {
                next
            } else {
                let prepared = if queue.is_empty() && !speculative {
                    self.lanes.take_charged(self.ordinal)?
                } else {
                    match self.lanes.gather(self.ordinal, !queue.is_empty()) {
                        Ok(Some(next)) => next,
                        Ok(None) => break,
                        Err(error) => {
                            self.lane_error = Some(error);
                            break;
                        }
                    }
                };
                let cost = charge(self.harness, &self.files[self.ordinal], prepared.item.as_ref());
                Candidate { prepared: prepared.item, credit: prepared.credit, cost }
            };
            if !queue.is_empty() {
                let Some(cost) = &candidate.cost else {
                    self.lookahead = Some(candidate);
                    break;
                };
                if window_bytes + cost.memory() > crate::archive::EVIDENCE_WRITE_BYTES {
                    self.lookahead = Some(candidate);
                    break;
                }
                if bytes + cost.model > GROUP_MODEL_BYTES
                    || evidence_bytes + cost.evidence > crate::archive::EVIDENCE_WRITE_BYTES
                    || work + cost.statements > GROUP_WORK
                    || queue.len() - group_start >= 128
                {
                    groups.push(group_start..queue.len());
                    group_start = queue.len();
                    evidence_bytes = 0;
                    work = 0;
                    bytes = 0;
                    if groups.len() == MAX_GROUPS {
                        self.lookahead = Some(candidate);
                        break;
                    }
                }
            }
            if !speculative && !queue.is_empty() {
                self.announce()?;
            }
            self.ordinal += 1;
            credits.extend(candidate.credit);
            queue.push_back(candidate.prepared);
            let Some(cost) = candidate.cost else { break };
            window_bytes += cost.memory();
            bytes += cost.model;
            evidence_bytes += cost.evidence;
            work += cost.statements;
            // Deliver the first durable progress unit promptly.
            if first == 0 || self.release_points.contains(&first) {
                break;
            }
        }
        if bytes > 0 {
            groups.push(group_start..queue.len());
        }
        Ok((!queue.is_empty()).then_some(Window { first, queue, groups, _credits: credits }))
    }
}

struct Candidate {
    credit: Option<super::lanes::OutputBudget>,
    prepared: Option<Prepared>,
    cost: Option<Cost>,
}

struct Cost {
    evidence: usize,
    model: usize,
    statements: usize,
}
impl Cost {
    fn memory(&self) -> usize {
        self.evidence + self.model
    }
}

fn charge(
    harness: crate::Harness,
    file: &PlannedFile,
    prepared: Option<&Prepared>,
) -> Option<Cost> {
    if !matches!(
        file.artifact.kind,
        ArtifactKind::Transcript | ArtifactKind::Metadata | ArtifactKind::Attachment
    ) {
        return None;
    }
    let (mut bytes, parsed) = match prepared? {
        Prepared::Native(native) => {
            let bytes = match native.payloads.as_ref()? {
                PreparedSlices::Buffered(parts) => parts.items.iter().map(|p| p.bytes()).sum(),
                PreparedSlices::Staged(chunks) => chunks.pending_bytes(),
            };
            (bytes, native.parsed.as_ref())
        }
        Prepared::Retained { parsed, .. } => (0, parsed.as_ref()),
        _ => return None,
    };
    // Weight both page traffic and statement work. One long transcript should
    // not set the file count for the following directory of tiny sidecars.
    let mut statements = 32;
    let mut model = 1024;
    if file.artifact.kind == ArtifactKind::Transcript && file.artifact.current {
        let scan = parsed?;
        if matches!(file.work, super::preparation::Work::Refresh { .. }) {
            let refs = scan.references.as_ref()?;
            return Some(Cost {
                evidence: refs
                    .iter()
                    .filter_map(|r| r.local.as_ref())
                    .map(|l| l.bytes())
                    .sum::<usize>()
                    + 1024,
                model: 1024,
                statements: 32 + refs.len() * 4,
            });
        }
        statements += 48
            + scan.pages.as_ref()?.pieces() * 2
            + scan.summary.as_ref().map_or(0, |s| s.rows())
            + scan.gaps.as_ref().map_or(0, |g| g.bytes() / 32);
        if !model::independent(harness, file, scan)
            || scan.report.session.as_ref().is_none_or(|metadata| {
                crate::archive::projection::validate_metadata(metadata).is_err()
            })
            || !scan.first_line_complete
            || scan.key.as_ref().is_none_or(|k| k.native_id.is_empty())
            || (scan.references.is_none()
                && scan.report.references.iter().any(|r| r.kind != "lineage"))
        {
            return None;
        }
        bytes += scan.encoded.as_ref()?.bytes()
            + scan
                .references
                .iter()
                .flatten()
                .filter_map(|r| r.local.as_ref())
                .map(|l| l.bytes())
                .sum::<usize>();
        model += scan.summary.as_ref().map_or(0, |s| s.bytes())
            + scan.gaps.as_ref().map_or(0, |g| g.bytes())
            + scan.pages.as_ref()?.write_bytes();
    }
    Some(Cost {
        evidence: bytes + file.artifact.relative_path.len() + 1024,
        model,
        statements: statements + model.div_ceil(4096),
    })
}
