//! Responsibilities: one piece of a build, written over one or more passes. A pass reads the
//! text of every url row of some pages and lists in the piece each url row whose entry changed.
//! A text the index already has a vector for is found by its key (in this piece, in the
//! published pieces, copied from the index being replaced or from the model's v0.5 index, or
//! answered in a build that ended before publishing it); a text the embedding service returned
//! nothing for is listed as skipped; only the rest is sent to the service, a batch at a time,
//! and the pages whose texts all have their answer are listed after each batch. Counts how the
//! pages and url rows with a vector change.
//! Not responsible for: which pages a pass reads, keeping answers until they are published,
//! publishing the piece (`super::build`, `super::answers`).
//! Failure modes: a page is listed whole, so its count moves once, never per url row; pages are
//! listed in the order read, each only once every text of it has an answer, so a build that
//! stops after a batch goes on after the last page listed and skips none; an entry is written
//! only after its text's batch is embedded, so no entry points at a vector that was not
//! written; the service's batch is checked whole (count, dimension, finite values) before any of
//! it is kept; a url row is listed at most once in a piece; a stop while the service works ends
//! the wait without its answer.
use super::pieces::{self, NONE, PieceWriter, SKIPPED, prefix};
use super::texts::{self, Text};
use super::{BATCH, Manifest, UrlMap};
use crate::ai::embedding_prompt::PromptProfile;
use crate::ai::piece_files::Vectors;
use crate::ai::{EmbeddingProvider, EmbeddingRole, quantize_int8};
use anyhow::{Result, ensure};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};
use vault_crypto::SealedFiles;
use vault_store::CancelToken;

#[derive(Default, Debug, Clone)]
pub(crate) struct Stats {
    /// Url rows read.
    pub read: u64,
    /// Vectors the embedding service made.
    pub made: u64,
    /// Url rows whose new text had a vector already, or one copied from the index replaced.
    pub reused: u64,
    /// Texts the service returned nothing for.
    pub skipped: u64,
    pub reading: Duration,
    pub service: Duration,
}

/// The key prefixes of an index's published vectors, sorted, and of the texts its service
/// returned nothing for. Read once per build and extended with each piece it publishes.
pub(crate) struct Keys {
    prefixes: Vec<(u64, u32)>,
    skips: HashSet<u64>,
}
impl Keys {
    pub(crate) fn empty() -> Self {
        Self { prefixes: Vec::new(), skips: HashSet::new() }
    }
    pub(crate) fn load(
        files: &SealedFiles,
        index: &Manifest,
        cancel: &CancelToken,
    ) -> Result<Self> {
        let mut keys = Self::empty();
        for piece in &index.pieces {
            cancel.check()?;
            keys.prefixes.extend(pieces::prefixes(files, piece)?);
            keys.skips.extend(pieces::skips(files, piece)?);
        }
        keys.prefixes.sort_unstable();
        Ok(keys)
    }
    /// The vector of this text, if the index has one: the prefix narrows it, the key decides.
    fn find(&self, key: &[u8; 32], vectors: &mut Vectors<'_, SealedFiles>) -> Result<Option<u32>> {
        let wanted = prefix(key);
        let start = self.prefixes.partition_point(|(p, _)| *p < wanted);
        for &(p, n) in &self.prefixes[start..] {
            if p != wanted {
                break;
            }
            if vectors.key(n)? == *key {
                return Ok(Some(n));
            }
        }
        Ok(None)
    }
    fn skipped(&self, key: &[u8; 32]) -> bool {
        self.skips.contains(&prefix(key))
    }
    /// A published piece's vectors and skipped texts. Merged in place, from the back: a first
    /// build publishes a piece every 65,536 url rows, and a new list of every prefix at each
    /// one left the allocator holding the lists before it, so the process grew with the square
    /// of the pieces while the build held little.
    pub(crate) fn add(&mut self, vectors: Vec<(u64, u32)>, skips: Vec<u64>) {
        let mut new = vectors;
        new.sort_unstable();
        let mut old = self.prefixes.len();
        let mut next = new.len();
        self.prefixes.resize(old + next, (0, 0));
        for slot in (0..self.prefixes.len()).rev() {
            if next == 0 {
                break;
            }
            if old > 0 && self.prefixes[old - 1] > new[next - 1] {
                old -= 1;
                self.prefixes[slot] = self.prefixes[old];
            } else {
                next -= 1;
                self.prefixes[slot] = new[next];
            }
        }
        self.skips.extend(skips);
    }
}

