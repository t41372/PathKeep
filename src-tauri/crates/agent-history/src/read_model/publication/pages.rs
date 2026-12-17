//! Independently authenticated, length-delimited binary records in rank order.
//! Pages never interpret a native payload. Large metadata entries can span several bounded blobs.
use super::*;
use crate::Archive;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use std::io::Read;
use vault_store::{OptionalRow, Priority, params};

pub(super) const META_BYTES: usize = 64 * 1024;
pub(super) const TEXT_BYTES: usize = 256 * 1024;
const MAX_LOGICAL_PAGE: usize = 192 * 1024 * 1024;

/// A build owns its private encoded pages until a dependent read or a bounded flush.
#[derive(Clone, Default)]
pub(super) struct PageBatch(std::rc::Rc<std::cell::RefCell<PendingPages>>);

#[derive(Default)]
struct PendingPages {
    saved: Option<crate::capture::lanes::Queued<Vec<EncodedPiece>>>,
    bytes: usize,
    pages: Vec<EncodedPiece>,
}
pub(super) struct EncodedPiece {
    family: i64,
    first: i64,
    part: i64,
    len: i64,
    hash: Vec<u8>,
    data: Vec<u8>,
}

impl EncodedPiece {
    pub fn bytes(&self) -> usize {
        self.data.len() + self.hash.len() + std::mem::size_of::<Self>() + 32
    }
    pub fn is_display(&self) -> bool {
        self.family == AUTHORED
    }
}

impl PageBatch {
    pub fn for_capture(budget: &crate::capture::lanes::OutputBudget) -> Self {
        let batch = Self::default();
        batch.0.borrow_mut().saved = Some(crate::capture::lanes::Queued::new(budget));
        batch
    }
    pub fn saved(&self) -> Option<crate::capture::lanes::Queued<Vec<EncodedPiece>>> {
        self.0.borrow_mut().saved.take()
    }
    pub fn captures(&self) -> bool {
        self.0.borrow().saved.is_some()
    }
    pub fn buffer(&self, family: i64, limit: usize) -> Buffer {
        Buffer { batch: Some(self.clone()), ..Buffer::new(family, limit) }
    }
    fn append(&self, a: &Archive, owner: &str, piece: EncodedPiece) -> Result<()> {
        let charge = piece.bytes();
        let mut pending = self.0.borrow_mut();
        if let Some(saved) = &pending.saved {
            saved.budget.charge(charge)?;
        }
        if pending.bytes + charge > 512 * 1024 || pending.pages.len() >= 32 {
            if pending.saved.is_some() {
                let rows = std::mem::take(&mut pending.pages);
                pending.bytes = 0;
                pending.saved.as_mut().expect("capture pages").items.push(rows);
            } else {
                drop(pending);
                self.flush(a, owner)?;
                pending = self.0.borrow_mut();
            }
        }
        pending.bytes += charge;
        pending.pages.push(piece);
        Ok(())
    }
    pub fn take(&self) -> Vec<EncodedPiece> {
        std::mem::take(&mut *self.0.borrow_mut()).pages
    }
    pub fn flush(&self, a: &Archive, owner: &str) -> Result<()> {
        let pending = std::mem::take(&mut *self.0.borrow_mut());
        if !pending.pages.is_empty() {
            write_pages(a, owner, pending.pages)?;
        }
        Ok(())
    }
}

pub(super) struct Buffer {
    batch: Option<PageBatch>,
    family: i64,
    limit: usize,
    first: u64,
    count: usize,
    bytes: Vec<u8>,
}
impl Buffer {
    pub fn len(&self) -> u64 {
        self.first + self.count as u64
    }
    pub fn new(family: i64, limit: usize) -> Self {
        Self { batch: None, family, limit, first: 0, count: 0, bytes: Vec::new() }
    }
    pub fn push<T: Serialize>(&mut self, a: &Archive, owner: &str, value: &T) -> Result<()> {
        let data = postcard::to_allocvec(value).map_err(invalid)?;
        if data.len() + 4 > MAX_LOGICAL_PAGE {
            return Err(Error::LimitExceeded("reader entry".into()));
        }
        if self.count == 256 || self.bytes.len() + 4 + data.len() > self.limit {
            self.flush(a, owner)?
        }
        self.bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
        self.bytes.extend(data);
        self.count += 1;
        Ok(())
    }
    pub fn flush(&mut self, a: &Archive, owner: &str) -> Result<()> {
        if self.count == 0 {
            return Ok(());
        }
        let batch = self.batch.clone().unwrap_or_default();
        for (part, raw) in self.bytes.chunks(self.limit).enumerate() {
            batch.append(
                a,
                owner,
                EncodedPiece {
                    family: self.family,
                    first: self.first as i64,
                    part: part as i64,
                    len: raw.len() as i64,
                    hash: Sha256::digest(raw).to_vec(),
                    data: zstd::stream::encode_all(raw, 3)?,
                },
            )?;
        }
        if self.batch.is_none() {
            batch.flush(a, owner)?;
        }
        self.first += self.count as u64;
        self.count = 0;
        self.bytes.clear();
        Ok(())
    }
}

