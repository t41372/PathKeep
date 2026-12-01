//! Responsibilities: turn a validated source stream into bounded encrypted chunks.
//! Not responsible for: native parsing, source selection, search or error presentation.
use super::{BackupOptions, check_cancel, files};
use crate::{Archive, Artifact, ArtifactKind, Diagnostic, Error, Result, SourceRoot};
use sha2::{Digest, Sha256};
use std::io::{self, Write};

use crate::adapters::state::{StateFormat, StateLines};
use crate::archive::{
    CaptureChunks, Payload, RevisionInfo, SLICE_BYTES as CHUNK_BYTES, SliceCodec,
};
const SOURCE_ATTEMPTS: usize = 3;

/// Source failure preserves earlier versions; destination failure aborts the run.
pub(super) enum CaptureFailure {
    Source(Error),
    Destination(Error),
}

pub(super) struct Captured {
    pub revision_id: i64,
    pub byte_len: u64,
    pub unchanged: bool,
    verified: Option<Vec<u8>>,
    pub parsed: Option<Box<super::projection::Scan>>,
    pub complete: bool,
    pub diagnostics: Vec<Diagnostic>,
}

impl Captured {
    pub fn input(&self) -> crate::archive::RevisionInput<'_> {
        crate::archive::RevisionInput { id: self.revision_id, verified: self.verified.as_deref() }
    }
}
const VERIFIED_LIMIT: u64 = 16 * 1024 * 1024;

pub(super) enum Input {
    Reference,
    Discovered(Option<super::preparation::PreparedFile>),
}

pub(super) fn capture(
    archive: &Archive,
    source_id: &str,
    source: &SourceRoot,
    artifact: &Artifact,
    options: &BackupOptions,
    run: i64,
    input: Input,
) -> std::result::Result<Captured, CaptureFailure> {
    use CaptureFailure::Source;
    check_cancel(options).map_err(Source)?;
    let (candidate, retain_for_parser, ahead) = match input {
        Input::Reference => (None, false, None),
        Input::Discovered(prepared) => (
            StateFormat::candidate(source, artifact),
            artifact.kind == ArtifactKind::Transcript,
            prepared,
        ),
    };
    if artifact.kind == ArtifactKind::Sqlite
        || crate::adapters::adapter(source.harness)
            .sqlite_transcript(&artifact.relative_path)
            .is_some()
    {
        return capture_database(archive, source_id, source, artifact, options, run, candidate);
    }
    let file = NativeCapture {
        archive,
        source_id,
        source,
        artifact,
        options,
        run,
        candidate,
        retain_for_parser,
        codec: SliceCodec::for_path(&artifact.relative_path),
    };
    if let Some(prepared) = ahead
        && let Some(captured) = file.try_prepared(prepared)?
    {
        return Ok(captured);
    }
    for _ in 1..SOURCE_ATTEMPTS {
        match file.inspect_and_capture() {
            Err(Source(Error::SourceChanged(_))) => continue,
            result => return result,
        }
    }
    file.inspect_and_capture()
}

struct NativeCapture<'a> {
    archive: &'a Archive,
    source_id: &'a str,
    source: &'a SourceRoot,
    artifact: &'a Artifact,
    options: &'a BackupOptions,
    run: i64,
    candidate: Option<StateFormat>,
    retain_for_parser: bool,
    codec: SliceCodec,
}

type CaptureResult<T> = std::result::Result<T, CaptureFailure>;

