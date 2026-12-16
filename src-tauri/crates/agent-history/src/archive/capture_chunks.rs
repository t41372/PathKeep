//! Responsibilities: prepare and attach bounded evidence slices and freeze a capture's manifest.
//! Not responsible for: verifying the sealed bytes, changing coverage or publishing a raw head.
use super::{
    Archive, RevisionInfo, SLICE_BYTES,
    revisions::{allocate, integrity, seal},
};
use crate::{Error, Result, read_model::Transport};
use sha2::{Digest, Sha256};
use vault_store::{Db, Priority, Session, params};

/// Four-MiB native slices share a transaction with their manifest rows.
pub(crate) const EVIDENCE_WRITE_BYTES: usize = 32 << 20;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SliceCodec {
    Native,
    Zstd,
}
impl SliceCodec {
    pub fn for_path(path: &str) -> Self {
        match Transport::from_path(path) {
            Transport::Zstd => Self::Native,
            Transport::Plain => Self::Zstd,
        }
    }
    fn encode(self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        match self {
            Self::Native => Ok(bytes),
            Self::Zstd => Ok(zstd::stream::encode_all(bytes.as_slice(), 3)?),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Zstd => "zstd",
        }
    }
}

/// On a deduplication hit keep the input until attachment, in case reclamation
/// removes the unreferenced chunk between the lookup and the writer transaction.
pub(crate) struct Payload {
    offset: Option<i64>,
    hash: String,
    length: i64,
    codec: SliceCodec,
    data: SliceData,
    replace: bool,
}
enum SliceData {
    Reuse(Vec<u8>),
    Encoded(Vec<u8>),
}

fn present(tx: &Session<'_>, hash: &str) -> vault_store::Result<bool> {
    tx.query_one("SELECT EXISTS(SELECT 1 FROM ah_chunks WHERE hash=?1)", [hash], |r| {
        Ok(r.get::<i64>(0)? != 0)
    })
}

/// Only a fresh, hash-matched source slice on a repair retry may replace data.
fn store_slice(
    tx: &Session<'_>,
    hash: &str,
    data: Vec<u8>,
    codec: SliceCodec,
    replace: bool,
) -> vault_store::Result<()> {
    let sql = if replace {
        "INSERT INTO ah_chunks(hash,data,codec) VALUES(?1,?2,?3) ON CONFLICT(hash) DO UPDATE SET data=excluded.data,codec=excluded.codec"
    } else {
        "INSERT INTO ah_chunks(hash,data,codec) VALUES(?1,?2,?3) ON CONFLICT(hash) DO NOTHING"
    };
    tx.execute(sql, params![hash, data, codec.name()])?;
    Ok(())
}

impl Payload {
    pub fn prepare(
        archive: &Archive,
        bytes: Vec<u8>,
        codec: SliceCodec,
        fresh: bool,
        stop: Option<&vault_store::CancelToken>,
    ) -> Result<Self> {
        if let Some(stop) = stop {
            stop.check()?;
        }
        let hash = hex::encode(Sha256::digest(&bytes));
        let length = bytes.len() as i64;
        let reuse = if !fresh && codec == SliceCodec::Zstd && bytes.len() >= 256 * 1024 {
            let key = hash.clone();
            archive.store.read(Db::AgentHistoryEvidence, move |tx| present(tx, &key))?
        } else {
            false
        };
        let data =
            if reuse { SliceData::Reuse(bytes) } else { SliceData::Encoded(codec.encode(bytes)?) };
        Ok(Self { offset: None, hash, length, codec, data, replace: false })
    }

    pub fn at_offset(mut self, offset: u64) -> Result<Self> {
        self.offset = Some(
            i64::try_from(offset).map_err(|_| Error::LimitExceeded("native byte offset".into()))?,
        );
        Ok(self)
    }

    pub fn encoded(&self) -> bool {
        matches!(self.data, SliceData::Encoded(_))
    }
    pub fn bytes(&self) -> usize {
        match &self.data {
            SliceData::Reuse(bytes) | SliceData::Encoded(bytes) => bytes.len(),
        }
    }

    pub(super) fn attach(
        self,
        tx: &Session<'_>,
        revision: i64,
        ordinal: i64,
    ) -> vault_store::Result<()> {
        if let SliceData::Encoded(bytes) = self.data {
            store_slice(tx, &self.hash, bytes, self.codec, self.replace)?;
        }
        let attached = tx.execute(
            "INSERT INTO ah_revision_chunks(revision_id,ordinal,chunk_hash,byte_len,byte_offset)
             SELECT id,next_ordinal,?3,?4,staged_byte_len FROM ah_revisions
             WHERE id=?1 AND state='staged' AND next_ordinal=?2 AND codec=?5 AND (?6 IS NULL OR staged_byte_len=?6)",
            params![revision, ordinal, self.hash, self.length, self.codec.name(), self.offset],
        )?;
        if attached != 1 {
            return Err(integrity("slice does not continue a staged revision"));
        }
        tx.execute(
            "UPDATE ah_revisions SET next_ordinal=next_ordinal+1,staged_byte_len=staged_byte_len+?2 WHERE id=?1",
            params![revision,self.length],
        )?;
        Ok(())
    }
}