/// Where a build copies vectors from, so a text it reads again is not sent to the service
/// again.
pub(crate) enum Previous<'a> {
    /// The index the build replaces, by the key of each text.
    Index { keys: Keys, vectors: Vectors<'a, SealedFiles> },
    /// The model's index of visits from v0.5, by the key it gave each url row's content.
    Visits(super::visits::VisitIndex),
}
impl<'a> Previous<'a> {
    pub(crate) fn load(
        files: &'a SealedFiles,
        index: &Manifest,
        cancel: &CancelToken,
    ) -> Result<Self> {
        Ok(Self::Index {
            keys: Keys::load(files, index, cancel)?,
            vectors: published(files, index),
        })
    }
    fn codes(&mut self, key: &[u8; 32], content_key: Option<u64>) -> Result<Option<Vec<u8>>> {
        match self {
            Self::Index { keys, vectors } => match keys.find(key, vectors)? {
                Some(n) => Ok(Some(vectors.codes(n)?.to_vec())),
                None => Ok(None),
            },
            Self::Visits(index) => match content_key {
                Some(content_key) => index.codes(content_key),
                None => Ok(None),
            },
        }
    }
    /// Texts read for it carry the key v0.5 gave their content.
    fn content_keys(&self) -> bool {
        matches!(self, Self::Visits(_))
    }
}

/// The vectors of an index's published pieces, by number.
pub(crate) fn published<'a>(files: &'a SealedFiles, index: &Manifest) -> Vectors<'a, SealedFiles> {
    Vectors::new(
        files,
        index.pieces.iter().map(|p| (p.name.as_str(), p.vectors)),
        index.generation.dimension,
    )
}

/// What a url row's entry becomes.
enum Next {
    Unchanged,
    Entry(u32),
    /// The vector the service gives this text, once it answered `after` texts of the piece.
    Embed {
        key: [u8; 32],
        after: u64,
    },
}
/// A url row read and not listed yet.
struct Row {
    url: i64,
    page: i64,
    before: u32,
    owner: Option<usize>,
    next: Next,
}
/// What the service answered for one text: its record, or `None` when it had nothing for it.
pub(crate) type Answer = ([u8; 32], Option<Vec<u8>>);

/// A piece being written.
pub(crate) struct Open<'a> {
    pub writer: PieceWriter<'a>,
    /// Its place in the manifest once published.
    number: usize,
    made: HashMap<[u8; 32], u32>,
    skips: Vec<u64>,
    listed: HashSet<i64>,
    /// Url rows read and not listed yet, in page order: each waits for every text of its page.
    pending: VecDeque<Row>,
    /// Texts the service is to answer, in the order they were read.
    waiting: VecDeque<Text>,
    /// Texts this piece gave the service to answer, and how many it answered.
    queued: u64,
    answered: u64,
    /// The last page listed.
    last: Option<i64>,
    pub stats: Stats,
    /// Pages and url rows with a vector: after minus before, over the url rows this piece lists.
    pub pages: i64,
    pub urls: i64,
    /// Entries of each earlier piece that this piece replaces.
    pub replaced: Vec<u64>,
}

