//! Responsibilities: the semantic index of browsing history. One vector per text of a url row
//! (a page as one browser profile has it: its address, that profile's title, the page's best
//! enrichment), made with the chosen embedding model and kept in pieces under the archive's
//! `derived/semantic-index/`, sealed with the archive's key when the archive is encrypted.
//! How a first build fills it page by page, how an update reads only the pages the archive's
//! and Intelligence's change feeds name after the positions it stored, when pieces merge, and
//! what searches read: the vector of each url row, every vector's score.
//! Not responsible for: when a build runs or who may start one (`ai_queue`, the worker), the
//! ledger rows that say which index serves (`native_ledger`), turning scores into results
//! (`search_ranking` and the other readers).
//!
//! Each embedding model has a directory of its own. `current` names the pieces searches read;
//! a rebuild of the same model fills `building` beside it, and replaces `current` when it is
//! done. A piece adds vectors, numbered after the pieces before it, and lists url rows, each
//! with the vector of its text, or none. A url row reads the entry of the last piece that
//! lists it; an update writes a piece with the url rows whose text changed, finding a text
//! already embedded by its key, so a page visited again costs nothing and a text seen before
//! is not sent again. See `docs/architecture/semantic-index-control.md`.
mod answers;
mod build;
mod feeds;
mod map;
mod merge;
mod pass;
mod pieces;
mod queries;
mod removal;
mod score;
#[cfg(test)]
mod tests;
mod texts;
mod visits;

pub use build::{
    BuildReport, Built, Options, Phase, Progress, build, clear, discard_rebuild, remove_others,
};
pub(crate) use feeds::{Positions, moved_on};
pub(crate) use map::UrlMap;
/// Names the keyword searches Insights holds now: readers cache what they read of them until it
/// changes.
pub(crate) use queries::stamp as searches_stamp;
pub use removal::{
    KeptIndex, RemovalRefusal, ReviewedIndex, delete_indexes, free_browsing_index,
    kept_browsing_index, review_indexes,
};
pub(crate) use removal::{bytes_for_older_version, remove_for_older_version};
pub use score::{Opened, Serving, Stale, Unservable};
pub(crate) use visits::remove_others as remove_other_visit_indexes;

use super::piece_files::{self, publication_name, valid_piece_name};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, sync::RwLock};
use vault_crypto::{SealedFileError, SealedFiles};
use vault_store::CancelToken;

/// Changes with what a manifest holds; a manifest of another format is built again.
const FORMAT: u32 = 1;
/// Texts per embedding request.
const BATCH: usize = 64;
/// Pages read at once.
const PAGES: usize = 512;
/// Url rows a piece of a first build holds before it is published, so a build that stops
/// keeps what it embedded.
const FILL_PIECE: u64 = 65_536;
/// The text format of keyword searches, whose vectors read the normalized words alone.
const QUERY_FORMAT: &str = "normalized-query-v1";
/// The manifests searches read and a rebuild writes.
const CURRENT: &str = "current";
const BUILDING: &str = "building";
static SWITCH: RwLock<()> = RwLock::new(());

