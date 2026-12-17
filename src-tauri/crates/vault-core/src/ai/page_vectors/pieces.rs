//! Responsibilities: what one piece of the browsing semantic index holds and how it is written:
//! the vectors it adds (text keys and int8 codes, numbered after the pieces before it), the url
//! rows it read (ascending, each with the vector of its text or why it has none), the keys of its
//! vectors sorted for lookup, the texts the embedding service could not embed, and the keyword
//! searches' vectors.
//! Not responsible for: which url rows a pass reads, the manifest, merging (`super`).
//! Failure modes: records of the wrong size are refused while writing; a url row listed twice
//! in one piece is refused when the piece is read (`super::map`); a piece that holds nothing is
//! not written.
use super::Piece;
use crate::ai::piece_files::{self, Family, Out, Sink};
use anyhow::{Context, Result, ensure};
use vault_crypto::SealedFiles;

pub(super) use crate::ai::piece_files::{KEYS, codes, each_page};

/// A url row with no vector: no visit the index counts, or no text.
pub(crate) const NONE: u32 = u32::MAX;
/// A url row whose text the embedding service returned nothing for.
pub(crate) const SKIPPED: u32 = u32::MAX - 1;

/// Url row id (i64) and its vector, or `NONE`/`SKIPPED` (u32).
pub(super) const URLS: Family = Family::new("urls", 12);
/// The first 8 bytes of a vector's key (u64) and the vector (u32), ascending by key.
pub(super) const PREFIXES: Family = Family::new("prefixes", 12);
/// The first 8 bytes of each key the service returned nothing for (u64), ascending.
pub(super) const SKIPS: Family = Family::new("skips", 8);
/// The hash of each keyword search's normalized words.
pub(super) const QUERY_KEYS: Family = Family::new("query-keys", 32);
/// The scale (f32) and int8 codes of each keyword search's vector.
pub(super) fn query_codes(dimension: usize) -> Family {
    Family::new("query-codes", dimension + 4)
}

/// The first 8 bytes of a key, the part an update compares.
pub(crate) fn prefix(key: &[u8; 32]) -> u64 {
    u64::from_le_bytes(key[..8].try_into().unwrap())
}

/// One url row as a piece records it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UrlEntry {
    pub url: i64,
    pub vector: u32,
}
pub(super) fn each_url(
    files: &SealedFiles,
    piece: &Piece,
    mut visit: impl FnMut(UrlEntry) -> Result<()>,
) -> Result<()> {
    each_page(files, &piece.name, URLS, piece.urls, |data| {
        for r in data.chunks_exact(URLS.stride) {
            visit(UrlEntry {
                url: i64::from_le_bytes(r[..8].try_into()?),
                vector: u32::from_le_bytes(r[8..].try_into()?),
            })?;
        }
        Ok(())
    })
}
/// The piece's vectors by key prefix, ascending.
pub(super) fn prefixes(files: &SealedFiles, piece: &Piece) -> Result<Vec<(u64, u32)>> {
    let mut out = Vec::with_capacity(piece.vectors as usize);
    each_page(files, &piece.name, PREFIXES, u64::from(piece.vectors), |data| {
        for r in data.chunks_exact(PREFIXES.stride) {
            out.push((
                u64::from_le_bytes(r[..8].try_into()?),
                u32::from_le_bytes(r[8..].try_into()?),
            ));
        }
        Ok(())
    })?;
    ensure!(out.is_sorted(), "semantic index key list out of order");
    Ok(out)
}
pub(super) fn skips(files: &SealedFiles, piece: &Piece) -> Result<Vec<u64>> {
    let mut out = Vec::with_capacity(piece.skips as usize);
    each_page(files, &piece.name, SKIPS, u64::from(piece.skips), |data| {
        for r in data.chunks_exact(SKIPS.stride) {
            out.push(u64::from_le_bytes(r.try_into()?));
        }
        Ok(())
    })?;
    Ok(out)
}
pub(super) fn query_keys(files: &SealedFiles, piece: &Piece) -> Result<Vec<[u8; 32]>> {
    let mut out = Vec::with_capacity(piece.queries as usize);
    each_page(files, &piece.name, QUERY_KEYS, u64::from(piece.queries), |data| {
        for r in data.chunks_exact(32) {
            out.push(r.try_into()?);
        }
        Ok(())
    })?;
    Ok(out)
}

