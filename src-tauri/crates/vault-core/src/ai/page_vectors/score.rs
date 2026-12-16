//! Responsibilities: what searches read from a published browsing index: the vector each url
//! row reads and the url rows that read a set of vectors, every vector's score against a query
//! vector, chosen vectors' values and keys, the score above which two pages count as related,
//! and the keyword searches' vectors and scores. Pages of codes are read under the publication
//! lock, so a publication never removes a piece a search is reading.
//! Not responsible for: turning scores into results (the readers in `ai`), building.
//! Failure modes: a publication that changed which vectors exist or their numbers (new pieces,
//! a merge) makes every read of the one before fail as stale, never read another
//! publication's pieces, while one that only moved the feed positions keeps serving; an index
//! read from another archive (restored or moved in) is not served, since its url row numbers
//! name other pages there, until the check of every page takes its place; the url rows and
//! keyword searches of a publication are read once and shared by every search of it; samples
//! read their vectors in number order, one page at a time, never a page per vector.
use super::pieces::{self, codes, query_codes};
use super::{CURRENT, Generation, Manifest, SWITCH, UrlMap, feeds, files, map, query_key, stored};
use crate::ai::int8::scaled_dot;
use crate::ai::piece_files::{self, Records, Vectors};
use anyhow::{Context, Result, ensure};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use vault_crypto::SealedFiles;
use vault_store::CancelToken;

/// Vectors a cut-off is sampled from: every pair of them is scored.
const SAMPLE: usize = 256;

/// A published index as searches read it.
#[derive(Clone)]
pub struct Serving {
    pub generation: Generation,
    /// Opened with the archive's key of the moment, so a key change is never read with the old.
    files: SealedFiles,
    shared: Arc<Shared>,
}

/// What every search of one publication shares.
struct Shared {
    path: PathBuf,
    manifest: Manifest,
    map: UrlMap,
    queries: OnceLock<Queries>,
    cutoff: OnceLock<f32>,
}

/// The keyword searches with a vector, by number.
struct Queries {
    keys: Vec<[u8; 32]>,
    numbers: HashMap<[u8; 32], u32>,
}

fn cache() -> &'static Mutex<Option<Arc<Shared>>> {
    static CACHE: OnceLock<Mutex<Option<Arc<Shared>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// What opening a model's published index found.
pub enum Opened {
    /// Boxed: an index that can be read is far larger than the other answers.
    Serving(Box<Serving>),
    /// No index, or one with no vectors.
    Empty,
    /// An index read from another archive than this one (restored or moved in): its url row
    /// numbers name other pages here, so it serves nothing until the check of every page that
    /// the next build starts takes its place.
    OtherArchive,
}
impl Opened {
    /// The index, when it can be read.
    pub fn serving(self) -> Option<Serving> {
        match self {
            Opened::Serving(serving) => Some(*serving),
            Opened::Empty | Opened::OtherArchive => None,
        }
    }
}

/// Why a reader has no index it can read for a provider.
#[derive(Debug)]
pub enum Unservable {
    /// The provider can't make embeddings as configured.
    Provider(String),
    /// Nothing is published for its model.
    Empty,
    /// What is published was read from an archive since restored or replaced.
    OtherArchive,
    /// What is published was built with another endpoint or dimension than the provider has.
    Drifted,
}
impl std::fmt::Display for Unservable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Provider(reason) => reason,
            Self::Empty => "the semantic index is empty; build it in Settings → AI",
            Self::OtherArchive => {
                "the archive was restored or replaced, and the semantic index is being checked against it; try again once that finishes"
            }
            Self::Drifted => {
                "the semantic index has drifted from this model; rebuild it in Settings → AI"
            }
        })
    }
}

/// The newer publication replaced the one being read.
#[derive(Debug, thiserror::Error)]
#[error("the browsing semantic index was published again")]
pub struct Stale;

/// Both manifests list the same vectors under the same numbers: one that only moved the feed
/// positions, after changes that left every text as it was, serves as the one before.
fn same_vectors(a: &Manifest, b: &Manifest) -> bool {
    a.generation.publication == b.generation.publication && a.pieces == b.pieces
}

impl Serving {
    /// The index a provider's readers use, or why there is none they can: every reader of its
    /// vectors refuses the same cases, so no two of them disagree on whether there is an index.
    pub fn for_provider(
        vault: &crate::Vault,
        provider: &crate::ai::AiProviderRuntime,
        cancel: &CancelToken,
    ) -> Result<std::result::Result<Self, Unservable>> {
        if let Err(error) =
            crate::ai::validate_provider(provider, crate::AiProviderPurpose::Embedding)
        {
            return Ok(Err(Unservable::Provider(error.to_string())));
        }
        let opened =
            Self::open(vault, &provider.config.id, &provider.config.default_model, cancel)?;
        Ok(match opened {
            Opened::Serving(serving) if serving.generation.matches(&provider.config) => {
                Ok(*serving)
            }
            Opened::Serving(_) => Err(Unservable::Drifted),
            Opened::Empty => Err(Unservable::Empty),
            Opened::OtherArchive => Err(Unservable::OtherArchive),
        })
    }