pub(super) fn write_pages(a: &Archive, owner: &str, pages: Vec<EncodedPiece>) -> Result<()> {
    let owner = owner.to_string();
    a.store.write(DB, Priority::Batch, move |tx| {
        super::build::require_staging(tx, &owner)?;
        insert_pages(tx, &owner, pages)
    })?;
    Ok(())
}

pub(super) fn insert_pages(
    tx: &vault_store::Session<'_>,
    owner: &str,
    pages: Vec<EncodedPiece>,
) -> vault_store::Result<()> {
    // A damaged compressed payload can survive under its original key.
    // Repair that payload without rewriting healthy shared blobs.
    let mut blobs = tx.prepare(
        "INSERT INTO ah_reader_blob(hash,data) VALUES(?1,?2) ON CONFLICT(hash)
                 DO UPDATE SET data=excluded.data WHERE ah_reader_blob.data<>excluded.data",
    )?;
    let mut insert = tx.prepare("INSERT INTO ah_reader_page VALUES(?1,?2,?3,?4,?5,?6,?7)")?;
    for EncodedPiece { family, first, part, len, hash, data } in pages {
        let binding = binding(owner, family, first, part, len, &hash);
        blobs.execute(params![hash.clone(), data])?;
        insert.execute(params![owner, family, first, part, len, hash, binding])?;
    }
    Ok(())
}

pub(super) fn binding(
    owner: &str,
    family: i64,
    first: i64,
    part: i64,
    len: i64,
    hash: &[u8],
) -> Vec<u8> {
    let mut sum = Sha256::new();
    sum.update(owner.as_bytes());
    for n in [family, first, part, len] {
        sum.update(n.to_le_bytes())
    }
    sum.update(hash);
    sum.finalize().to_vec()
}

pub(super) fn invalid(e: impl std::fmt::Display) -> Error {
    Error::Integrity(format!("invalid reader page: {e}"))
}
pub(super) fn load<T: DeserializeOwned>(
    a: &Archive,
    owner: &str,
    family: i64,
    rank: u64,
    job: &JobControl,
) -> Result<(u64, Vec<T>)> {
    let key = owner.to_owned();
    let data = a.store.read(DB, move |tx| fetch(tx, key, family, rank))?;
    decode(data, owner, family, rank, job)
}

type Pieces = (Option<i64>, Vec<(i64, i64, Vec<u8>, Vec<u8>, Vec<u8>)>);
fn fetch(
    tx: &vault_store::Session<'_>,
    key: String,
    family: i64,
    rank: u64,
) -> vault_store::Result<Pieces> {
    let first = tx
        .query_one(
            "SELECT first_rank FROM ah_reader_page WHERE owner=?1 AND family=?2 AND
                 first_rank<=?3 ORDER BY first_rank DESC LIMIT 1",
            params![key.clone(), family, rank as i64],
            |r| Ok(r.get::<i64>(0)?),
        )
        .optional()?;
    // Check metadata before retrieving BLOBs, even when an imported directory is damaged.
    if let Some(first) = first {
        let (n, bytes) = tx.query_one(
            "SELECT count(*),sum(nbytes) FROM ah_reader_page
                WHERE owner=?1 AND family=?2 AND first_rank=?3",
            params![key.clone(), family, first],
            |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
        )?;
        if first < 0
            || n > MAX_LOGICAL_PAGE.div_ceil(META_BYTES) as i64
            || !(1..=MAX_LOGICAL_PAGE as i64).contains(&bytes)
        {
            return Ok((None, Vec::new()));
        }
    }
    let pieces = match first {
            Some(first) => tx.query(
                "SELECT p.part,p.nbytes,p.hash,p.binding,b.data FROM ah_reader_page p JOIN
                 ah_reader_blob b ON b.hash=p.hash WHERE p.owner=?1 AND p.family=?2 AND
                 p.first_rank=?3 AND p.nbytes BETWEEN 1 AND ?4 AND length(b.data)<=2*p.nbytes+256 ORDER BY p.part",
                params![key, family, first,TEXT_BYTES as i64],
                |r| {
                    Ok((
                        r.get::<i64>(0)?,
                        r.get::<i64>(1)?,
                        r.get::<Vec<u8>>(2)?,
                        r.get::<Vec<u8>>(3)?,
                        r.get::<Vec<u8>>(4)?,
                    ))
                },
            )?,
            None => Vec::new(),
        };
    Ok((first, pieces))
}