impl NativeCapture<'_> {
    fn try_prepared(
        &self,
        prepared: super::preparation::PreparedFile,
    ) -> CaptureResult<Option<Captured>> {
        use CaptureFailure::{Destination, Source};
        // A reference may have introduced a raw head after the inventory.
        if self.archive.latest_revision(self.source_id).map_err(Destination)?.is_some() {
            return Ok(None);
        }
        match self.copy_and_commit(prepared.snapshot, prepared.payloads, prepared.parsed) {
            Ok(captured) => Ok(Some(captured)),
            Err(Source(Error::SourceChanged(_))) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn inspect_and_capture(&self) -> CaptureResult<Captured> {
        use CaptureFailure::{Destination, Source};
        let inspected = self
            .archive
            .source_files
            .inspect_bound(
                &self.artifact.path,
                &self.source.root,
                self.options.directory(&self.source.root).map_err(Source)?,
                &|| self.options.cancel.check().is_err(),
            )
            .map_err(Source)?;
        if let Some(previous) = self.archive.latest_revision(self.source_id).map_err(Destination)?
            && previous.digest == inspected.digest
            && previous.byte_len == inspected.byte_len
            && previous.capture_format == "native"
        {
            self.archive
                .unchanged_file(self.run, self.source_id, previous.id, previous.byte_len)
                .map_err(Destination)?;
            return Ok(Captured {
                revision_id: previous.id,
                byte_len: previous.byte_len,
                unchanged: true,
                verified: None,
                parsed: None,
                complete: true,
                diagnostics: Vec::new(),
            });
        }
        self.copy_and_commit(inspected, None, None)
    }

    fn copy_and_commit(
        &self,
        inspected: files::FileSnapshot,
        payloads: Option<Vec<Payload>>,
        parsed: Option<Box<super::projection::Scan>>,
    ) -> CaptureResult<Captured> {
        use CaptureFailure::{Destination, Source};
        self.archive.set_coverage(self.source_id, false).map_err(Destination)?;
        let copy = |out: &mut dyn Write| {
            self.archive.source_files.copy_bound(
                &self.artifact.path,
                &self.source.root,
                &inspected,
                out,
                self.options.directory(&self.source.root)?,
                &|| self.options.cancel.check().is_err(),
            )
        };
        let (sealed, proof) = if let Some(payloads) = payloads {
            // Only the ordered, grant-bound pass can accept the lane's bytes.
            copy(&mut io::sink()).map_err(Source)?;
            check_cancel(self.options).map_err(Source)?;
            let chunks = CaptureChunks::prepared(self.source_id, self.codec, payloads);
            (
                chunks
                    .seal(self.archive, inspected.digest, inspected.byte_len)
                    .map_err(Destination)?,
                None,
            )
        } else {
            let mut writer = ChunkWriter::new(
                self.archive,
                CaptureChunks::new(self.source_id, "native", self.codec),
            );
            writer.state_lines = StateLines::new(self.candidate, self.options.max_record_bytes);
            let copied = copy(&mut writer);
            if let Some(error) = writer.destination_error.take() {
                return Err(Destination(error));
            }
            if let Err(error) = copied {
                writer.chunks.abandon(self.archive).map_err(Destination)?;
                return Err(Source(error));
            }
            check_cancel(self.options).map_err(Source)?;
            let proof = writer.state_lines.proof();
            (writer.finish(inspected.digest).map_err(Destination)?, proof)
        };
        let byte_len = sealed.byte_len;
        let staged_id = sealed.id;
        let mut verified = (self.retain_for_parser && byte_len <= VERIFIED_LIMIT)
            .then(|| Vec::with_capacity(byte_len as usize));
        let outcome = self
            .archive
            .verify_and_commit(
                sealed,
                proof,
                true,
                Some((self.run, &self.options.cancel)),
                verified.as_mut(),
            )
            .map_err(Destination)?;
        Ok(Captured {
            revision_id: outcome.revision_id,
            byte_len,
            unchanged: outcome.unchanged,
            parsed: parsed.filter(|_| outcome.revision_id == staged_id),
            verified: verified.filter(|_| outcome.revision_id == staged_id),
            complete: true,
            diagnostics: Vec::new(),
        })
    }
}

fn capture_database(
    archive: &Archive,
    source_id: &str,
    source: &SourceRoot,
    artifact: &Artifact,
    options: &BackupOptions,
    run: i64,
    candidate: Option<StateFormat>,
) -> std::result::Result<Captured, CaptureFailure> {
    use CaptureFailure::{Destination, Source};
    options.validate_root(&source.root).map_err(Source)?;
    let path = files::ensure_source_path(&artifact.path, &source.root).map_err(Source)?;
    archive.set_coverage(source_id, false).map_err(Destination)?;
    let mut writer = ChunkWriter::new(
        archive,
        CaptureChunks::new(source_id, crate::sqlite::SQLITE_EVIDENCE_FORMAT, SliceCodec::Zstd),
    );
    let mut proof = None;
    let mut logical = LogicalDigest { sink: &mut writer, hash: Sha256::new() };
    let result = crate::sqlite::capture_inspected(
        &path,
        &mut logical,
        &|| options.cancel.check().is_err(),
        &Default::default(),
        |db| proof = candidate.filter(|format| format.recognizes_database(db)),
    );
    let digest = hex::encode(logical.hash.finalize());
    if let Some(error) = writer.destination_error.take() {
        return Err(Destination(error));
    }
    let report = match result {
        Ok(report) => report,
        Err(error) => {
            writer.chunks.abandon(archive).map_err(Destination)?;
            return Err(Source(error));
        }
    };
    check_cancel(options).map_err(Source)?;
    let sealed = writer.finish(digest).map_err(Destination)?;
    let byte_len = sealed.byte_len;
    let outcome = archive
        .verify_and_commit(sealed, proof, report.complete, Some((run, &options.cancel)), None)
        .map_err(Destination)?;
    Ok(Captured {
        revision_id: outcome.revision_id,
        byte_len,
        unchanged: outcome.unchanged,
        verified: None,
        parsed: None,
        complete: report.complete,
        diagnostics: report.diagnostics,
    })
}

struct ChunkWriter<'a> {
    archive: &'a Archive,
    chunks: CaptureChunks,
    bytes: u64,
    pending: Vec<u8>,
    state_lines: StateLines,
    destination_error: Option<Error>,
}

