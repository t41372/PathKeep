//! Responsibilities: prepare bounded native and retained inputs ahead of ordered capture.
//! Large native inputs can stage private slices here. Admission, progress and visible heads belong to the producer.
use super::{BackupOptions, files, projection};
use crate::{
    Archive, Artifact, Error, Harness, Result, SourceRoot,
    archive::{CaptureChunks, Payload, SLICE_BYTES, SliceCodec},
};

use super::lanes::{OutputBudget, Queued};
use vault_store::CancelToken;

/// Inventory can nominate a transcript missing from the published source list.
/// A reference may still introduce its raw head before the ordered turn.
pub(super) struct PlannedFile {
    pub artifact: Artifact,
    pub id: Option<String>,
    pub work: Work,
    pub prior_facts: Option<String>,
}

pub(super) enum Work {
    Skip,
    Native(Option<(i64, u64)>),
    Retained(i64),
    RawRetained(i64),
    Refresh { revision: i64, conversation: String, report: Box<crate::ParseReport> },
}
impl Work {
    pub fn retained(&self) -> bool {
        matches!(self, Self::Retained(_) | Self::RawRetained(_) | Self::Refresh { .. })
    }
}

pub(super) enum Prepared {
    Damaged(Vec<String>),
    Published(Box<super::writer::Captured>, crate::archive::MemberReceipt),
    Committed(Box<super::writer::Captured>),
    Native(Box<PreparedFile>),
    Retained { revision: i64, bytes: Option<Vec<u8>>, parsed: Option<Box<projection::Scan>> },
}

/// Only a grant-bound copy matching this inspection can use these derived values.
pub(super) struct PreparedFile {
    pub prefix: Option<(i64, String)>,
    pub launch_call: Option<Option<String>>,
    pub snapshot: files::FileSnapshot,
    pub payloads: Option<PreparedSlices>,
    pub parsed: Option<Box<projection::Scan>>,
}

pub(super) enum PreparedSlices {
    Buffered(Queued<Payload>),
    Staged(CaptureChunks),
}
impl PreparedSlices {
    pub fn into_chunks(self, id: &str, codec: SliceCodec) -> CaptureChunks {
        match self {
            Self::Staged(chunks) => chunks,
            Self::Buffered(parts) => CaptureChunks::buffered(id, codec, parts.items),
        }
    }
}
const LANE_BYTES: u64 = super::WRITE_BYTES as u64;

pub(super) type Stages = std::sync::Mutex<Vec<crate::archive::LaneStage>>;

