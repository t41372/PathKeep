//! Responsibilities: prepare at most two fresh transcripts ahead of ordered capture.
//! Not responsible for: admission, writes, progress events or publication.
use super::{BackupOptions, files, projection};
use crate::{
    Archive, Artifact, Error, Harness, ParseContext, Result, SourceRoot,
    archive::{Payload, SLICE_BYTES, SliceCodec},
};
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    time::Duration,
};
use vault_store::CancelToken;

/// Inventory can nominate a transcript missing from the published source list.
/// A reference may still introduce its raw head before the ordered turn.
pub(super) struct PlannedFile {
    pub artifact: Artifact,
    pub fresh: bool,
}

/// Only a grant-bound copy matching this inspection can use these derived values.
pub(super) struct PreparedFile {
    pub snapshot: files::FileSnapshot,
    pub payloads: Option<Vec<Payload>>,
    pub parsed: Option<Box<projection::Scan>>,
}

// Each ordinal has independent credits. The later file cannot take the head's
// input space. A large file supplies a streaming inspection and no payloads.
const LANE_BYTES: u64 = 8 * 1024 * 1024;

fn prepare(
    archive: &Archive,
    root: &SourceRoot,
    file: &Artifact,
    options: &BackupOptions,
    stop: &CancelToken,
) -> Result<PreparedFile> {
    let cancelled = || options.cancel.check().is_err() || stop.check().is_err();
    let (snapshot, bytes) = archive.source_files.inspect_buffered(
        &file.path,
        &root.root,
        options.directory(&root.root)?,
        &cancelled,
        LANE_BYTES,
    )?;
    let Some(bytes) = bytes else {
        return Ok(PreparedFile { snapshot, payloads: None, parsed: None });
    };
    let codec = SliceCodec::for_path(&file.relative_path);
    let mut payloads = Vec::new();
    for slice in bytes.chunks(SLICE_BYTES) {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        payloads.push(Payload::prepare(archive, slice.to_vec(), codec)?);
    }
    let context = ParseContext {
        relative_path: file.relative_path.clone(),
        project_hint: file.project_hint.clone(),
        max_record_bytes: options.max_record_bytes,
    };
    let _permit = archive.jobs.enter_scan(stop)?;
    let parsed = scan_complete(&bytes, root.harness, &context, options, cancelled);
    Ok(PreparedFile { snapshot, payloads: Some(payloads), parsed })
}

pub(super) fn scan_complete(
    bytes: &[u8],
    harness: Harness,
    context: &ParseContext,
    options: &BackupOptions,
    cancelled: impl Fn() -> bool,
) -> Option<Box<projection::Scan>> {
    // A parser that needs projection writes takes the ordinary coordinator path.
    // Abandon the speculative report as soon as either sink has work to do.
    projection::scan(
        bytes,
        harness,
        context,
        options,
        options.max_decoded_bytes.min(LANE_BYTES),
        &mut |_, references| {
            if cancelled() || !references.is_empty() { Err(Error::Cancelled) } else { Ok(()) }
        },
        &mut |row| if cancelled() || row.outcome.unread() { Err(Error::Cancelled) } else { Ok(()) },
    )
    .ok()
    .filter(|s| s.report.complete && s.report.unknown_suffix.is_none())
    .map(Box::new)
}

struct Lane {
    work: SyncSender<usize>,
    result: Receiver<Option<PreparedFile>>,
}
pub(super) struct Lanes<'a> {
    files: &'a [PlannedFile],
    cancel: &'a CancelToken,
    workers: Vec<Lane>,
    stop: CancelToken,
}
impl Drop for Lanes<'_> {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
impl Lanes<'_> {
    pub fn start(&self, index: usize) -> Result<()> {
        if !self.workers.is_empty() && self.files.get(index).is_some_and(|f| f.fresh) {
            self.workers[index % 2].work.send(index).map_err(|_| Error::Cancelled)?;
        }
        Ok(())
    }
    pub fn take(&self, index: usize) -> Result<Option<PreparedFile>> {
        if self.workers.is_empty() || !self.files[index].fresh {
            return Ok(None);
        }
        loop {
            if self.cancel.check().is_err() {
                self.stop.cancel();
                return Err(Error::Cancelled);
            }
            match self.workers[index % 2].result.recv_timeout(Duration::from_millis(10)) {
                Ok(file) => return Ok(file),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err(Error::Cancelled),
            }
        }
    }
}

pub(super) fn with_lanes(
    archive: &Archive,
    root: &SourceRoot,
    files: &[PlannedFile],
    options: &BackupOptions,
    run: impl FnOnce(&Lanes<'_>) -> Result<()>,
) -> Result<()> {
    std::thread::scope(|scope| {
        let mut lanes =
            Lanes { files, cancel: &options.cancel, workers: Vec::new(), stop: CancelToken::new() };
        if std::thread::available_parallelism().is_ok_and(|cores| cores.get() >= 4)
            && matches!(root.harness, Harness::ClaudeCode | Harness::Codex)
            && files.iter().filter(|f| f.fresh).take(2).count() == 2
        {
            for _ in 0..2 {
                let (work, requests) = sync_channel::<usize>(1);
                let (results, result) = sync_channel(1);
                let stop = lanes.stop.clone();
                let worker = std::thread::Builder::new()
                    .name("capture-prepare".into())
                    .spawn_scoped(scope, move || {
                        for index in requests {
                            if stop.check().is_err() {
                                break;
                            }
                            let prepared =
                                prepare(archive, root, &files[index].artifact, options, &stop).ok();
                            if results.send(prepared).is_err() {
                                break;
                            }
                        }
                    });
                if worker.is_err() {
                    // No ordinal has been scheduled yet. The ordered path works without lookahead.
                    lanes.workers.clear();
                    break;
                }
                lanes.workers.push(Lane { work, result });
            }
            lanes.start(0)?;
            lanes.start(1)?;
        }
        run(&lanes)
    })
}
