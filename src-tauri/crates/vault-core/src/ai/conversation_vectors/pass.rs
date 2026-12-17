//! Responsibilities: one build pass — read the passages of the chosen conversation versions,
//! find each text's vector (made earlier in this pass, already in the index, or in an index
//! being replaced), ask the embedding service only for the rest, and write it all as one
//! piece.
//! Not responsible for: choosing the versions or publishing the piece (`super::build`).
//! Failure modes: a version replaced or put in the trash while the pass reads it is left out
//! whole, never half; numbers are given to new vectors in the order their codes are written,
//! so an address never points at another text's vector.
use super::{BATCH, PieceWriter, key, pieces, request, reuse::Previous};
use crate::ai::{EmbeddingProvider, EmbeddingRole, quantize_int8};
use agent_history::{Archive, chats::passages::EmbeddingCursor, search::SemanticFiles};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use vault_store::CancelToken;

/// Where a pass finds the vectors of texts it did not make.
pub(super) enum Earlier<'a> {
    /// Vectors already in the index: a passage points at the vector's number.
    InPlace(HashMap<[u8; 32], u32>),
    /// The index being replaced: the vector is copied into the new piece.
    Copy(Previous<'a>),
}
#[derive(Default)]
pub(super) struct Stats {
    pub passages: u64,
    pub made: u64,
    pub reused: u64,
    pub reading: Duration,
    pub service: Duration,
}
struct Batch {
    texts: Vec<String>,
    keys: Vec<[u8; 32]>,
    numbers: Vec<u32>,
}

/// What one pass reads, and what it starts from.
pub(super) struct Pass<'a> {
    /// Projection and conversation key of each version, ascending.
    pub versions: Vec<(i64, [u8; 8])>,
    /// The number of the first vector the pass adds.
    pub first: u32,
    /// The vectors' dimension, or 0 before the first one.
    pub dimension: usize,
    pub earlier: Earlier<'a>,
}
/// Read the chosen versions into one piece; returns it with the vectors' dimension.
pub(super) async fn run<'a>(
    archive: &Archive,
    files: &'a SemanticFiles,
    engine: &impl EmbeddingProvider,
    cancel: &CancelToken,
    checkpoint: &impl Fn() -> Result<()>,
    progress: &mut impl FnMut(u64, u64),
    pass: Pass<'_>,
) -> Result<(PieceWriter<'a>, Stats, usize)> {
    let Pass { versions, first, mut dimension, mut earlier } = pass;
    let (dimension, earlier) = (&mut dimension, &mut earlier);
    let conversation: HashMap<i64, [u8; 8]> = versions.iter().copied().collect();
    let mut cursor = EmbeddingCursor::versions(versions.iter().map(|v| v.0).collect());
    let mut writer = PieceWriter::new(files, first)?;
    let mut stats = Stats::default();
    // Texts this pass has a number for; the pending ones are written by the next batch.
    let mut known: HashMap<[u8; 32], u32> = HashMap::new();
    let mut assigned = 0u32;
    let mut batch = Batch { texts: Vec::new(), keys: Vec::new(), numbers: Vec::new() };
    // The version being read and its passages (ordinal, chunk, vector).
    let mut open: Option<(i64, Vec<(u64, u32, u32)>)> = None;
    loop {
        cancel.check()?;
        checkpoint()?;
        let began = Instant::now();
        let rows = archive.embedding_rows(&mut cursor)?;
        stats.reading += began.elapsed();
        // One call returns the rows of one version, which it read after every other version
        // it finished.
        let reading = rows.first().map(|r| r.record.projection);
        ensure!(
            rows.iter().all(|r| Some(r.record.projection) == reading),
            "Agent passages of two versions in one page"
        );
        let read = cursor.take_read();
        for &projection in read.iter().filter(|&&p| Some(p) != reading) {
            close(&mut writer, &mut open, projection, &conversation)?;
        }
        if open.as_ref().is_some_and(|(p, _)| Some(*p) != reading) {
            // Left before its end: replaced or put in the trash while this pass read it.
            open = None;
        }
        let done = rows.is_empty();
        for row in rows {
            let projection = row.record.projection;
            for (chunk, passage) in row.chunks.into_iter().enumerate() {
                let hash = key(&passage.text);
                let number = match known.get(&hash) {
                    Some(&n) => n,
                    None => {
                        let found = match earlier {
                            Earlier::InPlace(index) => index.get(&hash).copied(),
                            Earlier::Copy(_) => None,
                        };
                        let n = match found {
                            Some(n) => {
                                stats.reused += 1;
                                n
                            }
                            None => {
                                let n = first
                                    .checked_add(assigned)
                                    .context("too many Agent semantic vectors")?;
                                assigned += 1;
                                batch.texts.push(passage.text);
                                batch.keys.push(hash);
                                batch.numbers.push(n);
                                n
                            }
                        };
                        known.insert(hash, n);
                        n
                    }
                };
                let list = &mut open.get_or_insert_with(|| (projection, Vec::new())).1;
                list.push((row.record.ordinal, u32::try_from(chunk)?, number));
                stats.passages += 1;
                if batch.texts.len() == BATCH {
                    checkpoint()?;
                    cancel.check()?;
                    embed(engine, &mut writer, &mut batch, dimension, cancel, earlier, &mut stats)
                        .await?;
                }
            }
        }
        if let Some(projection) = reading.filter(|p| read.last() == Some(p)) {
            close(&mut writer, &mut open, projection, &conversation)?;
        }
        progress(stats.passages, known.len() as u64);
        if done {
            break;
        }
    }
    if !batch.texts.is_empty() {
        checkpoint()?;
        cancel.check()?;
        embed(engine, &mut writer, &mut batch, dimension, cancel, earlier, &mut stats).await?;
    }
    Ok((writer, stats, *dimension))
}