#[derive(Clone)]
enum Stage {
    New { source: String, format: &'static str },
    Existing(i64),
}
enum Submission {
    Attached(i64, Option<RevisionInfo>),
    Reclaimed(Vec<Payload>, usize),
}

/// First and last batches also allocate and freeze the revision, respectively.
pub(crate) struct CaptureChunks {
    repair: Vec<String>,
    /// This lane created the previously absent foreign-key owner while spilling.
    pub(crate) reserved_source: bool,
    stage: Stage,
    codec: SliceCodec,
    next: i64,
    pending: Vec<Payload>,
    bytes: usize,
}

impl CaptureChunks {
    pub fn new(source: &str, format: &'static str, codec: SliceCodec) -> Self {
        Self {
            repair: vec![],
            reserved_source: false,
            stage: Stage::New { source: source.into(), format },
            codec,
            next: 0,
            pending: Vec::new(),
            bytes: 0,
        }
    }
    pub(crate) fn repairing(mut self, hashes: &[String]) -> Self {
        self.repair = hashes.to_vec();
        self
    }
    pub(crate) fn buffered(id: &str, codec: SliceCodec, pending: Vec<Payload>) -> Self {
        let bytes = pending.iter().map(Payload::bytes).sum();
        Self { pending, bytes, ..Self::new(id, "native", codec) }
    }
    pub(crate) fn staged_revision(&self) -> Option<i64> {
        match self.stage {
            Stage::Existing(id) => Some(id),
            Stage::New { .. } => None,
        }
    }
    pub(crate) fn pending_bytes(&self) -> usize {
        self.bytes
    }
    pub(crate) fn encoded_bytes(&self) -> Option<usize> {
        self.pending.iter().all(Payload::encoded).then_some(self.bytes)
    }
    pub(super) fn is_buffered(&self) -> bool {
        matches!(self.stage, Stage::New { .. }) && self.next == 0
    }
    /// A complete in-memory manifest needs no private staging rows. Every
    /// offset came from the independently hashed native stream.
    pub(super) fn insert_sealed(
        self,
        tx: &Session<'_>,
        digest: String,
        length: u64,
    ) -> vault_store::Result<RevisionInfo> {
        let Stage::New { source, format } = self.stage else {
            return Err(integrity("manifest already staged"));
        };
        let now = chrono::Utc::now().timestamp_millis();
        let id=tx.insert("INSERT INTO ah_revisions(source_id,digest,byte_len,captured_at,state,capture_format,codec,next_ordinal,staged_byte_len)
            VALUES(?1,?2,?3,?4,'sealing',?5,?6,?7,?3)",params![source.as_str(),digest.as_str(),length as i64,now,format,self.codec.name(),self.pending.len() as i64])?.ok_or_else(||integrity("missing captured revision"))?;
        let mut offset = 0i64;
        for (i, slice) in self.pending.into_iter().enumerate() {
            if slice.offset != Some(offset) || slice.codec != self.codec {
                return Err(integrity("native slice is out of order"));
            }
            let SliceData::Encoded(data) = slice.data else {
                return Err(integrity("native slice lacks its encoded bytes"));
            };
            store_slice(tx, &slice.hash, data, slice.codec, slice.replace)?;
            tx.execute("INSERT INTO ah_revision_chunks(revision_id,ordinal,chunk_hash,byte_len,byte_offset) VALUES(?1,?2,?3,?4,?5)",
                params![id,i as i64,slice.hash,slice.length,offset])?;
            offset += slice.length;
        }
        if offset as u64 != length {
            return Err(integrity("incomplete native manifest"));
        }
        Ok(RevisionInfo {
            id,
            source_id: source,
            digest,
            byte_len: length,
            captured_at: now,
            capture_format: format.into(),
            bytes_retained: true,
        })
    }
    pub(crate) fn seal_in(
        self,
        tx: &Session<'_>,
        digest: String,
        length: u64,
    ) -> vault_store::Result<RevisionInfo> {
        if self.is_buffered() && self.encoded_bytes().is_some() {
            return self.insert_sealed(tx, digest, length);
        }
        let revision = match self.stage {
            Stage::New { source, format } => allocate(tx, &source, format, self.codec)?,
            Stage::Existing(id) => id,
        };
        for (index, mut payload) in self.pending.into_iter().enumerate() {
            if let SliceData::Reuse(bytes) = &mut payload.data
                && !present(tx, &payload.hash)?
            {
                payload.data = SliceData::Encoded(
                    payload.codec.encode(std::mem::take(bytes)).map_err(crate::query::operation)?,
                );
            }
            payload.attach(tx, revision, self.next + index as i64)?;
        }
        seal(tx, revision, digest, length)
    }
    pub fn attach_prepared(&mut self, archive: &Archive, payload: Payload) -> Result<()> {
        let bytes = payload.bytes() + 256;
        if self.bytes + bytes > EVIDENCE_WRITE_BYTES {
            self.submit(archive, None)?;
        }
        self.bytes += bytes;
        self.pending.push(payload);
        Ok(())
    }
    pub fn push(&mut self, archive: &Archive, bytes: Vec<u8>, offset: u64) -> Result<()> {
        let mut payload =
            Payload::prepare(archive, bytes, self.codec, !self.repair.is_empty(), None)?
                .at_offset(offset)?;
        payload.replace = self.repair.contains(&payload.hash);
        self.attach_prepared(archive, payload)
    }
    pub fn abandon(self, archive: &Archive) -> Result<()> {
        if let Stage::Existing(id) = self.stage {
            archive.abandon_revision(id)?;
        }
        Ok(())
    }
    pub fn seal(mut self, archive: &Archive, digest: String, length: u64) -> Result<RevisionInfo> {
        Ok(self.submit(archive, Some((digest, length)))?.expect("seal requested"))
    }
    fn submit(
        &mut self,
        archive: &Archive,
        finish: Option<(String, u64)>,
    ) -> Result<Option<RevisionInfo>> {
        loop {
            let payloads = std::mem::take(&mut self.pending);
            let count = payloads.len() as i64;
            let (stage, codec, first, finish) =
                (self.stage.clone(), self.codec, self.next, finish.clone());
            let result =
                archive.store.write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
                    // Recheck before allocating or attaching anything in this transaction.
                    for (index, payload) in payloads.iter().enumerate() {
                        if matches!(payload.data, SliceData::Reuse(_))
                            && !present(tx, &payload.hash)?
                        {
                            return Ok(Submission::Reclaimed(payloads, index));
                        }
                    }
                    let revision = match stage {
                        Stage::Existing(id) => id,
                        Stage::New { source, format } => allocate(tx, &source, format, codec)?,
                    };
                    for (offset, payload) in payloads.into_iter().enumerate() {
                        payload.attach(tx, revision, first + offset as i64)?;
                    }
                    let info =
                        finish.map(|(digest, len)| seal(tx, revision, digest, len)).transpose()?;
                    Ok(Submission::Attached(revision, info))
                })?;
            match result {
                Submission::Attached(id, info) => {
                    self.bytes = 0;
                    self.stage = Stage::Existing(id);
                    self.next += count;
                    return Ok(info);
                }
                Submission::Reclaimed(mut batch, i) => {
                    let payload = &mut batch[i];
                    if let SliceData::Reuse(raw) = &mut payload.data {
                        payload.data =
                            SliceData::Encoded(payload.codec.encode(std::mem::take(raw))?);
                    }
                    self.pending = batch;
                }
            }
        }
    }
}

