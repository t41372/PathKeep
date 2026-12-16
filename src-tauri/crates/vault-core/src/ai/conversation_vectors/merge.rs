//! Responsibilities: decide when pieces are merged, and rewrite them as one piece without the
//! conversation versions searches no longer read. Merging every piece also leaves out the
//! vectors no remaining passage points at, and keeps one vector per text, which updates can
//! repeat when two conversations share a text.
//! Not responsible for: publishing (`super::build`).
//! Failure modes: a merge of some of the pieces after the base keeps every vector of those
//! pieces at its number, so the pieces after them, which point at those numbers, need no
//! rewrite; a merge of every piece renumbers each passage with its vector, never pointing it
//! at a vector that was left out.
use super::{Manifest, pieces};
use agent_history::search::SemanticFiles;
use anyhow::{Context, Result, ensure};
use std::collections::{HashMap, HashSet, hash_map::Entry};
use vault_store::CancelToken;

pub(super) enum Plan {
    /// Every piece into one.
    Full,
    /// The pieces in `from..to`, after the base, into one.
    Range { from: usize, to: usize },
}

/// Estimated bytes of a piece: in all, of the passages searches no longer read, and of the
/// vectors only those passages point at, which only merging every piece can leave out.
struct Size {
    bytes: u64,
    dead: u64,
    unused: u64,
}
fn sizes(index: &Manifest, directories: &[Vec<pieces::Entry>]) -> Vec<Size> {
    let dead: HashSet<i64> = index.dead.iter().copied().collect();
    let read: HashSet<[u8; 8]> = directories
        .iter()
        .flatten()
        .filter(|e| !dead.contains(&e.projection))
        .map(|e| e.conversation)
        .collect();
    let vector = (index.generation.dimension + 36) as u64;
    index
        .pieces
        .iter()
        .zip(directories)
        .map(|(piece, entries)| {
            let vectors = u64::from(piece.vectors) * vector;
            let share = |passages: u64| vectors * passages / piece.passages.max(1);
            let mut size = Size {
                bytes: vectors + (piece.passages + u64::from(piece.projections)) * 24,
                dead: 0,
                unused: 0,
            };
            for e in entries.iter().filter(|e| dead.contains(&e.projection)) {
                size.dead += (e.passages + 1) * 24;
                // A conversation no longer read anywhere: its texts are likely nowhere else.
                if !read.contains(&e.conversation) {
                    size.unused += share(e.passages);
                }
            }
            size
        })
        .collect()
}

/// Which pieces to merge after an update, so an update writes about what it changed: every
/// piece once the base is mostly passages and vectors searches no longer read, or once the
/// pieces after it outgrow it. Otherwise, among the pieces after the base before `end`, from
/// the first one that is not at least twice the size of those after it, or that is mostly
/// passages no longer read. So each byte is rewritten a few times over the index's life, not
/// once per update. `end` leaves out the piece this update wrote: its conversations are the
/// ones in use, which the next update is likely to replace.
pub(super) fn plan(
    index: &Manifest,
    directories: &[Vec<pieces::Entry>],
    end: usize,
) -> Option<Plan> {
    let sizes = sizes(index, directories);
    let base = sizes.first()?;
    let waste = (base.dead + base.unused).min(base.bytes);
    let after: u64 = sizes[1..].iter().map(|s| s.bytes.saturating_sub(s.dead + s.unused)).sum();
    if waste > base.bytes - waste || after > base.bytes - waste {
        return Some(Plan::Full);
    }
    let mut from = None;
    let mut later = 0;
    for i in (1..end).rev() {
        // What a merge of these pieces writes: every vector, the passages still read.
        let live = sizes[i].bytes.saturating_sub(sizes[i].dead);
        if live < 2 * later || sizes[i].dead > live {
            from = Some(i);
        }
        later += live;
    }
    from.map(|from| Plan::Range { from, to: end })
}

