//! Responsibilities: decide when the pieces of a browsing index are merged, and rewrite them as
//! one piece without the url rows' entries that later pieces replaced. Merging every piece also
//! leaves out the vectors no url row reads any more.
//! Not responsible for: publishing (`super::build`).
//! Failure modes: a merge of some of the pieces after the base keeps every vector of those
//! pieces at its number, so the pieces after them, which point at those numbers, need no
//! rewrite, and it keeps the entries saying a url row has no vector, which hide an earlier
//! piece's entry; a merge of every piece renumbers each entry with its vector, never pointing it
//! at a vector that was left out.
use super::map::UrlMap;
use super::pieces::{self, NONE, PieceWriter, SKIPPED};
use super::{Manifest, Piece};
use crate::ai::piece_files::{Records, Vectors};
use anyhow::{Context, Result, ensure};
use std::collections::HashSet;
use vault_crypto::SealedFiles;
use vault_store::CancelToken;

pub(super) enum Plan {
    /// Every piece into one.
    Full,
    /// The pieces in `from..to`, after the base, into one.
    Range { from: usize, to: usize },
}
impl Plan {
    pub(super) fn span(&self, pieces: usize) -> (usize, usize) {
        match *self {
            Plan::Full => (0, pieces),
            Plan::Range { from, to } => (from, to),
        }
    }
}

/// Estimated bytes of a piece: in all, and of the entries later pieces replaced together with
/// their share of the vectors, which only merging can leave out.
struct Size {
    bytes: u64,
    dead: u64,
}
fn sizes(index: &Manifest) -> Vec<Size> {
    let dim = index.generation.dimension as u64;
    let vector = dim + 4 + 32 + 12;
    let query = 32 + dim + 4;
    index
        .pieces
        .iter()
        .map(|p| {
            let vectors = u64::from(p.vectors) * vector;
            let replaced = p.replaced.min(p.urls);
            Size {
                bytes: vectors
                    + p.urls * 12
                    + u64::from(p.skips) * 8
                    + u64::from(p.queries) * query,
                dead: replaced * 12 + vectors * replaced / p.urls.max(1),
            }
        })
        .collect()
}

/// Which pieces to merge after an update, so an update writes about what it changed: every
/// piece once the base is mostly entries and vectors searches no longer read, or once the
/// pieces after it outgrow it. Otherwise, among the pieces after the base before `end`, from
/// the first one that is not at least twice the size of those after it, or that is mostly
/// replaced. So each byte is rewritten a few times over the index's life, not once per update.
/// `end` leaves out the piece this update wrote: its pages are the ones in use, which the next
/// update is likely to read again.
pub(super) fn plan(index: &Manifest, end: usize) -> Option<Plan> {
    if index.pieces.len() < 2 {
        return None;
    }
    let sizes = sizes(index);
    let base = &sizes[0];
    let waste = base.dead.min(base.bytes);
    let after: u64 = sizes[1..].iter().map(|s| s.bytes.saturating_sub(s.dead)).sum();
    if waste > base.bytes - waste || after > base.bytes - waste {
        return Some(Plan::Full);
    }
    let mut from = None;
    let mut later = 0;
    for i in (1..end.min(sizes.len())).rev() {
        let live = sizes[i].bytes.saturating_sub(sizes[i].dead);
        if live < 2 * later || sizes[i].dead > live {
            from = Some(i);
        }
        later += live;
    }
    from.filter(|&from| end - from > 1).map(|from| Plan::Range { from, to: end })
}

/// Writes the merged piece. `map` holds every url row's entry and the piece it is in.
pub(super) fn merge<'a>(
    files: &'a SealedFiles,
    index: &Manifest,
    map: &UrlMap,
    plan: &Plan,
    cancel: &CancelToken,
    checkpoint: &impl Fn() -> Result<()>,
) -> Result<PieceWriter<'a>> {
    let (from, to) = plan.span(index.pieces.len());
    let total = |list: &[Piece]| -> Result<u32> {
        list.iter().try_fold(0u32, |sum, p| sum.checked_add(p.vectors)).context("vector count")
    };
    let first = total(&index.pieces[..from])?;
    let count = total(&index.pieces[from..to])?;
    let first_query = super::first_query(index, from)?;
    let mut writer = PieceWriter::new(files, first, first_query)?;
    let mut vectors: Vectors<'_, SealedFiles> = super::pass::published(files, index);
    let tick = |n: usize| -> Result<()> {
        if n % 4096 == 0 {
            checkpoint()?;
            cancel.check()?;
        }
        Ok(())
    };
    // The new number of each vector of the span; a merge of some of the pieces after the base
    // keeps them all where they are.
    let renumbered = match plan {
        Plan::Range { .. } => {
            for n in first..first + count {
                tick(n as usize)?;
                let key = vectors.key(n)?;
                ensure!(
                    writer.vector(&key, vectors.codes(n)?)? == n,
                    "browsing semantic vector moved"
                );
            }
            None
        }
        Plan::Full => {
            let used = map.used(count);
            let mut renumbered = vec![NONE; count as usize];
            for (old, _) in used.iter().enumerate().filter(|(_, used)| **used) {
                tick(old)?;
                let n = old as u32;
                let key = vectors.key(n)?;
                renumbered[old] = writer.vector(&key, vectors.codes(n)?)?;
            }
            Some(renumbered)
        }
    };
    // The entries the span's pieces hold that no later piece replaced, ascending by url row.
    for (n, (url, vector, owner)) in map.entries().enumerate() {
        tick(n)?;
        if !(from..to).contains(&owner) {
            continue;
        }
        let vector = match &renumbered {
            // Nothing before the span: an entry saying there is no vector hides nothing.
            Some(_) if vector == NONE => continue,
            Some(_) if vector == SKIPPED => SKIPPED,
            Some(renumbered) => {
                let new =
                    *renumbered.get(vector as usize).context("semantic vector out of range")?;
                ensure!(new != NONE, "a url row reads a vector the merge left out");
                new
            }
            None => vector,
        };
        writer.url(url, vector)?;
    }
    // Texts the service returned nothing for, and the keyword searches' vectors, in order.
    let mut skips = HashSet::new();
    for piece in &index.pieces[from..to] {
        for skip in pieces::skips(files, piece)? {
            if skips.insert(skip) {
                writer.skip(skip);
            }
        }
        if piece.queries > 0 {
            let family = pieces::query_codes(index.generation.dimension);
            let keys = pieces::query_keys(files, piece)?;
            let mut codes = Records::new(files, &piece.name, family, u64::from(piece.queries));
            for (n, key) in keys.iter().enumerate() {
                tick(n)?;
                writer.query(key, codes.get(n as u64)?)?;
            }
        }
    }
    Ok(writer)
}
