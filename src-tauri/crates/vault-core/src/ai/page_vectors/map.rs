//! Responsibilities: a publication's url rows, resolved: the entry each url row reads (the
//! entry of the last piece that lists it) and which piece that entry is in, and which vectors
//! some url row still reads. A build keeps one in memory for its whole run and records each
//! entry it writes, so the pieces are read once per build, not once per pass.
//! Not responsible for: what a piece holds on disk (`super::pieces`), when to merge.
//! Failure modes: an entry pointing past the vectors of its own and earlier pieces is refused,
//! so a damaged piece is never read as another url row's vector; a url row listed twice in one
//! piece is refused; url ids are dense and start at 1, so the map is an array, not a hash map,
//! at fourteen million visits.
use super::Manifest;
use super::pieces::{self, NONE, SKIPPED};
use anyhow::{Result, ensure};
use vault_crypto::SealedFiles;
use vault_store::CancelToken;

/// No piece lists the url row.
const NO_PIECE: u16 = u16::MAX;

/// The entry of each url row, by id.
pub(crate) struct UrlMap {
    vectors: Vec<u32>,
    /// The piece each entry is in; empty when the map was read only to score.
    owners: Vec<u16>,
}
impl UrlMap {
    /// No url row listed.
    pub(crate) fn empty() -> Self {
        Self { vectors: Vec::new(), owners: Vec::new() }
    }
    /// The vector url row `url` reads, if its text has one.
    pub(crate) fn get(&self, url: i64) -> Option<u32> {
        let v = *self.vectors.get(usize::try_from(url).ok()?)?;
        (v < SKIPPED).then_some(v)
    }
    /// The entry url row `url` reads (a vector, `SKIPPED`, or `NONE` when no piece lists it)
    /// and the piece it is in.
    pub(crate) fn entry(&self, url: i64) -> (u32, Option<usize>) {
        let Ok(u) = usize::try_from(url) else { return (NONE, None) };
        let vector = self.vectors.get(u).copied().unwrap_or(NONE);
        let owner = self.owners.get(u).copied().unwrap_or(NO_PIECE);
        (vector, (owner != NO_PIECE).then_some(owner as usize))
    }
    /// Url row `url` now reads `vector`, listed in piece `piece`.
    pub(crate) fn set(&mut self, url: i64, vector: u32, piece: usize) -> Result<()> {
        ensure!(url > 0, "semantic index url row out of range");
        let piece = u16::try_from(piece)?;
        ensure!(piece != NO_PIECE, "too many semantic index pieces");
        let u = url as usize;
        if self.vectors.len() <= u {
            self.vectors.resize(u + 1, NONE);
            self.owners.resize(u + 1, NO_PIECE);
        }
        self.vectors[u] = vector;
        self.owners[u] = piece;
        Ok(())
    }
    /// The url rows that read a vector, with it, ascending.
    pub(crate) fn vectors(&self) -> impl Iterator<Item = (i64, u32)> + '_ {
        self.vectors
            .iter()
            .enumerate()
            .filter_map(|(url, &v)| (v < SKIPPED).then_some((url as i64, v)))
    }
    /// Every url row a piece lists, with its entry and the piece, ascending.
    pub(crate) fn entries(&self) -> impl Iterator<Item = (i64, u32, usize)> + '_ {
        self.vectors.iter().zip(&self.owners).enumerate().filter_map(|(url, (&v, &owner))| {
            (owner != NO_PIECE).then_some((url as i64, v, owner as usize))
        })
    }
    /// Which of the first `vectors` vectors some url row reads.
    pub(crate) fn used(&self, vectors: u32) -> Vec<bool> {
        let mut used = vec![false; vectors as usize];
        for &v in &self.vectors {
            if let Some(slot) = used.get_mut(v as usize) {
                *slot = true;
            }
        }
        used
    }
}

/// The url rows of `index`. `owners` also records which piece each entry is in, which a build
/// needs and a search does not.
pub(crate) fn load(
    files: &SealedFiles,
    index: &Manifest,
    owners: bool,
    cancel: &CancelToken,
) -> Result<UrlMap> {
    let mut map = UrlMap::empty();
    // Kept while reading even when not asked for: it is what finds a url row listed twice.
    let mut owner: Vec<u16> = Vec::new();
    let mut end = 0u32;
    for (i, piece) in index.pieces.iter().enumerate() {
        cancel.check()?;
        end = end.checked_add(piece.vectors).ok_or_else(|| anyhow::anyhow!("vector count"))?;
        let i = u16::try_from(i)?;
        ensure!(i != NO_PIECE, "too many semantic index pieces");
        let mut n = 0u64;
        pieces::each_url(files, piece, |e| {
            n += 1;
            if n % 65536 == 0 {
                cancel.check()?;
            }
            ensure!(e.url > 0, "semantic index url row out of range");
            ensure!(
                e.vector < end || e.vector == NONE || e.vector == SKIPPED,
                "semantic index entry points past its piece"
            );
            let u = e.url as usize;
            if map.vectors.len() <= u {
                map.vectors.resize(u + 1, NONE);
                owner.resize(u + 1, NO_PIECE);
            }
            ensure!(owner[u] != i, "semantic index url row listed twice in a piece");
            owner[u] = i;
            map.vectors[u] = e.vector;
            Ok(())
        })?;
    }
    if owners {
        map.owners = owner;
    }
    Ok(map)
}