pub(super) fn prepare(
    stages: &Stages,
    archive: &Archive,
    root: &SourceRoot,
    planned: &PlannedFile,
    options: &BackupOptions,
    stop: &CancelToken,
    previous: Option<(i64, u64)>,
    budget: &OutputBudget,
) -> Result<PreparedFile> {
    let id = planned.id.as_deref().expect("planned native source");
    let file = &planned.artifact;
    let cancelled = || options.cancel.check().is_err() || stop.check().is_err();
    let (snapshot, (parsed, payloads, launch_call, prefix)) = archive.source_files.inspect_stream(
        &file.path,
        &root.root,
        options.directory(&root.root)?,
        |input, len| {
            use sha2::Digest;
            let _workspace = budget.stream_workspace(len, options.max_record_bytes)?;
            let codec = SliceCodec::for_path(&file.relative_path);
            let mut stream = NativeStream {
                archive,
                input,
                cancelled: &cancelled,
                stop,
                codec,
                digest: sha2::Sha256::new(),
                failure: None,
                fresh: previous.is_none(),
                prefix: previous
                    .filter(|(_, n)| *n < len)
                    .map(|(id, n)| (id, n, sha2::Sha256::new())),
                buffer: Vec::with_capacity(len.min(SLICE_BYTES as u64) as usize),
                payloads: PreparedSlices::Buffered(Queued::new(budget)),
                buffered: 0,
                offset: 0,
                launch_call: None,
                budget,
                root,
                stages,
                slot: None,
                file,
                id,
            };
            let mut proof_digest = None;
            let mut replay = |visit: &mut crate::read_model::RecordVisitor<'_>| {
                let (snapshot, complete) = archive.source_files.inspect_stream(
                    &file.path,
                    &root.root,
                    options.directory(&root.root)?,
                    |reader, _| {
                        let mut hash = sha2::Sha256::new();
                        let mut input =
                            HashReader { reader, hash: &mut hash, cancelled: &cancelled };
                        let complete = projection::replay_source(
                            &mut input,
                            &parse_context(file, options),
                            options,
                            visit,
                        )?;
                        std::io::copy(&mut input, &mut std::io::sink())?;
                        Ok((hex::encode(hash.finalize()), complete))
                    },
                )?;
                if proof_digest.as_ref().is_some_and(|prior| prior != &snapshot.digest) {
                    return Err(Error::SourceChanged("Codex input changed between reads".into()));
                }
                proof_digest = Some(snapshot.digest);
                Ok(complete)
            };
            let parsed = if file.kind == crate::ArtifactKind::Transcript && file.current {
                optional_scan(projection::scan_pages(
                    archive,
                    root,
                    file,
                    id,
                    (&mut stream, &mut replay),
                    options,
                    budget,
                    &cancelled,
                ))
            } else {
                Ok(None)
            };
            if let Some(error) = stream.failure.take() {
                return Err(error);
            }
            let parsed = parsed?;
            let drained = std::io::copy(&mut stream, &mut std::io::sink());
            if let Some(error) = stream.failure.take() {
                return Err(error);
            }
            drained?;
            stream.flush_slice()?;
            let digest = hex::encode(stream.digest.finalize());
            if proof_digest.is_some_and(|proof| proof != digest) {
                return Err(Error::SourceChanged("Codex input changed between reads".into()));
            }
            let prefix = stream.prefix.map(|(id, _, hash)| (id, hex::encode(hash.finalize())));
            Ok((digest, (parsed, stream.payloads, stream.launch_call, prefix)))
        },
    )?;
    // inspect_stream bound these bytes to the open handle. Admission rechecks
    // the grant and facts, or performs copy_bound if no stable witness exists.
    Ok(PreparedFile { prefix, launch_call, snapshot, payloads: Some(payloads), parsed })
}

