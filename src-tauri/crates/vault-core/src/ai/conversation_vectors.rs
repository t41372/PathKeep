//! Responsibilities: the semantic index of Agent conversations — passage vectors made with the
//! browsing model selector, batch validation and int8 scorer, kept in the Agent archive's keyed
//! search directory; how a build adds what changed; how a search ranks every passage.
//! Not responsible for: reading passages (`agent_history::chats::passages`), when a build runs
//! or who may start one (`vault-worker` `data_kinds::semantic`), paging a ranking.
//!
//! The index is the list of immutable pieces `current` names. A piece adds vectors, numbered
//! after the pieces before it, and the passages of the conversation versions it read, each
//! pointing at a vector of its own piece or an earlier one. A build reads only the versions no
//! piece holds yet, and finds the texts it already has among the vectors that earlier versions
//! of the same conversations point at. A version replaced, put in the trash or no longer the
//! current session stays in its piece, listed as dead, until a merge drops it (`merge::plan`
//! says when). So an update writes about what changed, and merging adds a small multiple of
//! that over time (`archive-compatibility.md`).
mod merge;
mod pass;
mod pieces;
mod reuse;
use super::piece_files::{self, publication_name, valid_piece_name as valid_name};
use super::{EmbeddingProvider, EmbeddingRole, int8::scaled_dot};
use crate::AiProviderRuntime;
use agent_history::{Archive, search::SemanticFiles};
use anyhow::{Context, Result, ensure};
use pieces::PieceWriter;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fmt, fs,
    sync::RwLock,
    time::{Duration, Instant},
};
use vault_store::CancelToken;

use agent_history::chats::passages::RecordAddress;
/// The format with pieces; format 1 kept one directory per generation.
const FORMAT: u32 = 2;
/// Texts per embedding request.
const BATCH: usize = 64;
static SWITCH: RwLock<()> = RwLock::new(());

/// The published index as status and searches see it.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Generation {
    #[serde(default)]
    reader_instance: String,
    /// Names this publication: a ranking or a cursor made from another one is stale.
    pub generation: String,
    pub provider: String,
    pub model: String,
    endpoint: String,
    pub projection: i64,
    pub marks: i64,
    /// Passages searches read.
    pub passages: u64,
    /// Vectors kept, one per text, some of them used only by passages no longer read until
    /// the next merge.
    pub vectors: u64,
    /// Vectors the last build took from what was there instead of the embedding service.
    #[serde(default)]
    pub reused_vectors: u64,
    dimension: usize,
    pub built_at: i64,
}
/// What `current` holds.
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    #[serde(default)]
    format: u32,
    #[serde(flatten)]
    generation: Generation,
    #[serde(default)]
    pieces: Vec<Piece>,
    /// Versions the pieces hold that searches no longer read, ascending.
    #[serde(default)]
    dead: Vec<i64>,
    /// Format 1: the number of `vectors-N` pages in the directory `generation` names.
    #[serde(default, skip_serializing)]
    vector_pages: u32,
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Piece {
    /// Its directory under `semantic/`.
    name: String,
    vectors: u32,
    passages: u64,
    projections: u32,
}
/// The manifest on disk, whatever list of conversations or format it was made for. One whose
/// content cannot be decoded, parsed or trusted counts as none, so status, updates and the
/// build agree that the index is built again. Failing to read it is an error instead: that
/// says nothing about the index, and rebuilding because of it would throw the index away.
fn stored(files: &SemanticFiles) -> Result<Option<Manifest>> {
    Ok(current_bytes(files)?.as_deref().and_then(parse))
}
/// What `current` holds once decoded, or none. A publication replaces it only if it still
/// holds what the build read: a merge, or an update that changed only the clocks the index
/// records, publishes under the same name, so the name cannot tell.
fn current_bytes(files: &SemanticFiles) -> Result<Option<Vec<u8>>> {
    if !files.path().join("current").try_exists()? {
        return Ok(None);
    }
    match files.read(None, "current") {
        Ok(bytes) => Ok(Some(bytes)),
        Err(agent_history::Error::Integrity(why)) => Ok(unreadable(&why)),
        Err(e) => Err(e.into()),
    }
}
fn parse(bytes: &[u8]) -> Option<Manifest> {
    match serde_json::from_slice::<Manifest>(bytes) {
        Ok(m)
            if valid_name(&m.generation.generation)
                && m.pieces.iter().all(|p| valid_name(&p.name)) =>
        {
            Some(m)
        }
        Ok(_) => unreadable("invalid generation name"),
        Err(e) => unreadable(&e.to_string()),
    }
}
fn unreadable<T>(why: &str) -> Option<T> {
    eprintln!("The Agent semantic index cannot be read ({why}); it will be built again");
    None
}
/// The manifest searches may use: this format, made for this archive's list of conversations.
fn manifest(files: &SemanticFiles) -> Result<Option<Manifest>> {
    Ok(stored(files)?
        .filter(|m| m.format == FORMAT && m.generation.reader_instance == files.reader_instance()))
}
pub fn current(a: &Archive) -> Result<Option<Generation>> {
    let _lock = SWITCH.read().unwrap();
    Ok(manifest(&a.semantic_files(&Default::default())?)?.map(|m| m.generation))
}
/// Size of the manifest and every piece directory on disk, including encryption: the
/// published pieces, retired ones not yet removed, and what a stopped build left.
#[derive(PartialEq, Eq)]
pub struct KeptIndex {
    /// The manifest can name a model that no longer serves after a switch.
    pub generation: Option<Generation>,
    pub bytes: u64,
    stamp: u64,
}
fn kept(files: &impl piece_files::PieceFiles) -> Result<KeptIndex> {
    let mut dirs = piece_files::directories(files.path())?;
    dirs.sort_unstable();
    let paths = std::iter::once(files.path().join("current"))
        .chain(dirs.into_iter().map(|name| files.path().join(name)));
    let (bytes, stamp) = piece_files::inventory(paths)?;
    // An unreadable manifest is still on disk, and freeing must reach it.
    let generation = if files.path().join("current").try_exists()? {
        files.read(None, "current").ok().as_deref().and_then(parse).map(|m| m.generation)
    } else {
        None
    };
    Ok(KeptIndex { generation, bytes, stamp })
}
pub fn kept_index(a: &Archive) -> Result<KeptIndex> {
    let _lock = SWITCH.read().unwrap();
    kept(&a.semantic_files(&Default::default())?)
}

