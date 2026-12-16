//! Responsibilities: the files of one piece of the Agent semantic index, in pages of a fixed
//! number of records, so record `n` is read without the pages before it: the keys and int8
//! codes of the vectors the piece adds, the address of each passage it holds, and the
//! directory of the conversation versions those passages belong to.
//! Not responsible for: what a piece holds (`pass`, `merge`), publishing it or retiring it
//! (`super`).
//! Failure modes: a page of another length than its record count says (a torn or foreign
//! file) is refused; a directory out of projection order, or whose passage counts disagree
//! with the piece, is refused.
use super::Piece;
use crate::ai::piece_files::{self, Family, Out, Records, Sink};
use agent_history::search::SemanticFiles;
use anyhow::{Context, Result, ensure};

pub(super) use crate::ai::piece_files::{KEYS, codes, each_page};
/// The vectors of the Agent index's pieces, by number.
pub(super) type Vectors<'a> = piece_files::Vectors<'a, SemanticFiles>;
pub(super) fn vectors<'a>(
    files: &'a SemanticFiles,
    pieces: &[Piece],
    dimension: usize,
) -> Vectors<'a> {
    piece_files::Vectors::new(files, pieces.iter().map(|p| (p.name.as_str(), p.vectors)), dimension)
}
/// Projection (i64), record ordinal (u64), chunk in the record (u32) and vector number (u32).
const ADDRESSES: Family = Family::new("addresses", 24);
/// Projection (i64), conversation key (8 bytes) and passage count (u64), by projection.
const ENTRIES: Family = Family::new("projections", 24);

/// A conversation version a piece holds, and where its passages are in the piece.
#[derive(Clone)]
pub(super) struct Entry {
    pub projection: i64,
    pub conversation: [u8; 8],
    pub first: u64,
    pub passages: u64,
}
pub(super) fn directory(files: &SemanticFiles, piece: &Piece) -> Result<Vec<Entry>> {
    let mut out = Vec::with_capacity(piece.projections as usize);
    let mut first = 0u64;
    each_page(files, &piece.name, ENTRIES, u64::from(piece.projections), |data| {
        for r in data.chunks_exact(ENTRIES.stride) {
            let projection = i64::from_le_bytes(r[..8].try_into()?);
            let passages = u64::from_le_bytes(r[16..].try_into()?);
            ensure!(
                out.last().is_none_or(|e: &Entry| e.projection < projection),
                "Agent semantic directory out of order"
            );
            out.push(Entry { projection, conversation: r[8..16].try_into()?, first, passages });
            first = first.checked_add(passages).context("Agent semantic directory overflow")?;
        }
        Ok(())
    })?;
    ensure!(first == piece.passages, "Agent semantic directory disagrees with its piece");
    Ok(out)
}
/// One passage: the version's projection, the record ordinal, the chunk and the vector.
pub(super) type Address = (i64, u64, u32, u32);
fn address(r: &[u8]) -> Result<Address> {
    Ok((
        i64::from_le_bytes(r[..8].try_into()?),
        u64::from_le_bytes(r[8..16].try_into()?),
        u32::from_le_bytes(r[16..20].try_into()?),
        u32::from_le_bytes(r[20..].try_into()?),
    ))
}
/// Every address of a piece, in order.
pub(super) fn each_address(
    files: &SemanticFiles,
    piece: &Piece,
    mut visit: impl FnMut(Address) -> Result<()>,
) -> Result<()> {
    each_page(files, &piece.name, ADDRESSES, piece.passages, |data| {
        data.chunks_exact(ADDRESSES.stride).try_for_each(|r| visit(address(r)?))
    })
}
/// The addresses of one version of a piece.
pub(super) struct Addresses<'a>(Records<'a, SemanticFiles>);
impl<'a> Addresses<'a> {
    pub(super) fn new(files: &'a SemanticFiles, piece: &Piece) -> Self {
        Self(Records::new(files, &piece.name, ADDRESSES, piece.passages))
    }
    pub(super) fn of(
        &mut self,
        entry: &Entry,
        mut visit: impl FnMut(Address) -> Result<()>,
    ) -> Result<()> {
        for n in entry.first..entry.first + entry.passages {
            let a = address(self.0.get(n)?)?;
            ensure!(a.0 == entry.projection, "Agent semantic address outside its version");
            visit(a)?;
        }
        Ok(())
    }
}

/// Writes one new piece into a private directory; `finish` hands it to the caller to publish.
pub(super) struct PieceWriter<'a> {
    out: Out<'a, SemanticFiles>,
    temp: tempfile::TempDir,
    first: u32,
    keys: Sink,
    codes: Option<Sink>,
    addresses: Sink,
    entries: Sink,
}
impl<'a> PieceWriter<'a> {
    /// A piece whose first vector gets number `first`.
    pub(super) fn new(files: &'a SemanticFiles, first: u32) -> Result<Self> {
        let (out, temp) = piece_files::new_piece(files)?;
        Ok(Self {
            out,
            temp,
            first,
            keys: Sink::new(KEYS),
            codes: None,
            addresses: Sink::new(ADDRESSES),
            entries: Sink::new(ENTRIES),
        })
    }
    /// The number the next vector gets.
    pub(super) fn next_vector(&self) -> Result<u32> {
        let n = u32::try_from(self.keys.records)?;
        self.first.checked_add(n).context("too many Agent semantic vectors")
    }
    /// Adds a vector from its scale and codes as a piece stores them; returns its number.
    pub(super) fn vector(&mut self, key: &[u8; 32], record: &[u8]) -> Result<u32> {
        let n = self.next_vector()?;
        ensure!(record.len() > 4, "empty Agent semantic vector");
        let sink = self.codes.get_or_insert_with(|| Sink::new(codes(record.len() - 4)));
        sink.push(&self.out, &[record])?;
        self.keys.push(&self.out, &[key])?;
        Ok(n)
    }
    /// Adds a version with its passages (ordinal, chunk, vector number).
    pub(super) fn version(
        &mut self,
        projection: i64,
        conversation: [u8; 8],
        passages: &[(u64, u32, u32)],
    ) -> Result<()> {
        for (ordinal, chunk, vector) in passages {
            self.addresses.push(
                &self.out,
                &[
                    &projection.to_le_bytes(),
                    &ordinal.to_le_bytes(),
                    &chunk.to_le_bytes(),
                    &vector.to_le_bytes(),
                ],
            )?;
        }
        let count = passages.len() as u64;
        self.entries
            .push(&self.out, &[&projection.to_le_bytes(), &conversation, &count.to_le_bytes()])
    }
    /// Writes the last pages. `None` when the piece holds neither a version nor a vector.
    pub(super) fn finish(mut self) -> Result<Option<(Piece, tempfile::TempDir)>> {
        if self.entries.records == 0 && self.keys.records == 0 {
            return Ok(None);
        }
        for sink in [&mut self.keys, &mut self.addresses, &mut self.entries]
            .into_iter()
            .chain(self.codes.as_mut())
        {
            sink.flush(&self.out)?;
        }
        let piece = Piece {
            name: self.out.name,
            vectors: u32::try_from(self.keys.records)?,
            passages: self.addresses.records,
            projections: u32::try_from(self.entries.records)?,
        };
        Ok(Some((piece, self.temp)))
    }
}