struct NativeStream<'a> {
    archive: &'a Archive,
    input: &'a mut dyn std::io::Read,
    cancelled: &'a dyn Fn() -> bool,
    stop: &'a CancelToken,
    codec: SliceCodec,
    digest: sha2::Sha256,
    failure: Option<Error>,
    fresh: bool,
    prefix: Option<(i64, u64, sha2::Sha256)>,
    buffer: Vec<u8>,
    payloads: PreparedSlices,
    buffered: usize,
    offset: u64,
    launch_call: Option<Option<String>>,
    budget: &'a OutputBudget,
    root: &'a SourceRoot,
    stages: &'a Stages,
    slot: Option<usize>,
    file: &'a Artifact,
    id: &'a str,
}
impl NativeStream<'_> {
    fn flush_slice(&mut self) -> Result<()> {
        if !self.buffer.is_empty() {
            if self.root.harness == Harness::ClaudeCode
                && self.offset == 0
                && self.buffer.len() < SLICE_BYTES
            {
                self.launch_call =
                    crate::adapters::claude::launch_call(&self.file.relative_path, &self.buffer);
            }
            let plain = std::mem::take(&mut self.buffer);
            let length = plain.len() as u64;
            let slice =
                Payload::prepare(self.archive, plain, self.codec, self.fresh, Some(self.stop))?;
            let slice = slice.at_offset(self.offset)?;
            self.offset += length;
            let bytes = slice.bytes();
            if matches!(self.payloads, PreparedSlices::Buffered(_)) {
                self.buffered += bytes;
                if self.buffered > crate::archive::EVIDENCE_WRITE_BYTES {
                    self.budget.wait_for_turn()?;
                    let reserved =
                        self.archive.reserve_staging_source(self.id, self.root, self.file)?;
                    let slot = {
                        let mut stages = self.stages.lock().expect("lane staging");
                        let index = stages.len();
                        stages.push(crate::archive::LaneStage {
                            source: self.id.to_owned(),
                            reserved,
                            revision: None,
                        });
                        index
                    };
                    self.slot = Some(slot);
                    let mut chunks = CaptureChunks::new(self.id, "native", self.codec);
                    chunks.reserved_source = reserved;
                    if let PreparedSlices::Buffered(parts) = &mut self.payloads {
                        for part in parts.items.drain(..) {
                            chunks.attach_prepared(self.archive, part)?;
                            self.stages.lock().expect("lane staging")[slot].revision =
                                chunks.staged_revision();
                        }
                    }
                    self.payloads = PreparedSlices::Staged(chunks);
                }
            }
            match &mut self.payloads {
                PreparedSlices::Buffered(parts) => parts.push(slice, bytes)?,
                PreparedSlices::Staged(chunks) => {
                    chunks.attach_prepared(self.archive, slice)?;
                    self.stages.lock().expect("lane staging")[self.slot.expect("staged source")]
                        .revision = chunks.staged_revision();
                }
            }
        }
        Ok(())
    }
}
impl std::io::Read for NativeStream<'_> {
    fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
        use sha2::Digest;
        if self.failure.is_some() {
            return Err(std::io::Error::other("capture slice failed"));
        }
        if (self.cancelled)() {
            return Err(std::io::Error::other(Error::Cancelled));
        }
        let wanted = output.len().min(SLICE_BYTES - self.buffer.len());
        let n = self.input.read(&mut output[..wanted])?;
        self.digest.update(&output[..n]);
        if let Some((_, remaining, hash)) = &mut self.prefix {
            let take = (*remaining).min(n as u64);
            hash.update(&output[..take as usize]);
            *remaining -= take;
        }
        self.buffer.extend_from_slice(&output[..n]);
        if self.buffer.len() == SLICE_BYTES {
            if let Err(error) = self.flush_slice() {
                self.failure = Some(error);
                return Err(std::io::Error::other("capture slice failed"));
            }
        }
        Ok(n)
    }
}