/// Read just the publication for Settings. A conversation store awaiting repair must not
/// hide browsing indexes, and opening this list must not recover or start conversation work.
pub fn review_index(v: &crate::Vault) -> Option<KeptIndex> {
    v.conversation_availability().ok()?;
    let resources = v.agent_history_resources();
    let root = resources.search_path;
    let semantic = root.join("semantic");
    for dir in [root.parent()?, root.as_path(), semantic.as_path()] {
        if !fs::symlink_metadata(dir).ok()?.is_dir() {
            return None;
        }
    }
    let files =
        vault_crypto::SealedFiles::new(semantic, resources.search_key.map(std::sync::Arc::new));
    let _lock = SWITCH.read().unwrap();
    kept(&files).ok().filter(|k| k.bytes > 0)
}

/// Remove only the index whose size the user confirmed, under the publication lock.
pub fn free_kept_index(a: &Archive, expected: &KeptIndex) -> Result<bool> {
    let _lock = SWITCH.write().unwrap();
    let files = a.semantic_files(&Default::default())?;
    if kept(&files)? != *expected {
        return Ok(false);
    }
    let current = files.path().join("current");
    if current.try_exists()? {
        fs::remove_file(current)?;
    }
    for name in piece_files::directories(files.path())? {
        fs::remove_dir_all(files.path().join(name))?;
    }
    Ok(true)
}
fn endpoint(config: &crate::AiProviderConfig) -> String {
    crate::utils::sha256_hex(
        &serde_json::to_vec(&("authored-spans-v1", &config.base_url, config.dimensions))
            .expect("scalar provider metadata"),
    )
}
impl Generation {
    pub fn matches(&self, r: &AiProviderRuntime) -> bool {
        self.matches_config(&r.config)
    }
    pub fn matches_config(&self, config: &crate::AiProviderConfig) -> bool {
        self.provider == config.id
            && self.model == config.default_model
            && self.endpoint == endpoint(config)
    }
}
fn key(text: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes()).into()
}
/// Groups the versions of one conversation, whose texts an update looks for first.
fn conversation_key(id: &str) -> [u8; 8] {
    key(id)[..8].try_into().unwrap()
}
pub struct RankedPassage {
    pub record: RecordAddress,
    pub chunk: u32,
    pub score: f32,
    index: u32,
}
pub struct Ranking {
    pub query_digest: String,
    pub generation: Generation,
    pub hits: Vec<RankedPassage>,
    keys: Vec<[u8; 32]>,
}
impl Ranking {
    pub fn matches(&self, hit: &RankedPassage, text: &str) -> bool {
        key(text) == self.keys[hit.index as usize]
    }
}
struct EmbeddingCall(CancelToken);
impl super::AiRunControl for EmbeddingCall {
    fn checkpoint(&self, detail: &str) -> Result<()> {
        self.0.check().map_err(|_| super::AiRunCancelled::new(detail).into())
    }
}
/// One embedding request that a cancel stops.
pub(super) async fn request(
    engine: &impl EmbeddingProvider,
    texts: &[String],
    role: EmbeddingRole,
    cancel: &CancelToken,
) -> Result<Vec<Vec<f32>>> {
    let control: std::sync::Arc<dyn super::AiRunControl> =
        std::sync::Arc::new(EmbeddingCall(cancel.clone()));
    super::control::await_with_ai_cancellation(
        Some(&control),
        "Agent embedding cancelled",
        engine.embed(texts, role),
    )
    .await
    .map_err(|e| {
        if cancel.check().is_err() {
            anyhow::Error::new(vault_store::Error::cancelled())
        } else {
            e.context(crate::AiRefusal::ServiceUnavailable)
        }
    })
}