/// The published index as status and searches see it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Generation {
    /// Names this publication: scores and cursors made from another one are stale.
    pub publication: String,
    /// Names the vectors themselves: kept through updates and merges, new whenever a build
    /// reads every page into a new index (first build, rebuild, check of every page, another
    /// model or text format). A text keeps its vector while the lineage stays, so a cache that
    /// depends on which vectors its texts and searches read, not on their numbers, keys on this
    /// rather than on the publication.
    pub lineage: String,
    pub provider: String,
    pub model: String,
    endpoint: String,
    /// The text format its vectors read (`embedding_prompt::embedded_text_tag`).
    pub text_format: String,
    pub dimension: usize,
    /// Pages with a url row whose text has a vector.
    pub pages: u64,
    /// Url rows whose text has a vector.
    pub urls: u64,
    /// Vectors kept, one per text; some only replaced url rows read, until a merge.
    pub vectors: u64,
    /// Keyword searches with a vector.
    pub queries: u64,
    /// Every page was read once: no first build is under way.
    pub complete: bool,
    pub built_at: i64,
}
/// What a manifest holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    format: u32,
    #[serde(flatten)]
    generation: Generation,
    /// Where both change feeds were when the pages this index holds were last read.
    positions: Positions,
    /// A first build: the last page it read, and where the feeds were when it started.
    #[serde(default)]
    fill: Option<Fill>,
    /// The Insights generations, and the newest search of each, that the index read its keyword
    /// searches from (`queries::stamp`).
    #[serde(default)]
    searches: String,
    pieces: Vec<Piece>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fill {
    /// The last page read.
    through: i64,
    /// Where both feeds were before the first page was read: what changed after that is read
    /// again once every page was.
    from: Positions,
    /// Vectors of the published index may be copied: the build checks every page again
    /// because the archive was replaced. A rebuild the user asked for makes every vector again.
    reuse: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Piece {
    /// Its directory.
    name: String,
    vectors: u32,
    urls: u64,
    skips: u32,
    queries: u32,
    /// Its entries that later pieces replaced, which a merge leaves out.
    #[serde(default)]
    replaced: u64,
}

/// The directory of every model's index.
pub(crate) fn root(vault: &crate::Vault) -> PathBuf {
    vault.paths().artifact_path(vault_layout::ArtifactId::SemanticIndex)
}
/// The files of one model's index, sealed when the archive is encrypted.
pub(crate) fn files(vault: &crate::Vault, provider: &str, model: &str) -> SealedFiles {
    files_at(vault, root(vault).join(crate::ai_sidecar::provider_table_name(provider, model)))
}

fn files_at(vault: &crate::Vault, dir: PathBuf) -> SealedFiles {
    let key = vault.data_key().map(|key| {
        std::sync::Arc::new(key.derive(vault_crypto::KeyPurpose::BrowsingSemanticIndex))
    });
    SealedFiles::new(dir, key)
}

/// The bytes of a manifest, or none. One that cannot be decoded counts as none, so the index
/// is built again; failing to read it is an error, which says nothing about the index.
fn manifest_bytes(files: &SealedFiles, name: &str) -> Result<Option<Vec<u8>>> {
    if !files.path().join(name).try_exists()? {
        return Ok(None);
    }
    match files.read(None, name) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(SealedFileError::Damaged(why)) => Ok(unreadable(&why)),
        Err(SealedFileError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(SealedFileError::Io(e)) => Err(e.into()),
    }
}
fn parse(bytes: &[u8]) -> Option<Manifest> {
    match serde_json::from_slice::<Manifest>(bytes) {
        Ok(m) if m.format != FORMAT => unreadable("another format"),
        Ok(m)
            if valid_piece_name(&m.generation.publication)
                && valid_piece_name(&m.generation.lineage)
                && m.pieces.iter().all(|p| valid_piece_name(&p.name)) =>
        {
            Some(m)
        }
        Ok(_) => unreadable("invalid piece name"),
        Err(e) => unreadable(&e.to_string()),
    }
}
fn unreadable<T>(why: &str) -> Option<T> {
    eprintln!("The browsing semantic index cannot be read ({why}); it will be built again");
    None
}
fn stored(files: &SealedFiles, name: &str) -> Result<Option<Manifest>> {
    Ok(manifest_bytes(files, name)?.as_deref().and_then(parse))
}

/// The published index of one model, if any.
pub fn current(vault: &crate::Vault, provider: &str, model: &str) -> Result<Option<Generation>> {
    let _lock = SWITCH.read().unwrap();
    Ok(stored(&files(vault, provider, model), CURRENT)?.map(|m| m.generation))
}

/// Where a model's published index read the feeds to, if one is published.
pub(crate) fn read_to(
    vault: &crate::Vault,
    provider: &str,
    model: &str,
) -> Result<Option<Positions>> {
    let _lock = SWITCH.read().unwrap();
    Ok(stored(&files(vault, provider, model), CURRENT)?.map(|m| m.positions))
}

/// How a model's published index stands against the archive now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freshness {
    /// It was read from another archive (restored or moved in): it serves nothing until the
    /// check of every page takes its place.
    OtherArchive,
    /// It read every change both feeds hold.
    Current,
    /// Changes came in after it read the feeds: in the archive's pages when `archive`, else
    /// only in the readable texts of pages.
    Behind { archive: bool },
}

/// A model's published index and where it stands against the feeds, if one is published.
pub fn published(
    vault: &crate::Vault,
    provider: &str,
    model: &str,
) -> Result<Option<(Generation, Freshness)>> {
    let manifest = {
        let _lock = SWITCH.read().unwrap();
        stored(&files(vault, provider, model), CURRENT)?
    };
    let Some(manifest) = manifest else { return Ok(None) };
    let now = feeds::heads(vault)?;
    let read = &manifest.positions;
    let freshness = if read.archive.origin != now.archive.origin {
        Freshness::OtherArchive
    } else if read.archive != now.archive {
        Freshness::Behind { archive: true }
    } else if read.intelligence != now.intelligence {
        Freshness::Behind { archive: false }
    } else {
        Freshness::Current
    };
    Ok(Some((manifest.generation, freshness)))
}