pub(super) fn merge<'a>(
    files: &'a SemanticFiles,
    index: &Manifest,
    directories: &[Vec<pieces::Entry>],
    plan: &Plan,
    cancel: &CancelToken,
    checkpoint: &impl Fn() -> Result<()>,
) -> Result<pieces::PieceWriter<'a>> {
    let (from, to) = match *plan {
        Plan::Full => (0, index.pieces.len()),
        Plan::Range { from, to } => (from, to),
    };
    let total = |list: &[super::Piece]| -> Result<u32> {
        list.iter().try_fold(0u32, |sum, p| sum.checked_add(p.vectors)).context("vector count")
    };
    let first = total(&index.pieces[..from])?;
    let count = total(&index.pieces[from..to])?;
    let dead: HashSet<i64> = index.dead.iter().copied().collect();
    let mut live: Vec<(usize, &pieces::Entry)> = (from..to)
        .flat_map(|i| {
            directories[i].iter().filter(|e| !dead.contains(&e.projection)).map(move |e| (i, e))
        })
        .collect();
    live.sort_unstable_by_key(|(_, e)| e.projection);
    let mut readers: Vec<_> =
        index.pieces.iter().map(|piece| pieces::Addresses::new(files, piece)).collect();
    let mut writer = pieces::PieceWriter::new(files, first)?;
    let mut vectors = pieces::vectors(files, &index.pieces, index.generation.dimension);
    let tick = |n: usize| -> Result<()> {
        if n % 4096 == 0 {
            checkpoint()?;
            cancel.check()?;
        }
        Ok(())
    };

    // The new number of each vector; a merge of some of the pieces after the base keeps them
    // all where they are.
    let renumbered = match plan {
        Plan::Range { .. } => {
            for n in first..first + count {
                tick(n as usize)?;
                let key = vectors.key(n)?;
                ensure!(
                    writer.vector(&key, vectors.codes(n)?)? == n,
                    "Agent semantic vector moved"
                );
            }
            None
        }
        Plan::Full => {
            let mut used = vec![false; count as usize];
            for (n, (i, entry)) in live.iter().enumerate() {
                tick(n)?;
                readers[*i].of(entry, |(.., vector)| {
                    *used
                        .get_mut(vector as usize)
                        .context("Agent semantic vector out of range")? = true;
                    Ok(())
                })?;
            }
            // Vectors of one text fold into one only when their values are the same too: an
            // embedding service can answer the same text a little differently at different
            // times, and a merge must not change a score (its publication keeps its name).
            // Each text's first vector is held inline; the rare others go beside it. Earlier
            // vectors are read through a reader of their own, so the walk keeps its page.
            let mut seen: HashMap<[u8; 32], (u32, u32)> = HashMap::new();
            let mut others: HashMap<[u8; 32], Vec<(u32, u32)>> = HashMap::new();
            let mut earlier = pieces::vectors(files, &index.pieces, index.generation.dimension);
            let mut renumbered = vec![u32::MAX; count as usize];
            for (old, _) in used.iter().enumerate().filter(|(_, used)| **used) {
                tick(old)?;
                let n = old as u32;
                let key = vectors.key(n)?;
                let codes = vectors.codes(n)?;
                let mut same = None;
                if let Some(&first) = seen.get(&key) {
                    let rest = others.get(&key).into_iter().flatten().copied();
                    for (before, new) in std::iter::once(first).chain(rest) {
                        if earlier.codes(before)? == codes {
                            same = Some(new);
                            break;
                        }
                    }
                }
                renumbered[old] = match same {
                    Some(new) => new,
                    None => {
                        let new = writer.vector(&key, codes)?;
                        match seen.entry(key) {
                            Entry::Occupied(_) => others.entry(key).or_default().push((n, new)),
                            Entry::Vacant(first) => {
                                first.insert((n, new));
                            }
                        }
                        new
                    }
                };
            }
            Some(renumbered)
        }
    };

    let mut passages = Vec::new();
    for (n, (i, entry)) in live.iter().enumerate() {
        tick(n)?;
        passages.clear();
        readers[*i].of(entry, |(_, ordinal, chunk, vector)| {
            let vector = match &renumbered {
                Some(renumbered) => *renumbered
                    .get(vector as usize)
                    .context("Agent semantic vector out of range")?,
                None => vector,
            };
            ensure!(vector != u32::MAX, "Agent semantic passage lost its vector");
            passages.push((ordinal, chunk, vector));
            Ok(())
        })?;
        writer.version(entry.projection, entry.conversation, &passages)?;
    }
    Ok(writer)
}