    /// The published index of a model, if there is one this archive can read. The url rows of
    /// one publication are read once.
    pub fn open(
        vault: &crate::Vault,
        provider: &str,
        model: &str,
        cancel: &CancelToken,
    ) -> Result<Opened> {
        let files = files(vault, provider, model);
        let manifest = {
            let _lock = SWITCH.read().unwrap();
            stored(&files, CURRENT)?
        };
        let Some(manifest) = manifest.filter(|m| m.generation.vectors > 0) else {
            return Ok(Opened::Empty);
        };
        if manifest.positions.archive.origin != feeds::archive_origin(vault)? {
            return Ok(Opened::OtherArchive);
        }
        let cached = cache().lock().unwrap().clone();
        let shared = match cached {
            Some(shared)
                if shared.path == files.path() && same_vectors(&shared.manifest, &manifest) =>
            {
                shared
            }
            _ => {
                let map = {
                    let _lock = SWITCH.read().unwrap();
                    ensure_current(&files, &manifest)?;
                    map::load(&files, &manifest, false, cancel)?
                };
                let shared = Arc::new(Shared {
                    path: files.path().to_owned(),
                    manifest,
                    map,
                    queries: OnceLock::new(),
                    cutoff: OnceLock::new(),
                });
                *cache().lock().unwrap() = Some(shared.clone());
                shared
            }
        };
        let generation = shared.manifest.generation.clone();
        Ok(Opened::Serving(Box::new(Serving { generation, files, shared })))
    }