impl Archive {
    /// Low-level producers own the revision and ordinal. Their slices use the
    /// same deduplication, transaction and ordering checks as directory capture.
    pub fn append_chunk(&self, revision: i64, ordinal: u64, bytes: Vec<u8>) -> Result<()> {
        if bytes.is_empty() || bytes.len() > SLICE_BYTES || ordinal > i64::MAX as u64 {
            return Err(Error::InvalidInput("slice size or ordinal is outside its bounds".into()));
        }
        let name = self.store.read(Db::AgentHistoryEvidence, move |tx| {
            tx.query_one("SELECT codec FROM ah_revisions WHERE id=?1", [revision], |r| {
                Ok(r.get::<String>(0)?)
            })
        })?;
        let codec = match name.as_str() {
            "native" => SliceCodec::Native,
            "zstd" => SliceCodec::Zstd,
            _ => return Err(Error::Integrity("unknown revision slice codec".into())),
        };
        let payload = Payload::prepare(self, bytes, codec, false, None)?;
        let mut chunks = CaptureChunks {
            repair: vec![],
            reserved_source: false,
            stage: Stage::Existing(revision),
            codec,
            next: ordinal as i64,
            pending: vec![payload],
            bytes: 0,
        };
        chunks.submit(self, None)?;
        Ok(())
    }
}

#[cfg(test)]
mod verification_tests;