impl<'a> Open<'a> {
    /// A piece after every vector and keyword search of `index`.
    pub(crate) fn new(files: &'a SealedFiles, index: &Manifest) -> Result<Self> {
        let n = index.pieces.len();
        Ok(Self {
            writer: PieceWriter::new(
                files,
                super::first_vector(index, n)?,
                super::first_query(index, n)?,
            )?,
            number: n,
            made: HashMap::new(),
            skips: Vec::new(),
            listed: HashSet::new(),
            pending: VecDeque::new(),
            waiting: VecDeque::new(),
            queued: 0,
            answered: 0,
            last: None,
            stats: Stats::default(),
            pages: 0,
            urls: 0,
            replaced: vec![0; n],
        })
    }
    /// Url rows listed so far.
    pub(crate) fn entries(&self) -> u64 {
        self.listed.len() as u64
    }
    /// The vectors and skipped texts it added, for the keys of the index it is published in.
    pub(crate) fn keys(&self) -> (Vec<(u64, u32)>, Vec<u64>) {
        (self.made.iter().map(|(k, n)| (prefix(k), *n)).collect(), self.skips.clone())
    }
    /// The last page listed whole: a build that ends now goes on after it.
    pub(crate) fn last(&self) -> Option<i64> {
        self.last
    }
    /// Texts read wait for the service.
    pub(crate) fn waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Reads `pages` (ascending, after every page read into this piece before) and decides the
    /// entry of each url row; a row whose text has no vector yet waits for the service's answer.
    /// `map` holds each url row's entry before.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn read(
        &mut self,
        vault: &crate::Vault,
        prompt: PromptProfile,
        format: &str,
        map: &UrlMap,
        keys: &Keys,
        vectors: &mut Vectors<'_, SealedFiles>,
        mut previous: Option<&mut Previous<'_>>,
        dimension: &mut usize,
        pages: &[i64],
    ) -> Result<()> {
        let began = Instant::now();
        let content_keys = previous.as_deref().is_some_and(Previous::content_keys);
        let rows = texts::read(vault, &prompt, format, pages, content_keys)?;
        self.stats.reading += began.elapsed();
        self.stats.read += rows.len() as u64;
        // A text twice in the pages is sent once: the rows after the first wait for its answer.
        let mut asked: HashMap<[u8; 32], u64> = HashMap::new();
        for row in rows {
            ensure!(!self.listed.contains(&row.url), "a url row read twice in one piece");
            let content_key = row.content_key;
            let (before, owner) = map.entry(row.url);
            let next = match row.text {
                None if before == NONE => Next::Unchanged,
                None => Next::Entry(NONE),
                Some(text) => {
                    if before < SKIPPED
                        && before < self.writer.first()
                        && vectors.key(before)? == text.key
                    {
                        Next::Unchanged
                    } else if keys.skipped(&text.key) || self.skips.contains(&prefix(&text.key)) {
                        if before == SKIPPED { Next::Unchanged } else { Next::Entry(SKIPPED) }
                    } else if let Some(&n) = self.made.get(&text.key) {
                        Next::Entry(n)
                    } else if let Some(n) = keys.find(&text.key, vectors)? {
                        self.stats.reused += 1;
                        Next::Entry(n)
                    } else if let Some(codes) = match previous.as_deref_mut() {
                        Some(p) => p.codes(&text.key, content_key)?,
                        None => None,
                    } {
                        ensure!(
                            *dimension == 0 || codes.len() == *dimension + 4,
                            "the semantic index copied from has vectors of another dimension"
                        );
                        *dimension = codes.len() - 4;
                        let n = self.writer.vector(&text.key, &codes)?;
                        self.made.insert(text.key, n);
                        self.stats.reused += 1;
                        Next::Entry(n)
                    } else {
                        let key = text.key;
                        let after = match asked.entry(key) {
                            Entry::Occupied(asked) => *asked.get(),
                            Entry::Vacant(asking) => {
                                self.queued += 1;
                                self.waiting.push_back(text);
                                *asking.insert(self.queued)
                            }
                        };
                        Next::Embed { key, after }
                    }
                }
            };
            self.pending.push_back(Row { url: row.url, page: row.page, before, owner, next });
        }
        Ok(())
    }

    /// Lists, in page order, each page read whose texts all have their answer, and counts how
    /// the pages and url rows with a vector change. A page is listed whole, so its count moves
    /// once. Returns how many pages it listed.
    pub(crate) fn list(&mut self, map: &mut UrlMap) -> Result<u64> {
        let mut listed = 0;
        while let Some(page) = self.pending.front().map(|row| row.page) {
            let rows = self.pending.iter().take_while(|row| row.page == page).count();
            let answered = self.pending.iter().take(rows).all(|row| match row.next {
                Next::Embed { after, .. } => after <= self.answered,
                Next::Unchanged | Next::Entry(_) => true,
            });
            if !answered {
                break;
            }
            let (mut had, mut has) = (false, false);
            for row in self.pending.drain(..rows) {
                let after = match row.next {
                    Next::Unchanged => row.before,
                    Next::Entry(n) => n,
                    Next::Embed { key, .. } => self.made.get(&key).copied().unwrap_or(SKIPPED),
                };
                if after != row.before {
                    self.writer.url(row.url, after)?;
                    self.listed.insert(row.url);
                    if let Some(owner) = row.owner {
                        self.replaced[owner] += 1;
                    }
                    map.set(row.url, after, self.number)?;
                }
                let (was, is) = (row.before < SKIPPED, after < SKIPPED);
                self.urls += i64::from(is) - i64::from(was);
                had |= was;
                has |= is;
            }
            self.pages += i64::from(has) - i64::from(had);
            self.last = Some(page);
            listed += 1;
        }
        Ok(listed)
    }

    /// The next texts to send: a batch, or what is left.
    pub(crate) fn next_batch(&mut self) -> Vec<Text> {
        let n = self.waiting.len().min(BATCH);
        self.waiting.drain(..n).collect()
    }

    /// Ask the service for `batch`, check the answer whole, then write its vectors. Returns what
    /// it answered, which the build keeps until a published piece holds it.
    pub(crate) async fn embed(
        &mut self,
        engine: &impl EmbeddingProvider,
        batch: &[Text],
        dimension: &mut usize,
        stop: &impl Fn() -> Result<()>,
    ) -> Result<Vec<Answer>> {
        let texts: Vec<String> = batch.iter().map(|t| t.body.clone()).collect();
        let records = self.request(engine, &texts, dimension, stop).await?;
        let mut answers = Vec::with_capacity(batch.len());
        for (text, record) in batch.iter().zip(records) {
            match &record {
                None => {
                    self.writer.skip(prefix(&text.key));
                    self.skips.push(prefix(&text.key));
                    self.stats.skipped += 1;
                }
                Some(record) => {
                    let n = self.writer.vector(&text.key, record)?;
                    self.made.insert(text.key, n);
                    self.stats.made += 1;
                }
            }
            answers.push((text.key, record));
        }
        self.answered += batch.len() as u64;
        Ok(answers)
    }

    /// Adds what the service answered for a text in a build that ended before a published piece
    /// held it, unless the index has the text already. Returns whether it added it.
    pub(crate) fn seed(
        &mut self,
        key: [u8; 32],
        record: Option<&[u8]>,
        keys: &Keys,
        vectors: &mut Vectors<'_, SealedFiles>,
    ) -> Result<bool> {
        if self.made.contains_key(&key)
            || keys.skipped(&key)
            || self.skips.contains(&prefix(&key))
            || keys.find(&key, vectors)?.is_some()
        {
            return Ok(false);
        }
        match record {
            None => {
                self.writer.skip(prefix(&key));
                self.skips.push(prefix(&key));
            }
            Some(record) => {
                let n = self.writer.vector(&key, record)?;
                self.made.insert(key, n);
            }
        }
        Ok(true)
    }

    /// The records of one batch as a piece stores them; `None` for a text the service returned
    /// nothing for (a zero vector). `stop` is asked while the service works: a build the person
    /// pauses does not wait for a service that holds its answer.
    pub(crate) async fn request(
        &mut self,
        engine: &impl EmbeddingProvider,
        texts: &[String],
        dimension: &mut usize,
        stop: &impl Fn() -> Result<()>,
    ) -> Result<Vec<Option<Vec<u8>>>> {
        let began = Instant::now();
        let call = async {
            engine
                .embed(texts, EmbeddingRole::Document)
                .await
                .map_err(|e| e.context(crate::AiRefusal::ServiceUnavailable))
        };
        let vectors = crate::ai::control::await_or_stop(stop, call).await?;
        self.stats.service += began.elapsed();
        ensure!(vectors.len() == texts.len(), "embedding service returned a different batch size");
        for v in &vectors {
            if *dimension == 0 {
                *dimension = v.len();
            }
            ensure!(
                *dimension > 0 && v.len() == *dimension && v.iter().all(|n| n.is_finite()),
                "invalid page embedding"
            );
        }
        Ok(vectors
            .into_iter()
            .map(|v| (!v.iter().all(|n| *n == 0.)).then(|| quantized(v)))
            .collect())
    }

    /// Adds a keyword search's vector, or remembers that the service returned nothing for it.
    pub(crate) fn query(&mut self, key: &[u8; 32], record: Option<Vec<u8>>) -> Result<()> {
        match record {
            Some(record) => {
                self.writer.query(key, &record)?;
            }
            None => {
                self.writer.skip(prefix(key));
                self.skips.push(prefix(key));
            }
        }
        Ok(())
    }
}

/// A unit vector's scale and int8 codes, as a piece stores them.
pub(crate) fn quantized(v: Vec<f32>) -> Vec<u8> {
    let norm = v.iter().map(|n| n * n).sum::<f32>().sqrt();
    let unit: Vec<f32> = if norm > 0. { v.into_iter().map(|n| n / norm).collect() } else { v };
    let vector = quantize_int8(&unit);
    let mut record = Vec::with_capacity(unit.len() + 4);
    record.extend_from_slice(&vector.scale.to_le_bytes());
    record.extend(vector.codes.into_iter().map(|c| c as u8));
    record
}