/// Writes one new piece into a private directory; `finish` hands it over to be published.
pub(super) struct PieceWriter<'a> {
    out: Out<'a, SealedFiles>,
    temp: tempfile::TempDir,
    first: u32,
    first_query: u32,
    keys: Sink,
    codes: Option<Sink>,
    urls: Sink,
    prefixes: Vec<(u64, u32)>,
    skips: Vec<u64>,
    query_keys: Sink,
    query_codes: Option<Sink>,
}
impl<'a> PieceWriter<'a> {
    /// A piece whose first vector gets number `first` and first keyword search `first_query`.
    pub(super) fn new(files: &'a SealedFiles, first: u32, first_query: u32) -> Result<Self> {
        let (out, temp) = piece_files::new_piece(files)?;
        Ok(Self {
            out,
            temp,
            first,
            first_query,
            keys: Sink::new(KEYS),
            codes: None,
            urls: Sink::new(URLS),
            prefixes: Vec::new(),
            skips: Vec::new(),
            query_keys: Sink::new(QUERY_KEYS),
            query_codes: None,
        })
    }
    /// The number of the piece's first vector.
    pub(super) fn first(&self) -> u32 {
        self.first
    }
    /// The number the next vector gets.
    pub(super) fn next_vector(&self) -> Result<u32> {
        let n = u32::try_from(self.keys.records)?;
        let next = self.first.checked_add(n).context("too many semantic vectors")?;
        ensure!(next < SKIPPED, "too many semantic vectors");
        Ok(next)
    }
    /// Adds a vector from its scale and codes as a piece stores them; returns its number.
    pub(super) fn vector(&mut self, key: &[u8; 32], record: &[u8]) -> Result<u32> {
        let n = self.next_vector()?;
        ensure!(record.len() > 4, "empty semantic vector");
        let sink = self.codes.get_or_insert_with(|| Sink::new(codes(record.len() - 4)));
        sink.push(&self.out, &[record])?;
        self.keys.push(&self.out, &[key])?;
        self.prefixes.push((prefix(key), n));
        Ok(n)
    }
    /// Records url row `url` and its vector, `NONE` or `SKIPPED`.
    pub(super) fn url(&mut self, url: i64, vector: u32) -> Result<()> {
        ensure!(url > 0, "semantic index url row out of range");
        self.urls.push(&self.out, &[&url.to_le_bytes(), &vector.to_le_bytes()])
    }
    /// Records a text the service returned nothing for.
    pub(super) fn skip(&mut self, prefix: u64) {
        self.skips.push(prefix);
    }
    /// Adds a keyword search's vector; returns its number.
    pub(super) fn query(&mut self, key: &[u8; 32], record: &[u8]) -> Result<u32> {
        let n = self
            .first_query
            .checked_add(u32::try_from(self.query_keys.records)?)
            .context("too many keyword search vectors")?;
        ensure!(record.len() > 4, "empty keyword search vector");
        let sink = self.query_codes.get_or_insert_with(|| Sink::new(query_codes(record.len() - 4)));
        sink.push(&self.out, &[record])?;
        self.query_keys.push(&self.out, &[key])?;
        Ok(n)
    }
    pub(super) fn is_empty(&self) -> bool {
        self.keys.records == 0
            && self.urls.records == 0
            && self.skips.is_empty()
            && self.query_keys.records == 0
    }
    /// Writes the last pages. `None` when the piece holds nothing.
    pub(super) fn finish(mut self) -> Result<Option<(Piece, tempfile::TempDir)>> {
        if self.is_empty() {
            return Ok(None);
        }
        self.prefixes.sort_unstable();
        let mut sorted = Sink::new(PREFIXES);
        for (key, vector) in std::mem::take(&mut self.prefixes) {
            sorted.push(&self.out, &[&key.to_le_bytes(), &vector.to_le_bytes()])?;
        }
        self.skips.sort_unstable();
        self.skips.dedup();
        let mut skips = Sink::new(SKIPS);
        for key in std::mem::take(&mut self.skips) {
            skips.push(&self.out, &[&key.to_le_bytes()])?;
        }
        for sink in [&mut self.keys, &mut self.urls, &mut sorted, &mut skips, &mut self.query_keys]
            .into_iter()
            .chain(self.codes.as_mut())
            .chain(self.query_codes.as_mut())
        {
            sink.flush(&self.out)?;
        }
        let piece = Piece {
            name: self.out.name,
            vectors: u32::try_from(self.keys.records)?,
            urls: self.urls.records,
            skips: u32::try_from(skips.records)?,
            queries: u32::try_from(self.query_keys.records)?,
            replaced: 0,
        };
        Ok(Some((piece, self.temp)))
    }
}