    /// Names what this publication's vector numbers mean: a cache of numbers, scores or
    /// samples made under another one is stale.
    pub fn stamp(&self) -> String {
        let pieces = &self.shared.manifest.pieces;
        let names = pieces.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(",");
        format!("{}/{names}", self.generation.publication)
    }
    /// It is still the published one.
    pub fn is_current(&self) -> Result<bool> {
        let _lock = SWITCH.read().unwrap();
        match ensure_current(&self.files, &self.shared.manifest) {
            Ok(()) => Ok(true),
            Err(e) if e.is::<Stale>() => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// The vector url row `url` reads, if its text has one.
    pub fn url_vector(&self, url: i64) -> Option<u32> {
        self.shared.map.get(url)
    }
    /// The url rows that read each of `vectors`.
    pub fn urls_of(&self, vectors: &HashSet<u32>) -> HashMap<u32, Vec<i64>> {
        let mut out = HashMap::<u32, Vec<i64>>::new();
        for (url, vector) in self.shared.map.vectors() {
            if vectors.contains(&vector) {
                out.entry(vector).or_default().push(url);
            }
        }
        out
    }

    /// Every vector's score against `query` (a unit vector), by number.
    pub fn scores(&self, query: &[f32], cancel: &CancelToken) -> Result<Vec<f32>> {
        let dimension = self.generation.dimension;
        ensure!(query.len() == dimension, "query vector does not match the serving index");
        let family = codes(dimension);
        let per = family.per_page() as usize;
        let mut jobs = Vec::new();
        let mut total = 0usize;
        for piece in self.shared.manifest.pieces.iter().filter(|p| p.vectors > 0) {
            let n = piece.vectors as usize;
            for page in 0..n.div_ceil(per) {
                jobs.push((piece, page as u64, (n - page * per).min(per)));
            }
            total += n;
        }
        let mut scores = vec![0f32; total];
        let _lock = SWITCH.read().unwrap();
        ensure_current(&self.files, &self.shared.manifest)?;
        // Pages are read and decoded on a few threads; each writes its own slice.
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 4);
        let mut slices = Vec::with_capacity(jobs.len());
        let mut rest = scores.as_mut_slice();
        for (piece, page, count) in jobs {
            let (head, tail) = rest.split_at_mut(count);
            slices.push((piece, page, head));
            rest = tail;
        }
        let queue = Mutex::new(slices.into_iter());
        let failed: Mutex<Option<anyhow::Error>> = Mutex::new(None);
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    loop {
                        let Some((piece, page, out)) = queue.lock().unwrap().next() else { break };
                        let result = (|| -> Result<()> {
                            cancel.check()?;
                            let records = u64::from(piece.vectors);
                            let data =
                                piece_files::page(&self.files, &piece.name, family, records, page)?;
                            for (slot, record) in
                                out.iter_mut().zip(data.chunks_exact(family.stride))
                            {
                                *slot = score(query, record);
                            }
                            Ok(())
                        })();
                        if let Err(e) = result {
                            failed.lock().unwrap().get_or_insert(e);
                            break;
                        }
                    }
                });
            }
        });
        if let Some(error) = failed.into_inner().unwrap() {
            return Err(error);
        }
        Ok(scores)
    }

    /// The values of vectors `numbers`, in the order asked.
    pub fn vectors(&self, numbers: &[u32]) -> Result<Vec<Vec<f32>>> {
        let _lock = SWITCH.read().unwrap();
        ensure_current(&self.files, &self.shared.manifest)?;
        let mut vectors = self.reader();
        in_number_order(numbers, |n| Ok(decode(vectors.codes(n)?)))
    }
    /// The keys of the texts vectors `numbers` were made from, in the order asked.
    pub fn vector_keys(&self, numbers: &[u32]) -> Result<Vec<[u8; 32]>> {
        let _lock = SWITCH.read().unwrap();
        ensure_current(&self.files, &self.shared.manifest)?;
        let mut vectors = self.reader();
        in_number_order(numbers, |n| vectors.key(n))
    }
    fn reader(&self) -> Vectors<'_, SealedFiles> {
        Vectors::new(
            &self.files,
            self.shared.manifest.pieces.iter().map(|p| (p.name.as_str(), p.vectors)),
            self.generation.dimension,
        )
    }

    /// The score two different pages' vectors reach in only 2% of pairs: pages above it count
    /// as related. Read once per publication, from every pair of a sample of the vectors url
    /// rows read.
    pub fn related_cutoff(&self) -> Result<f32> {
        if let Some(cutoff) = self.shared.cutoff.get() {
            return Ok(*cutoff);
        }
        let mut used = self.shared.map.vectors().map(|(_, v)| v).collect::<Vec<_>>();
        used.sort_unstable();
        used.dedup();
        let sample = sample(&used);
        let cutoff = percentile(&self.vectors(&sample)?, 98);
        Ok(*self.shared.cutoff.get_or_init(|| cutoff))
    }

    fn queries(&self) -> Result<&Queries> {
        if let Some(queries) = self.shared.queries.get() {
            return Ok(queries);
        }
        let mut keys = Vec::with_capacity(self.generation.queries as usize);
        {
            let _lock = SWITCH.read().unwrap();
            ensure_current(&self.files, &self.shared.manifest)?;
            for piece in &self.shared.manifest.pieces {
                keys.extend(pieces::query_keys(&self.files, piece)?);
            }
        }
        let mut numbers = HashMap::with_capacity(keys.len());
        for (n, key) in keys.iter().enumerate() {
            numbers.entry(*key).or_insert(n as u32);
        }
        Ok(self.shared.queries.get_or_init(|| Queries { keys, numbers }))
    }
    /// The number of a keyword search's vector, if the index has one.
    pub fn query_number(&self, words: &str) -> Result<Option<u32>> {
        Ok(self.queries()?.numbers.get(&query_key(words)).copied())
    }
    /// The key of keyword search vector `n`: `query_key` of its normalized words.
    pub fn query_key(&self, n: u32) -> Result<[u8; 32]> {
        self.queries()?.keys.get(n as usize).copied().context("keyword search vector out of range")
    }
    /// The values of keyword search vectors `numbers`, in the order asked.
    pub fn query_vectors(&self, numbers: &[u32]) -> Result<Vec<Vec<f32>>> {
        let family = query_codes(self.generation.dimension);
        let _lock = SWITCH.read().unwrap();
        ensure_current(&self.files, &self.shared.manifest)?;
        let mut pieces = Vec::new();
        let mut first = 0u32;
        for piece in self.shared.manifest.pieces.iter().filter(|p| p.queries > 0) {
            let records = Records::new(&self.files, &piece.name, family, u64::from(piece.queries));
            pieces.push((first, records));
            first += piece.queries;
        }
        in_number_order(numbers, |n| {
            let i = pieces.partition_point(|(first, _)| *first <= n);
            let (first, records) = i
                .checked_sub(1)
                .and_then(|i| pieces.get_mut(i))
                .context("keyword search vector out of range")?;
            Ok(decode(records.get(u64::from(n - *first))?))
        })
    }
    /// Every keyword search vector's score against `query`, by number.
    pub fn query_scores(&self, query: &[f32], cancel: &CancelToken) -> Result<Vec<f32>> {
        let dimension = self.generation.dimension;
        ensure!(query.len() == dimension, "query vector does not match the serving index");
        let family = query_codes(dimension);
        let _lock = SWITCH.read().unwrap();
        ensure_current(&self.files, &self.shared.manifest)?;
        let mut scores = Vec::with_capacity(self.generation.queries as usize);
        for piece in self.shared.manifest.pieces.iter().filter(|p| p.queries > 0) {
            pieces::each_page(
                &self.files,
                &piece.name,
                family,
                u64::from(piece.queries),
                |data| {
                    cancel.check()?;
                    scores.extend(
                        data.chunks_exact(family.stride).map(|record| score(query, record)),
                    );
                    Ok(())
                },
            )?;
        }
        Ok(scores)
    }
    /// The score keyword search vectors `numbers` reach in only `percent`% of their pairs.
    pub fn query_cutoff(&self, numbers: &[u32], percent: usize) -> Result<f32> {
        let sample = sample(numbers);
        Ok(percentile(&self.query_vectors(&sample)?, percent))
    }
}