// Native syntax, unsupported relations and resource limits use the ordinary parser.
// Store errors and damaged evidence must reach the caller.
fn optional_scan(result: Result<Box<projection::Scan>>) -> Result<Option<Box<projection::Scan>>> {
    match result {
        Ok(scan) => Ok(Some(scan)),
        Err(error) if super::reparse::native_limitation(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

pub(super) fn retained(
    archive: &Archive,
    revision: i64,
    root: &SourceRoot,
    file: &Artifact,
    options: &BackupOptions,
    stop: &CancelToken,
    id: &str,
    budget: &OutputBudget,
) -> Result<Option<Prepared>> {
    use std::io::Read;
    let info = archive.revision(revision)?;
    if info.source_id != id {
        return Err(Error::Integrity("retained revision belongs to another source".into()));
    }
    if info.byte_len <= LANE_BYTES {
        budget.charge(info.byte_len as usize)?;
    }
    let budget = &budget.decoding();
    let _permit = archive.jobs.enter_scan(stop)?;
    let mut reader = archive.raw_reader(revision)?;
    if info.byte_len > LANE_BYTES {
        let parsed = optional_scan(projection::scan_pages(
            archive,
            root,
            file,
            id,
            (&mut reader, &mut |visit| {
                projection::replay_source(
                    archive.raw_reader(revision)?,
                    &parse_context(file, options),
                    options,
                    visit,
                )
            }),
            options,
            budget,
            &|| stop.check().is_err() || options.cancel.check().is_err(),
        ))?;
        return Ok(Some(Prepared::Retained { revision, bytes: None, parsed }));
    }
    let mut bytes = Vec::with_capacity(info.byte_len as usize);
    let mut block = [0; 64 * 1024];
    loop {
        stop.check()?;
        options.cancel.check()?;
        let n = reader.read(&mut block)?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&block[..n]);
    }
    let parsed = optional_scan(projection::scan_pages(
        archive,
        root,
        file,
        id,
        (bytes.as_slice(), &mut |visit| {
            projection::replay_source(
                bytes.as_slice(),
                &parse_context(file, options),
                options,
                visit,
            )
        }),
        options,
        budget,
        &|| stop.check().is_err() || options.cancel.check().is_err(),
    ))?;
    Ok(Some(Prepared::Retained { revision, bytes: Some(bytes), parsed }))
}

pub(super) fn with_lanes(
    archive: &Archive,
    root: &SourceRoot,
    roots: &[SourceRoot],
    files: &[PlannedFile],
    options: &BackupOptions,
    run: impl FnOnce(&super::lanes::Lanes<'_, Prepared>) -> Result<()>,
) -> (Result<()>, Result<()>) {
    let active: Vec<_> = files.iter().map(|f| !matches!(f.work, Work::Skip)).collect();
    let stages = Stages::default();
    let result = super::lanes::ordered(
        &active,
        &options.cancel,
        |index, stop, budget| {
            let file = &files[index];
            let Some(source) = file.id.as_deref() else { return Ok(None) };
            let mut prepared = match file.work {
                Work::Skip => Ok(None),
                Work::Native(previous) => {
                    match prepare(&stages, archive, root, file, options, stop, previous, budget) {
                        Ok(file) => Ok(Some(Prepared::Native(Box::new(file)))),
                        Err(Error::SourceChanged(_) | Error::InvalidInput(_) | Error::Io(_)) => {
                            Ok(None)
                        }
                        Err(error) => Err(error),
                    }
                }
                Work::Refresh { revision, ref report, .. } => Ok(Some(Prepared::Retained {
                    revision,
                    bytes: None,
                    parsed: Some(Box::new(projection::Scan::from_report(*report.clone()))),
                })),
                Work::RawRetained(revision) => {
                    Ok(Some(Prepared::Retained { revision, bytes: None, parsed: None }))
                }
                Work::Retained(id) => {
                    retained(archive, id, root, &file.artifact, options, stop, source, budget)
                }
            }?;
            let scan = match &mut prepared {
                Some(Prepared::Native(file)) => file.parsed.as_deref_mut(),
                Some(Prepared::Retained { parsed, .. }) => parsed.as_deref_mut(),
                _ => None,
            };
            if let Some(scan) = scan
                && matches!(root.harness, Harness::Codex | Harness::ClaudeCode)
                && scan.report.references.iter().any(|r| r.kind != "lineage")
            {
                scan.references = super::batch_references::prepare(
                    &stages,
                    archive,
                    root,
                    roots,
                    &scan.report.references,
                    options,
                    budget,
                    stop,
                )?;
                super::batch_references::reduce(scan, root, source, options, budget)?;
            }
            Ok(prepared)
        },
        run,
    );
    (result, archive.discard_lane_stages(stages.into_inner().expect("lane staging")))
}

fn parse_context(file: &Artifact, options: &BackupOptions) -> crate::ParseContext {
    crate::ParseContext {
        relative_path: file.relative_path.clone(),
        project_hint: file.project_hint.clone(),
        max_record_bytes: options.max_record_bytes,
    }
}
struct HashReader<'a> {
    reader: &'a mut dyn std::io::Read,
    hash: &'a mut sha2::Sha256,
    cancelled: &'a dyn Fn() -> bool,
}
impl std::io::Read for HashReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        use sha2::Digest;
        if (self.cancelled)() {
            return Err(std::io::Error::other(Error::Cancelled));
        }
        let n = self.reader.read(buf)?;
        self.hash.update(&buf[..n]);
        Ok(n)
    }
}