/// Record a version read to its end, with the passages read of it.
fn close(
    writer: &mut PieceWriter<'_>,
    open: &mut Option<(i64, Vec<(u64, u32, u32)>)>,
    projection: i64,
    conversation: &HashMap<i64, [u8; 8]>,
) -> Result<()> {
    let passages = match open.take() {
        Some((p, passages)) if p == projection => passages,
        // A version whose every span was left out; one left before its end is dropped.
        _ => Vec::new(),
    };
    let conversation = *conversation.get(&projection).context("an Agent version nobody chose")?;
    writer.version(projection, conversation, &passages)
}

/// Write the batch's vectors in order: copied from the index being replaced, or made by the
/// embedding service for the texts it lacks.
async fn embed(
    engine: &impl EmbeddingProvider,
    writer: &mut PieceWriter<'_>,
    batch: &mut Batch,
    dimension: &mut usize,
    cancel: &CancelToken,
    earlier: &mut Earlier<'_>,
    stats: &mut Stats,
) -> Result<()> {
    let copied = |key: &[u8; 32]| matches!(&*earlier, Earlier::Copy(p) if p.contains(key));
    let missing: Vec<String> = batch
        .texts
        .iter()
        .zip(&batch.keys)
        .filter(|(_, key)| !copied(key))
        .map(|(text, _)| text.clone())
        .collect();
    let vectors = if missing.is_empty() {
        Vec::new()
    } else {
        let began = Instant::now();
        let vectors = request(engine, &missing, EmbeddingRole::Document, cancel).await?;
        stats.service += began.elapsed();
        vectors
    };
    ensure!(vectors.len() == missing.len(), "embedding service returned a different batch size");
    let mut returned = vectors.into_iter();
    let mut record = Vec::new();
    for (key, number) in batch.keys.drain(..).zip(batch.numbers.drain(..)) {
        if let Earlier::Copy(previous) = earlier
            && let Some(codes) = previous.codes(&key)?
        {
            ensure!(writer.vector(&key, codes)? == number, "Agent semantic vectors out of order");
            stats.reused += 1;
            continue;
        }
        let v = returned.next().expect("one embedding per missing key");
        if *dimension == 0 {
            *dimension = v.len();
        }
        ensure!(
            *dimension > 0 && v.len() == *dimension && v.iter().all(|n| n.is_finite()),
            "invalid passage embedding"
        );
        let norm = v.iter().map(|n| n * n).sum::<f32>().sqrt();
        let unit = if norm > 0. { v.into_iter().map(|n| n / norm).collect() } else { v };
        let vector = quantize_int8(&unit);
        record.clear();
        record.extend_from_slice(&vector.scale.to_le_bytes());
        record.extend(vector.codes.into_iter().map(|v| v as u8));
        ensure!(writer.vector(&key, &record)? == number, "Agent semantic vectors out of order");
        stats.made += 1;
    }
    batch.texts.clear();
    Ok(())
}

/// The vectors already in the index that versions of the `affected` conversations point at,
/// by text: an update reads a changed conversation again, and most of its text is unchanged.
pub(super) fn in_place(
    files: &SemanticFiles,
    index: &super::Manifest,
    directories: &[Vec<pieces::Entry>],
    affected: &std::collections::HashSet<[u8; 8]>,
    cancel: &CancelToken,
) -> Result<HashMap<[u8; 32], u32>> {
    let mut numbers = Vec::new();
    for (piece, entries) in index.pieces.iter().zip(directories) {
        let mut addresses = pieces::Addresses::new(files, piece);
        for entry in entries.iter().filter(|e| affected.contains(&e.conversation)) {
            cancel.check()?;
            addresses.of(entry, |(.., vector)| {
                numbers.push(vector);
                Ok(())
            })?;
        }
    }
    numbers.sort_unstable();
    numbers.dedup();
    let mut vectors = pieces::vectors(files, &index.pieces, index.generation.dimension);
    let mut out = HashMap::with_capacity(numbers.len());
    for (i, n) in numbers.into_iter().enumerate() {
        if i % 4096 == 0 {
            cancel.check()?;
        }
        out.insert(vectors.key(n)?, n);
    }
    Ok(out)
}