/// What a build did and where its time went, for one log line: an update that takes long
/// says whether reading the conversations, the embedding service or writing took it.
pub struct BuildReport {
    started: Instant,
    kind: &'static str,
    passages: u64,
    made: u64,
    reused: u64,
    reading: Duration,
    service: Duration,
    written: u64,
    merged: Option<usize>,
}
impl fmt::Display for BuildReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} in {} ms: {} passages read in {} ms, {} vectors from the embedding service in \
             {} ms, {} kept from before, {:.1} MiB written",
            self.kind,
            self.started.elapsed().as_millis(),
            self.passages,
            self.reading.as_millis(),
            self.made,
            self.service.as_millis(),
            self.reused,
            self.written as f64 / (1024. * 1024.),
        )?;
        match self.merged {
            Some(0) => write!(f, ", every piece merged"),
            Some(n) => write!(f, ", pieces from {n} merged"),
            None => Ok(()),
        }
    }
}
/// The published index and how its build went.
pub struct Built {
    pub generation: Generation,
    pub report: BuildReport,
}

/// Brings the index up to date with the conversations: an update when the index on disk was
/// made with this model for this archive's list of conversations, a first build otherwise.
pub async fn build(
    archive: &Archive,
    r: &AiProviderRuntime,
    engine: &impl EmbeddingProvider,
    cancel: &CancelToken,
    checkpoint: impl Fn() -> Result<()>,
    mut progress: impl FnMut(u64, u64),
    mut published: impl FnMut(&Generation),
) -> Result<Built> {
    let mut report = BuildReport {
        started: Instant::now(),
        kind: "first build",
        passages: 0,
        made: 0,
        reused: 0,
        reading: Duration::ZERO,
        service: Duration::ZERO,
        written: 0,
        merged: None,
    };
    checkpoint()?;
    let files = archive.semantic_files(cancel)?;
    fs::create_dir_all(files.path())?;
    let projection = archive.projection_generation()?;
    let marks = archive.search_marks_generation()?;
    let versions: Vec<(i64, [u8; 8])> = archive
        .embedding_versions()?
        .into_iter()
        .map(|v| (v.projection, conversation_key(&v.conversation_id)))
        .collect();
    let before = {
        let _lock = SWITCH.read().unwrap();
        current_bytes(&files)?
    };
    let stored = before.as_deref().and_then(parse);
    let made_here = |m: &Manifest| {
        m.generation.matches(r)
            && m.format == FORMAT
            && m.generation.reader_instance == files.reader_instance()
    };
    let mut index = match stored {
        Some(m) if made_here(&m) => m,
        other => {
            // Vectors of the same model are found by text, whatever the index was made for.
            let previous = match other.as_ref().filter(|m| m.generation.matches(r)) {
                Some(m) => reuse::Previous::load(&files, m, cancel)?,
                None => reuse::Previous::none(&files),
            };
            let dimension = previous.dimension();
            let pass = pass::Pass {
                versions,
                first: 0,
                dimension,
                earlier: pass::Earlier::Copy(previous),
            };
            let (writer, stats, dimension) =
                pass::run(archive, &files, engine, cancel, &checkpoint, &mut progress, pass)
                    .await?;
            account(&mut report, &stats);
            let mut index = Manifest {
                format: FORMAT,
                generation: Generation {
                    reader_instance: files.reader_instance().to_owned(),
                    generation: String::new(),
                    provider: r.config.id.clone(),
                    model: r.config.default_model.clone(),
                    endpoint: endpoint(&r.config),
                    projection,
                    marks,
                    passages: 0,
                    vectors: 0,
                    reused_vectors: stats.reused,
                    dimension,
                    built_at: 0,
                },
                pieces: Vec::new(),
                dead: Vec::new(),
                vector_pages: 0,
            };
            let mut directories = Vec::new();
            let written = finish(&files, writer, &mut report)?;
            if let Some((piece, entries, _)) = &written {
                index.pieces.push(piece.clone());
                directories.push(entries.clone());
            }
            publish(
                &files,
                before.as_deref(),
                &mut index,
                &directories,
                written,
                Naming::New,
                &mut report,
                cancel,
                &checkpoint,
            )?;
            published(&index.generation);
            return Ok(Built { generation: index.generation, report });
        }
    };

    report.kind = "update";
    let mut directories =
        index.pieces.iter().map(|p| pieces::directory(&files, p)).collect::<Result<Vec<_>>>()?;
    let wanted: HashSet<i64> = versions.iter().map(|v| v.0).collect();
    let held: HashSet<i64> = directories.iter().flatten().map(|e| e.projection).collect();
    let new: Vec<(i64, [u8; 8])> = versions.into_iter().filter(|v| !held.contains(&v.0)).collect();
    let mut dead: Vec<i64> = held.iter().copied().filter(|p| !wanted.contains(p)).collect();
    dead.sort_unstable();
    if new.is_empty()
        && dead == index.dead
        && index.generation.projection == projection
        && index.generation.marks == marks
    {
        report.kind = "nothing to update";
        return Ok(Built { generation: index.generation, report });
    }
    let mut written = None;
    index.generation.reused_vectors = 0;
    if !new.is_empty() {
        let affected: HashSet<[u8; 8]> = new.iter().map(|v| v.1).collect();
        let began = Instant::now();
        let found = pass::in_place(&files, &index, &directories, &affected, cancel)?;
        report.reading += began.elapsed();
        let first = index
            .pieces
            .iter()
            .try_fold(0u32, |sum, p| sum.checked_add(p.vectors))
            .context("too many Agent semantic vectors")?;
        let pass = pass::Pass {
            versions: new,
            first,
            dimension: index.generation.dimension,
            earlier: pass::Earlier::InPlace(found),
        };
        let (writer, stats, dimension) =
            pass::run(archive, &files, engine, cancel, &checkpoint, &mut progress, pass).await?;
        account(&mut report, &stats);
        index.generation.dimension = dimension;
        index.generation.reused_vectors = stats.reused;
        written = finish(&files, writer, &mut report)?;
    }
    let wrote = written.is_some();
    // Searches read the same passages when nothing was added and no version stopped being
    // read: a star, a new title or a newer list of conversations changes only the clocks the
    // index records, and the publication keeps its name.
    let naming = if wrote || dead != index.dead { Naming::New } else { Naming::Kept };
    if let Some((piece, entries, _)) = &written {
        index.pieces.push(piece.clone());
        directories.push(entries.clone());
    }
    index.dead = dead;
    index.generation.projection = projection;
    index.generation.marks = marks;
    let before = publish(
        &files,
        before.as_deref(),
        &mut index,
        &directories,
        written,
        naming,
        &mut report,
        cancel,
        &checkpoint,
    )?;
    published(&index.generation);

    let end = index.pieces.len() - usize::from(wrote);
    let Some(plan) = merge::plan(&index, &directories, end) else {
        return Ok(Built { generation: index.generation, report });
    };
    let (from, to) = match plan {
        merge::Plan::Full => (0, index.pieces.len()),
        merge::Plan::Range { from, to } => (from, to),
    };
    let writer = merge::merge(&files, &index, &directories, &plan, cancel, &checkpoint)?;
    let merged = finish(&files, writer, &mut report)?;
    let (piece, entries) = match &merged {
        Some((piece, entries, _)) => (vec![piece.clone()], vec![entries.clone()]),
        None => (Vec::new(), Vec::new()),
    };
    index.pieces.splice(from..to, piece);
    directories.splice(from..to, entries);
    let held: HashSet<i64> = directories.iter().flatten().map(|e| e.projection).collect();
    index.dead.retain(|p| held.contains(p));
    report.merged = Some(from);
    publish(
        &files,
        Some(before.as_slice()),
        &mut index,
        &directories,
        merged,
        Naming::Kept,
        &mut report,
        cancel,
        &checkpoint,
    )?;
    published(&index.generation);
    Ok(Built { generation: index.generation, report })
}
fn account(report: &mut BuildReport, stats: &pass::Stats) {
    report.passages += stats.passages;
    report.made += stats.made;
    report.reused += stats.reused;
    report.reading += stats.reading;
    report.service += stats.service;
}
/// A written piece, its directory, and the private directory it stays in until published.
type Written = (Piece, Vec<pieces::Entry>, tempfile::TempDir);
fn finish(
    files: &SemanticFiles,
    writer: PieceWriter<'_>,
    report: &mut BuildReport,
) -> Result<Option<Written>> {
    let Some((piece, dir)) = writer.finish()? else { return Ok(None) };
    report.written += piece_files::bytes(dir.path())?;
    let entries = pieces::directory(files, &piece)?;
    Ok(Some((piece, entries, dir)))
}
/// What a publication is called: a new name and time, or the name and time of the
/// publication a merge compacts. A merge holds the same passages with the same scores, so
/// rankings, cursors and "a newer index" made from that publication stay right.
#[derive(Clone, Copy)]
enum Naming {
    New,
    Kept,
}
/// Replace `current` with `next` if it still holds `before`, then remove every piece
/// directory `next` does not name. Returns what `current` holds now.
#[allow(clippy::too_many_arguments)]
fn publish(
    files: &SemanticFiles,
    before: Option<&[u8]>,
    next: &mut Manifest,
    directories: &[Vec<pieces::Entry>],
    written: Option<Written>,
    naming: Naming,
    report: &mut BuildReport,
    cancel: &CancelToken,
    checkpoint: &impl Fn() -> Result<()>,
) -> Result<Vec<u8>> {
    // A pause waits here, before the lock: searches never wait for a paused build.
    checkpoint()?;
    let dead: HashSet<i64> = next.dead.iter().copied().collect();
    next.generation.passages = directories
        .iter()
        .flatten()
        .filter(|e| !dead.contains(&e.projection))
        .map(|e| e.passages)
        .sum();
    next.generation.vectors = next.pieces.iter().map(|p| u64::from(p.vectors)).sum();
    if let Naming::New = naming {
        next.generation.generation = publication_name()?;
        next.generation.built_at = chrono::Utc::now().timestamp_millis();
    }
    let manifest = serde_json::to_vec(&*next)?;
    let _lock = SWITCH.write().unwrap();
    // Searches hold the lock while they score: a cancel accepted while this waited for them
    // stops the switch.
    cancel.check()?;
    ensure!(
        current_bytes(files)?.as_deref() == before,
        "the Agent semantic index changed during its build"
    );
    // Kept before the write: the write can fail after its rename put the new manifest in
    // place (the directory sync), and the piece that manifest names must still be there.
    let staged = written.map(|(piece, _, dir)| (piece.name, dir.keep()));
    if let Err(error) = files.write(None, "current", &manifest) {
        // Removed only when the manifest on disk can be read and does not name it. Otherwise
        // the next publication's sweep, or freeing the index, removes it.
        if let Some((name, path)) = staged
            && let Ok(Some(m)) = stored(files)
            && !m.pieces.iter().any(|p| p.name == name)
        {
            let _ = fs::remove_dir_all(path);
        }
        return Err(error.into());
    }
    piece_files::sweep(files.path(), next.pieces.iter().map(|p| p.name.as_str()));
    // Written too, every time: its list of trashed conversations grows apart from the change.
    report.written += fs::metadata(files.path().join("current")).map_or(0, |m| m.len());
    Ok(manifest)
}