/// Whether an update of a model's index would find anything to read: it has no complete index,
/// either feed moved past what the index read, or Insights holds keyword searches it did not
/// read. An update after a backup that brought nothing is not asked for,
/// since it would read and publish nothing and still run.
pub(crate) fn has_work(vault: &crate::Vault, provider: &str, model: &str) -> Result<bool> {
    let manifest = {
        let _lock = SWITCH.read().unwrap();
        stored(&files(vault, provider, model), CURRENT)?
    };
    let Some(manifest) = manifest else { return Ok(true) };
    Ok(!manifest.generation.complete
        || manifest.positions != feeds::heads(vault)?
        || manifest.searches != queries::stamp(vault)?)
}

/// Whether the index of visits v0.5 left for a model can be copied from, so that the model's
/// first build sends only the texts that index lacks. Every search asks this while such an index
/// is there (`semantic_index::load_state`): a file that can't be read must not fail it.
pub(crate) fn copies_visits(vault: &crate::Vault, provider: &str, model: &str) -> bool {
    visits::copyable(vault, provider, model, &super::embedding_prompt::embedded_text_tag(model))
}

/// Why a model's published index is behind the archive, as search notes and Settings say it. A
/// first build under way is not behind: it is being built. An index read from another archive
/// serves nothing; searches say that on their own.
pub fn staleness(
    generation: &Generation,
    freshness: Freshness,
) -> Option<crate::AiSemanticStaleness> {
    use crate::AiSemanticStaleness::{Enrichment, TextFormat, Watermark};
    if generation.text_format != super::embedding_prompt::embedded_text_tag(&generation.model) {
        return Some(TextFormat);
    }
    if !generation.complete {
        return None;
    }
    match freshness {
        Freshness::OtherArchive | Freshness::Behind { archive: true } => Some(Watermark),
        Freshness::Behind { archive: false } => Some(Enrichment),
        Freshness::Current => None,
    }
}

/// Why the index a search reads is behind, for its note: nothing for an index read from
/// another archive, which the search notes as replaced.
pub fn search_staleness(
    vault: &crate::Vault,
    provider: &str,
    model: &str,
) -> Result<Option<crate::AiSemanticStaleness>> {
    Ok(match published(vault, provider, model)? {
        Some((_, Freshness::OtherArchive)) | None => None,
        Some((generation, freshness)) => staleness(&generation, freshness),
    })
}

fn endpoint(config: &crate::AiProviderConfig) -> String {
    crate::utils::sha256_hex(
        &serde_json::to_vec(&("browsing-pages-v1", &config.base_url, config.dimensions))
            .expect("scalar provider metadata"),
    )
}
impl Generation {
    /// Made with this provider, model and service.
    pub fn matches(&self, config: &crate::AiProviderConfig) -> bool {
        self.provider == config.id
            && self.model == config.default_model
            && self.endpoint == endpoint(config)
    }
}

/// A written piece and the private directory it stays in until published.
type Written = (Piece, tempfile::TempDir);