impl<'a> ChunkWriter<'a> {
    fn new(archive: &'a Archive, chunks: CaptureChunks) -> Self {
        Self {
            archive,
            chunks,
            bytes: 0,
            state_lines: StateLines::default(),
            pending: Vec::with_capacity(CHUNK_BYTES),
            destination_error: None,
        }
    }

    fn persist(&mut self) -> io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let bytes = std::mem::replace(&mut self.pending, Vec::with_capacity(CHUNK_BYTES));
        if let Err(error) = self.chunks.push(self.archive, bytes) {
            self.destination_error = Some(error);
            return Err(io::Error::other("archive chunk persistence failed"));
        }
        Ok(())
    }

    fn finish(mut self, digest: String) -> Result<RevisionInfo> {
        let flushed = self.flush();
        if let Some(error) = self.destination_error.take() {
            return Err(error);
        }
        flushed?;
        self.chunks.seal(self.archive, digest, self.bytes)
    }
}

impl Write for ChunkWriter<'_> {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        if self.destination_error.is_some() {
            return Err(io::Error::other("archive chunk persistence previously failed"));
        }
        self.state_lines.observe(input);
        let mut remaining = input;
        while !remaining.is_empty() {
            let take = remaining.len().min(CHUNK_BYTES - self.pending.len());
            let bytes = &remaining[..take];
            self.pending.extend_from_slice(bytes);
            self.bytes = self.bytes.saturating_add(take as u64);
            remaining = &remaining[take..];
            if self.pending.len() == CHUNK_BYTES {
                self.persist()?;
            }
        }
        Ok(input.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.persist()
    }
}

// A SQLite logical snapshot has no inspected native digest. Hash its serialized
// bytes once, while ordinary files reuse the digest checked by copy_bound.
struct LogicalDigest<'a> {
    sink: &'a mut dyn Write,
    hash: Sha256,
}
impl Write for LogicalDigest<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.sink.write(bytes)?;
        self.hash.update(&bytes[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.sink.flush()
    }
}