pub(super) fn in_snapshot<T: DeserializeOwned>(
    tx: &vault_store::Session<'_>,
    owner: &str,
    family: i64,
    rank: u64,
) -> vault_store::Result<(u64, Vec<T>)> {
    let data = fetch(tx, owner.to_string(), family, rank)?;
    decode(data, owner, family, rank, &JobControl::default()).map_err(crate::query::operation)
}
fn decode<T: DeserializeOwned>(
    (first, pieces): Pieces,
    owner: &str,
    family: i64,
    rank: u64,
    job: &JobControl,
) -> Result<(u64, Vec<T>)> {
    let first = first.ok_or_else(|| invalid("missing rank"))? as u64;
    let mut bytes = Vec::new();
    for (index, (part, len, hash, stamp, blob)) in pieces.into_iter().enumerate() {
        job.cancel.check().map_err(|_| Error::Cancelled)?;
        if stamp != binding(owner, family, first as i64, part, len, &hash) {
            return Err(invalid("stale page binding"));
        }
        if part != index as i64
            || !(1..=TEXT_BYTES as i64).contains(&len)
            || bytes.len() + len as usize > MAX_LOGICAL_PAGE
        {
            return Err(invalid("piece length"));
        }
        let start = bytes.len();
        let mut decoder = zstd::stream::Decoder::new(blob.as_slice()).map_err(invalid)?;
        decoder.window_log_max(23).map_err(invalid)?;
        decoder.take(len as u64 + 1).read_to_end(&mut bytes).map_err(invalid)?;
        if bytes.len() - start != len as usize || Sha256::digest(&bytes[start..])[..] != hash {
            return Err(invalid("checksum"));
        }
    }
    let rows = entries(&bytes)?;
    if rank - first >= rows.len() as u64 {
        return Err(invalid("rank gap"));
    }
    Ok((first, rows))
}

fn entries<T: DeserializeOwned>(mut input: &[u8]) -> Result<Vec<T>> {
    let mut rows = Vec::new();
    while !input.is_empty() {
        if rows.len() == 256 {
            return Err(invalid("entry count"));
        }
        let (len, rest) = input.split_at_checked(4).ok_or_else(|| invalid("length prefix"))?;
        let length = u32::from_le_bytes(len.try_into().unwrap()) as usize;
        let (entry, rest) = rest.split_at_checked(length).ok_or_else(|| invalid("short entry"))?;
        rows.push(postcard::from_bytes(entry).map_err(invalid)?);
        input = rest;
    }
    Ok(rows)
}

/// Read the lane's logical pages in rank order, retaining at most one decoded page.
pub(super) struct DetachedRows<'a, T> {
    pieces: Vec<&'a EncodedPiece>,
    piece: usize,
    rank: u64,
    rows: std::iter::Peekable<std::vec::IntoIter<T>>,
}
impl<'a, T: DeserializeOwned> DetachedRows<'a, T> {
    pub fn new(pieces: &'a [EncodedPiece], family: i64) -> Self {
        let mut pieces: Vec<_> = pieces.iter().filter(|p| p.family == family).collect();
        pieces.sort_unstable_by_key(|p| (p.first, p.part));
        Self { pieces, piece: 0, rank: 0, rows: Vec::new().into_iter().peekable() }
    }
    fn fill(&mut self) -> Result<()> {
        if self.rows.peek().is_some() || self.piece == self.pieces.len() {
            return Ok(());
        }
        let first = self.pieces[self.piece].first;
        if first != self.rank as i64 {
            return Err(invalid("detached page rank"));
        }
        let mut bytes = Vec::new();
        while self.piece < self.pieces.len() && self.pieces[self.piece].first == first {
            let part = self.pieces[self.piece];
            zstd::stream::copy_decode(part.data.as_slice(), &mut bytes)?;
            self.piece += 1;
        }
        self.rows = entries::<T>(&bytes)?.into_iter().peekable();
        if self.rows.peek().is_none() {
            return Err(invalid("empty detached page"));
        }
        Ok(())
    }
    pub fn next_row(&mut self) -> Result<Option<T>> {
        self.fill()?;
        let next = self.rows.next();
        self.rank += u64::from(next.is_some());
        Ok(next)
    }
    pub fn seek(&mut self, rank: u64) -> Result<()> {
        if rank < self.rank || rank > self.rank + self.rows.len() as u64 {
            let end = self.pieces.partition_point(|p| p.first <= rank as i64);
            let first =
                self.pieces[..end].last().ok_or_else(|| invalid("detached span rank"))?.first;
            self.piece = self.pieces.partition_point(|p| p.first < first);
            self.rank = first as u64;
            self.rows = Vec::new().into_iter().peekable();
        }
        while self.rank < rank {
            self.next_row()?.ok_or_else(|| invalid("missing detached span"))?;
        }
        Ok(())
    }
}
impl<T: DeserializeOwned> DetachedRows<'_, (u64, T)> {
    pub fn at_ordinal(&mut self, ordinal: u64) -> Result<Option<T>> {
        self.fill()?;
        if self.rows.peek().is_some_and(|(n, _)| *n == ordinal) {
            Ok(self.next_row()?.map(|(_, row)| row))
        } else {
            Ok(None)
        }
    }
}

pub(super) fn plain_bytes(pieces: &[EncodedPiece], families: &[i64]) -> usize {
    pieces.iter().filter(|p| families.contains(&p.family)).map(|p| p.len as usize).sum()
}