/// What a publication is called: a new name and time, or the name and time of the publication
/// a merge compacts. A merge holds the same url rows with the same vectors, so scores and
/// cursors made from that publication stay right.
#[derive(Clone, Copy)]
enum Naming {
    New,
    Kept,
}
/// Replace manifest `name` with `next` if it still holds `before`, then remove every piece
/// directory no manifest names. Returns the bytes it wrote.
#[allow(clippy::too_many_arguments)]
fn publish(
    files: &SealedFiles,
    name: &str,
    before: Option<&[u8]>,
    next: &mut Manifest,
    written: Option<Written>,
    naming: Naming,
    cancel: &CancelToken,
    checkpoint: &impl Fn() -> Result<()>,
) -> Result<Vec<u8>> {
    // A pause waits here, before the lock: searches never wait for a paused build.
    checkpoint()?;
    next.generation.vectors = next.pieces.iter().map(|p| u64::from(p.vectors)).sum();
    next.generation.queries = next.pieces.iter().map(|p| u64::from(p.queries)).sum();
    if let Naming::New = naming {
        next.generation.publication = publication_name()?;
        next.generation.built_at = chrono::Utc::now().timestamp_millis();
    }
    let bytes = serde_json::to_vec(&*next)?;
    let _lock = SWITCH.write().unwrap();
    // Searches hold the lock while they score: a cancel accepted while this waited for them
    // stops the switch.
    cancel.check()?;
    ensure!(
        manifest_bytes(files, name)?.as_deref() == before,
        "the browsing semantic index changed during its build"
    );
    // Kept before the write: the write can fail after its rename put the new manifest in
    // place (the directory sync), and the piece that manifest names must still be there.
    let staged = written.map(|(piece, dir)| (piece.name, dir.keep()));
    if let Err(error) = files.write(None, name, &bytes) {
        if let Some((piece, path)) = staged
            && let Ok(Some(m)) = stored(files, name)
            && !m.pieces.iter().any(|p| p.name == piece)
        {
            let _ = fs::remove_dir_all(path);
        }
        return Err(error.into());
    }
    sweep(files);
    Ok(bytes)
}
/// Replace `current` with what `building` holds, if both still hold what the build read, and
/// remove `building`. Searches read the rebuilt index from then on.
fn swap(
    files: &SealedFiles,
    building: &[u8],
    current: Option<&[u8]>,
    cancel: &CancelToken,
) -> Result<()> {
    let _lock = SWITCH.write().unwrap();
    cancel.check()?;
    ensure!(
        manifest_bytes(files, BUILDING)?.as_deref() == Some(building)
            && manifest_bytes(files, CURRENT)?.as_deref() == current,
        "the browsing semantic index changed during its build"
    );
    files.write(None, CURRENT, building)?;
    // Removed after `current` holds the same: a stop in between leaves two equal manifests,
    // and the next build removes `building`.
    fs::remove_file(files.path().join(BUILDING))?;
    sweep(files);
    Ok(())
}
/// Remove the `building` manifest the build cannot go on with, and its pieces.
fn drop_building(files: &SealedFiles, building: &[u8]) -> Result<()> {
    let _lock = SWITCH.write().unwrap();
    if manifest_bytes(files, BUILDING)?.as_deref() == Some(building) {
        fs::remove_file(files.path().join(BUILDING))?;
        sweep(files);
    }
    Ok(())
}
/// E2E only: the manifest `name` (`current` or `building`) of a model's index as JSON, or
/// `None`. The specs cannot read it from disk: an encrypted archive seals it.
#[cfg(any(test, debug_assertions, feature = "test-fixtures"))]
pub fn manifest_json_for_tests(
    vault: &crate::Vault,
    provider: &str,
    model: &str,
    name: &str,
) -> Result<Option<serde_json::Value>> {
    ensure!([CURRENT, BUILDING].contains(&name), "no manifest is called {name}");
    let _lock = SWITCH.read().unwrap();
    manifest_bytes(&files(vault, provider, model), name)?
        .map(|bytes| serde_json::from_slice(&bytes).context("the manifest is not JSON"))
        .transpose()
}

/// E2E only: makes `current` of a model's index name the text format before the current one,
/// as an index made before the page text changed did. Only that field changes, byte for byte.
/// Returns the format it named.
#[cfg(any(test, debug_assertions, feature = "test-fixtures"))]
pub fn mark_older_text_for_tests(
    vault: &crate::Vault,
    provider: &str,
    model: &str,
) -> Result<String> {
    let files = files(vault, provider, model);
    let _lock = SWITCH.write().unwrap();
    let bytes = manifest_bytes(&files, CURRENT)?.context("the index has no manifest")?;
    let json = String::from_utf8(bytes).context("the manifest is not text")?;
    let field = "\"textFormat\":\"";
    let start = json.find(field).context("the manifest names no text format")? + field.len();
    let end = start + json[start..].find('"').context("the text format is not closed")?;
    let named = json[start..end].to_owned();
    let (_, rest) = named.split_once('/').context("the text format has no version")?;
    let older = format!("{}1/{rest}{}", &json[..start], &json[end..]);
    files.write(None, CURRENT, older.as_bytes())?;
    Ok(named)
}

/// E2E only: every url row's text as the first build of `model`'s index would send it, with the
/// key v0.5 gave its content as a decimal string (a JSON number cannot hold every u64). An
/// index v0.5 kept was made from these texts (`plant_v05_for_tests`); url rows with the same
/// content share a key.
#[cfg(any(test, debug_assertions, feature = "test-fixtures"))]
pub fn v05_texts_for_tests(vault: &crate::Vault, model: &str) -> Result<Vec<(String, String)>> {
    let pages = vault.read(vault_store::Db::Archive, |s| {
        Ok(s.query("SELECT id FROM pages ORDER BY id", (), |r| Ok(r.get::<i64>(0)?))?)
    })?;
    let prompt = super::embedding_prompt::PromptProfile::for_model(model);
    let format = super::embedding_prompt::embedded_text_tag(model);
    Ok(texts::read(vault, &prompt, &format, &pages, true)?
        .into_iter()
        .filter_map(|row| Some((row.content_key?.to_string(), row.text?.body)))
        .collect())
}

