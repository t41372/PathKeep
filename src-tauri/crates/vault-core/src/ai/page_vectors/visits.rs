//! Responsibilities: the vectors of a model's index of visits, the one v0.5 built under
//! `derived/vectors/`, found by the key v0.5 gave a page's content, so the first build of the
//! model's index of pages copies them instead of sending those texts to the embedding service
//! again, and removing it when a build can no longer use it.
//! Not responsible for: anything else v0.5 kept about that index (its maps of visits, its
//! generations), which nothing reads.
//! Failure modes: a file of another model or text format, or one whose header does not parse,
//! gives no vectors, so the build sends those texts to the service as it would without it. A
//! record cut short at the end is left out; a key written twice reads its later vector, as v0.5
//! read it. At each build start the lineage pointer and file header decide whether the
//! next pass can copy vectors, even after the ledger changed to the page format. Cleanup
//! drops incompatible files and keeps a usable source until the page index is complete.
//!
//! v0.5 kept one vector per page content under the key
//! `sha256("dedup/v1\ncanonical=…\ntitle=…\nenrichment=…")` (its first 16 hex digits as a u64),
//! from the page's canonical address, the url row's title and its enrichment summary. Its text
//! was the one this index sends for the url row when both name the same text format; two url
//! rows of one page with different titles have different keys.
use super::pass::quantized;
use crate::ai_sidecar::provider_table_name;
use anyhow::Result;
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::PathBuf;
use vault_store::{Db, OptionalRow, params_owned as params};

/// What a v0.5 vector file starts with.
const MAGIC: [u8; 8] = *b"PKVEC\0\x01\0";
/// A header longer than this is not one v0.5 wrote.
const MAX_HEADER: u32 = 1 << 20;
/// A dimension above this is not one v0.5 wrote.
const MAX_DIMENSION: usize = 1 << 16;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Header {
    provider_id: String,
    model_id: String,
    dim: usize,
    #[serde(default)]
    embedded_text: Option<String>,
}

/// A folder without a ledger row can still identify itself by its v0.5 header.
pub(super) fn identity(path: &std::path::Path) -> Option<crate::EmbeddingIndexRef> {
    let (header, _) = read_header(&mut File::open(path).ok()?).ok()??;
    Some(crate::EmbeddingIndexRef { provider_id: header.provider_id, model: header.model_id })
}

/// The vectors of one model's v0.5 index, by content key.
pub(crate) struct VisitIndex {
    file: File,
    dimension: usize,
    /// Content key and the offset of its vector, sorted by key, one per key.
    offsets: Vec<(u64, u64)>,
}

impl VisitIndex {
    /// The model's v0.5 index, when the archive still has it and its vectors read the text
    /// format `format`.
    pub(crate) fn open(
        vault: &crate::Vault,
        provider: &str,
        model: &str,
        format: &str,
    ) -> Result<Option<Self>> {
        let Some((mut file, header, start)) = served(vault, provider, model, format)? else {
            return Ok(None);
        };
        let length = file.metadata()?.len();
        let stride = 8 + 4 * header.dim as u64;
        let mut offsets = Vec::new();
        let mut at = start;
        let mut key = [0u8; 8];
        while at + stride <= length {
            file.seek(SeekFrom::Start(at))?;
            file.read_exact(&mut key)?;
            offsets.push((u64::from_le_bytes(key), at + 8));
            at += stride;
        }
        // The later of two records of one key wins.
        offsets.sort_unstable();
        offsets.reverse();
        offsets.dedup_by_key(|(key, _)| *key);
        offsets.reverse();
        Ok(Some(Self { file, dimension: header.dim, offsets }))
    }

    /// A url row's vector as a piece stores it, if v0.5 had one for its content.
    pub(crate) fn codes(&mut self, content_key: u64) -> Result<Option<Vec<u8>>> {
        let Ok(found) = self.offsets.binary_search_by_key(&content_key, |(key, _)| *key) else {
            return Ok(None);
        };
        let mut bytes = vec![0u8; 4 * self.dimension];
        self.file.seek(SeekFrom::Start(self.offsets[found].1))?;
        self.file.read_exact(&mut bytes)?;
        let vector: Vec<f32> = bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().expect("four bytes")))
            .collect();
        if vector.iter().any(|n| !n.is_finite()) || vector.iter().all(|n| *n == 0.) {
            return Ok(None);
        }
        Ok(Some(quantized(vector)))
    }
}

/// Whether the model's v0.5 index can be copied from, by its file's header alone. A file that
/// can't be read is not one.
pub(super) fn copyable(vault: &crate::Vault, provider: &str, model: &str, format: &str) -> bool {
    matches!(served(vault, provider, model, format), Ok(Some(_)))
}

