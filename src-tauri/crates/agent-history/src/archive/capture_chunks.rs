//! Responsibilities: prepare and attach bounded evidence slices and freeze a capture's manifest.
//! Not responsible for: verifying the sealed bytes, changing coverage or publishing a raw head.
use super::{
    Archive, RevisionInfo, SLICE_BYTES,
    revisions::{allocate, integrity, seal},
};
use crate::{Error, Result, read_model::Transport};
use sha2::{Digest, Sha256};
use vault_store::{Db, Priority, Session, params};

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
    hash: String,
    length: i64,
    codec: SliceCodec,
    data: SliceData,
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

impl Payload {
    pub fn prepare(archive: &Archive, bytes: Vec<u8>, codec: SliceCodec) -> Result<Self> {
        let hash = hex::encode(Sha256::digest(&bytes));
        let length = bytes.len() as i64;
        let reuse = if codec == SliceCodec::Zstd && bytes.len() >= 256 * 1024 {
            let key = hash.clone();
            archive.store.read(Db::AgentHistoryEvidence, move |tx| present(tx, &key))?
        } else {
            false
        };
        let data =
            if reuse { SliceData::Reuse(bytes) } else { SliceData::Encoded(codec.encode(bytes)?) };
        Ok(Self { hash, length, codec, data })
    }

    fn attach(self, tx: &Session<'_>, revision: i64, ordinal: i64) -> vault_store::Result<()> {
        if let SliceData::Encoded(bytes) = self.data {
            tx.execute(
                "INSERT INTO ah_chunks(hash,data,codec) VALUES(?1,?2,?3) ON CONFLICT(hash) DO NOTHING",
                params![self.hash.as_str(), bytes, self.codec.name()],
            )?;
        }
        let attached = tx.execute(
            "INSERT INTO ah_revision_chunks(revision_id,ordinal,chunk_hash,byte_len,byte_offset)
             SELECT id,next_ordinal,?3,?4,staged_byte_len FROM ah_revisions
             WHERE id=?1 AND state='staged' AND next_ordinal=?2 AND codec=?5",
            params![revision, ordinal, self.hash, self.length, self.codec.name()],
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
    stage: Stage,
    codec: SliceCodec,
    next: i64,
    pending: Vec<Payload>,
}

impl CaptureChunks {
    pub fn new(source: &str, format: &'static str, codec: SliceCodec) -> Self {
        Self {
            stage: Stage::New { source: source.into(), format },
            codec,
            next: 0,
            pending: Vec::new(),
        }
    }
    pub fn prepared(source: &str, codec: SliceCodec, payloads: Vec<Payload>) -> Self {
        Self { pending: payloads, ..Self::new(source, "native", codec) }
    }
    pub fn push(&mut self, archive: &Archive, bytes: Vec<u8>) -> Result<()> {
        if self.pending.len() == 2 {
            self.submit(archive, None)?;
        }
        self.pending.push(Payload::prepare(archive, bytes, self.codec)?);
        Ok(())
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
        let payload = Payload::prepare(self, bytes, codec)?;
        let mut chunks = CaptureChunks {
            stage: Stage::Existing(revision),
            codec,
            next: ordinal as i64,
            pending: vec![payload],
        };
        chunks.submit(self, None)?;
        Ok(())
    }
}