/// E2E only: the index of visits v0.5 would have kept for the pair, as the first open after the
/// upgrade finds it: `records` (content key, vector) in v0.5's vector file, each key once as v0.5
/// wrote it (a repeated key keeps its first vector), and the ledger row v0.5 left for a
/// complete index, naming that file. Refused once the pair has an index of pages. Returns
/// v0.5's folder of the pair's index, which the move removes once it is done.
#[cfg(any(test, debug_assertions, feature = "test-fixtures"))]
pub fn plant_v05_for_tests(
    vault: &crate::Vault,
    provider: &str,
    model: &str,
    records: &[(u64, Vec<f32>)],
) -> Result<PathBuf> {
    {
        let files = files(vault, provider, model);
        let _lock = SWITCH.read().unwrap();
        for name in [CURRENT, BUILDING] {
            ensure!(manifest_bytes(&files, name)?.is_none(), "the pair has an index of pages");
        }
    }
    let dimension = records.first().map(|(_, vector)| vector.len()).context("no vectors")?;
    ensure!(
        records.iter().all(|(_, vector)| vector.len() == dimension),
        "vectors differ in length"
    );
    let table = crate::ai_sidecar::provider_table_name(provider, model);
    let dir = vault.paths().vectors_dir.join(&table);
    fs::create_dir_all(dir.join("l1").join("g1"))?;
    let header = serde_json::to_vec(&serde_json::json!({
        "providerId": provider,
        "modelId": model,
        "dim": dimension,
        "fingerprintHash": "e2e",
        "embeddedText": super::embedding_prompt::embedded_text_tag(model),
        "storeId": "e2e",
    }))?;
    // Written as it goes: at 14.4M visits v0.5's file is several GB.
    use std::io::Write as _;
    let file = fs::File::create(dir.join("l1").join(format!("{table}.pkvec")))?;
    let mut out = std::io::BufWriter::new(file);
    out.write_all(b"PKVEC\0\x01\0")?;
    out.write_all(&(header.len() as u32).to_le_bytes())?;
    out.write_all(&header)?;
    let mut written = std::collections::HashSet::new();
    for (key, vector) in records.iter().filter(|(key, _)| written.insert(*key)) {
        out.write_all(&key.to_le_bytes())?;
        for value in vector {
            out.write_all(&value.to_le_bytes())?;
        }
    }
    out.into_inner().map_err(|error| error.into_error())?.sync_all()?;
    let (id, name, pointer) = (provider.to_owned(), model.to_owned(), format!("{table}/l1/g1"));
    vault.write(vault_store::Db::Intelligence, vault_store::Priority::Interactive, move |s| {
        s.execute(
            "INSERT INTO ai_index_ledger(provider_id,model,sidecar_table,index_version,state,build_finished_at)
             VALUES(?1,?2,?3,?4,'ready','2026-12-01T00:00:00Z')
             ON CONFLICT(provider_id,model) DO UPDATE SET sidecar_table=excluded.sidecar_table,
             index_version=excluded.index_version,state='ready',build_finished_at=excluded.build_finished_at",
            vault_store::params_owned![id, name, pointer, crate::ai::PER_VISIT_LEDGER_VERSION],
        )?;
        Ok(())
    })?;
    Ok(dir)
}

/// Remove the piece directories no manifest names: retired pieces, and what a build that
/// stopped left behind. Under the publication lock. A build only copies vectors from the index
/// `current` names, so no piece it reads is removed.
fn sweep(files: &SealedFiles) {
    let mut named: Vec<String> = Vec::new();
    for name in [CURRENT, BUILDING] {
        match stored(files, name) {
            Ok(Some(m)) => named.extend(m.pieces.into_iter().map(|p| p.name)),
            Ok(None) => {}
            // A manifest that cannot be read now may name pieces: keep them all.
            Err(_) => return,
        }
    }
    piece_files::sweep(files.path(), named.iter().map(String::as_str));
}

/// The vectors' first number in piece `i`.
fn first_vector(index: &Manifest, i: usize) -> Result<u32> {
    index.pieces[..i]
        .iter()
        .try_fold(0u32, |sum, p| sum.checked_add(p.vectors))
        .context("too many semantic vectors")
}
fn first_query(index: &Manifest, i: usize) -> Result<u32> {
    index.pieces[..i]
        .iter()
        .try_fold(0u32, |sum, p| sum.checked_add(p.queries))
        .context("too many keyword search vectors")
}

/// The key of a keyword search's words.
pub(crate) fn query_key(words: &str) -> [u8; 32] {
    texts::key(QUERY_FORMAT, words)
}