pub async fn rank(
    archive: &Archive,
    r: &AiProviderRuntime,
    engine: &impl EmbeddingProvider,
    query: &str,
    cancel: &CancelToken,
    check: impl Fn() -> Result<()>,
) -> Result<Ranking> {
    check()?;
    cancel.check()?;
    let files = archive.semantic_files(cancel)?;
    let initial = current(archive)?.context("agent-semantic-index-not-ready")?;
    ensure!(initial.matches(r), "agent-semantic-index-not-ready");
    if initial.vectors == 0 {
        return Ok(Ranking {
            query_digest: String::new(),
            generation: initial,
            hits: vec![],
            keys: vec![],
        });
    }
    let mut query = request(engine, &[query.into()], EmbeddingRole::Query, cancel)
        .await?
        .pop()
        .context("missing query vector")?;
    check()?;
    cancel.check()?;
    let _lock = SWITCH.read().unwrap();
    let m = manifest(&files)?.context("agent-semantic-index-not-ready")?;
    if m.generation.generation != initial.generation {
        return Err(agent_history::Error::StaleCursor.into());
    }
    let dimension = m.generation.dimension;
    ensure!(
        dimension == query.len() && query.iter().all(|n| n.is_finite()),
        "query vector does not match serving index"
    );
    let norm = query.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 0. {
        for n in &mut query {
            *n /= norm;
        }
    }
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for coordinate in &query {
        digest.update(coordinate.to_bits().to_le_bytes());
    }
    let query_digest = hex::encode(digest.finalize());
    let mut keys: Vec<[u8; 32]> = Vec::with_capacity(m.generation.vectors as usize);
    let mut scores = Vec::with_capacity(m.generation.vectors as usize);
    for piece in m.pieces.iter().filter(|p| p.vectors > 0) {
        let n = u64::from(piece.vectors);
        let codes = pieces::codes(dimension);
        pieces::each_page(&files, &piece.name, codes, n, |data| {
            cancel.check()?;
            for record in data.chunks_exact(dimension + 4) {
                let scale = f32::from_le_bytes(record[..4].try_into()?);
                scores.push(scaled_dot(&query, &record[4..], scale));
            }
            Ok(())
        })?;
        pieces::each_page(&files, &piece.name, pieces::KEYS, n, |data| {
            cancel.check()?;
            for key in data.chunks_exact(32) {
                keys.push(key.try_into()?);
            }
            Ok(())
        })?;
    }
    ensure!(keys.len() == scores.len(), "incomplete Agent semantic vectors");
    let dead: HashSet<i64> = m.dead.iter().copied().collect();
    let mut hits = Vec::with_capacity(m.generation.passages as usize);
    // Passages arrive version by version: look each version up once.
    let mut last: Option<(i64, bool)> = None;
    for piece in &m.pieces {
        pieces::each_address(&files, piece, |(projection, ordinal, chunk, index)| {
            let read = match last {
                Some((p, read)) if p == projection => read,
                _ => {
                    cancel.check()?;
                    let read = !dead.contains(&projection);
                    last = Some((projection, read));
                    read
                }
            };
            if read {
                let score = *scores.get(index as usize).context("missing passage vector")?;
                hits.push(RankedPassage {
                    record: RecordAddress { projection, ordinal },
                    chunk,
                    index,
                    score,
                });
            }
            Ok(())
        })?;
    }
    drop(_lock);
    hits.sort_unstable_by(|a, b| {
        b.score.total_cmp(&a.score).then_with(|| (a.record, a.chunk).cmp(&(b.record, b.chunk)))
    });
    cancel.check()?;
    Ok(Ranking { generation: m.generation, hits, keys, query_digest })
}