/// The vector file v0.5 served, its header and where its records start, when it can be copied
/// from: its vectors are the model's and read the text format `format`.
fn served(
    vault: &crate::Vault,
    provider: &str,
    model: &str,
    format: &str,
) -> Result<Option<(File, Header, u64)>> {
    let Some(path) = serving_file(vault, provider, model)? else { return Ok(None) };
    let mut file = match File::open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let Some((header, start)) = read_header(&mut file)? else { return Ok(None) };
    let usable = header.provider_id == provider
        && header.model_id == model
        && header.embedded_text.as_deref() == Some(format)
        && (1..=MAX_DIMENSION).contains(&header.dim);
    Ok(usable.then_some((file, header, start)))
}

/// The key v0.5 gave the content of a url row: its address made canonical as v0.5 made it,
/// its title and its enrichment summary, each trimmed.
pub(crate) fn content_key(address: &str, title: Option<&str>, summary: Option<&str>) -> u64 {
    let canonical = crate::visit_taxonomy::normalize_visit_url(address)
        .map(|normalized| normalized.canonical_url)
        .unwrap_or_else(|| address.trim().to_string());
    let title = title.map(str::trim).unwrap_or("");
    let summary = summary.map(str::trim).unwrap_or("");
    let payload = format!("dedup/v1\ncanonical={canonical}\ntitle={title}\nenrichment={summary}");
    let hash = crate::utils::sha256_hex(payload.as_bytes());
    hash.bytes().take(16).fold(0u64, |key, byte| {
        let nibble = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            _ => 0,
        };
        (key << 4) | u64::from(nibble)
    })
}

/// Removes the model's v0.5 index, once its index of pages is complete.
pub(crate) fn remove(vault: &crate::Vault, provider: &str, model: &str) -> Result<()> {
    let dir = vault.paths().vectors_dir.join(provider_table_name(provider, model));
    let _lock = super::SWITCH.write().unwrap();
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Keep a chosen or serving model’s visit files only while they may supply vectors.
pub(crate) fn remove_others(vault: &crate::Vault, kept: &[(String, String)]) -> Result<()> {
    let mut keep = std::collections::HashSet::new();
    for (provider, model) in kept {
        if super::copies_visits(vault, provider, model) {
            keep.insert(provider_table_name(provider, model));
        }
    }
    let _lock = super::SWITCH.write().unwrap();
    let entries = match std::fs::read_dir(&vault.paths().vectors_dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    for entry in entries {
        let entry = entry?;
        let other = entry.file_name().to_str().is_some_and(|name| !keep.contains(name));
        if other && entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

/// The vector file of the generation v0.5 served, from the pointer it kept in the ledger row:
/// `<table>/<lineage>/g<run>`, its vectors in `<table>/<lineage>/<table>.pkvec`.
fn serving_file(vault: &crate::Vault, provider: &str, model: &str) -> Result<Option<PathBuf>> {
    let (id, name) = (provider.to_owned(), model.to_owned());
    let pointer = vault.read(Db::Intelligence, move |s| {
        Ok(s.query_one(
            "SELECT sidecar_table FROM ai_index_ledger WHERE provider_id=?1 AND model=?2",
            params![id, name],
            |r| Ok(r.get::<String>(0)?),
        )
        .optional()?)
    })?;
    let table = provider_table_name(provider, model);
    let lineage = pointer.and_then(|pointer| {
        let parts: Vec<&str> = pointer.split('/').collect();
        let named =
            |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric());
        (parts.len() == 3 && parts[0] == table && named(parts[1]) && named(parts[2]))
            .then(|| parts[1].to_owned())
    });
    Ok(lineage.map(|lineage| {
        vault.paths().vectors_dir.join(&table).join(lineage).join(format!("{table}.pkvec"))
    }))
}

/// The header and where the records start, or `None` when the file is not one v0.5 wrote.
fn read_header(file: &mut File) -> Result<Option<(Header, u64)>> {
    let mut magic = [0u8; 8];
    let mut length = [0u8; 4];
    if !read_all(file, &mut magic)? || magic != MAGIC || !read_all(file, &mut length)? {
        return Ok(None);
    }
    let length = u32::from_le_bytes(length);
    if length > MAX_HEADER {
        return Ok(None);
    }
    let mut json = vec![0u8; length as usize];
    if !read_all(file, &mut json)? {
        return Ok(None);
    }
    Ok(serde_json::from_slice(&json).ok().map(|header| (header, 12 + u64::from(length))))
}

/// Fills `buffer`, or returns false when the file ends first.
fn read_all(file: &mut File, buffer: &mut [u8]) -> Result<bool> {
    match file.read_exact(buffer) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(e.into()),
    }
}