/// Reads `numbers` in ascending order, so each page is read once, and returns what `read`
/// gave in the order asked.
fn in_number_order<T>(numbers: &[u32], mut read: impl FnMut(u32) -> Result<T>) -> Result<Vec<T>> {
    let mut order = (0..numbers.len()).collect::<Vec<_>>();
    order.sort_unstable_by_key(|&i| numbers[i]);
    let mut out = (0..numbers.len()).map(|_| None).collect::<Vec<Option<T>>>();
    for i in order {
        out[i] = Some(read(numbers[i])?);
    }
    Ok(out.into_iter().map(|v| v.expect("every number read")).collect())
}

/// At most `SAMPLE` of `numbers`, spread over them and the same every time for the same list.
fn sample(numbers: &[u32]) -> Vec<u32> {
    if numbers.len() <= SAMPLE {
        return numbers.to_vec();
    }
    let mut seed = 0x706174686b656570_u64;
    let mut picked = HashSet::new();
    while picked.len() < SAMPLE {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        picked.insert(numbers[(seed % numbers.len() as u64) as usize]);
    }
    let mut picked = picked.into_iter().collect::<Vec<_>>();
    picked.sort_unstable();
    picked
}

/// The score every pair of `vectors` reaches in only `percent`% of pairs; 1 with fewer than two.
fn percentile(vectors: &[Vec<f32>], percent: usize) -> f32 {
    let mut scores = Vec::with_capacity(vectors.len() * vectors.len().saturating_sub(1) / 2);
    for (i, a) in vectors.iter().enumerate() {
        for b in &vectors[i + 1..] {
            scores.push(a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>());
        }
    }
    if scores.is_empty() {
        return 1.;
    }
    let at = (scores.len() * percent).div_ceil(100).max(1) - 1;
    *scores.select_nth_unstable_by(at, f32::total_cmp).1
}

/// A stored record's score against a unit vector.
fn score(query: &[f32], record: &[u8]) -> f32 {
    let scale = f32::from_le_bytes(record[..4].try_into().expect("four bytes of scale"));
    scaled_dot(query, &record[4..], scale)
}
/// A stored record's values.
fn decode(record: &[u8]) -> Vec<f32> {
    let scale = f32::from_le_bytes(record[..4].try_into().expect("four bytes of scale"));
    record[4..].iter().map(|&c| c as i8 as f32 * scale).collect()
}

/// Fails as stale unless `manifest`'s vectors are still the published ones.
fn ensure_current(files: &SealedFiles, manifest: &Manifest) -> Result<()> {
    match stored(files, CURRENT)? {
        Some(now) if same_vectors(&now, manifest) => Ok(()),
        _ => Err(Stale.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cut-off of fewer than two vectors relates nothing, and one of identical vectors lets each
    /// of them through: rounding at the cut must not split identical pages.
    #[test]
    fn cutoff_edges() {
        let one = vec![vec![0.6, 0.8]];
        assert_eq!(percentile(&one, 98), 1.);
        assert_eq!(percentile(&[], 98), 1.);
        let same = vec![vec![0.6, 0.8]; 20];
        let cut = percentile(&same, 98);
        let pair = same[0].iter().zip(&same[1]).map(|(a, b)| a * b).sum::<f32>();
        assert!(pair >= cut);
        let numbers = (0..1000u32).collect::<Vec<_>>();
        let picked = sample(&numbers);
        assert_eq!(picked.len(), SAMPLE);
        assert_eq!(picked, sample(&numbers), "the same list samples the same numbers");
        assert!(picked.windows(2).all(|w| w[0] < w[1]), "read in number order");
    }
}
