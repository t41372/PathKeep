//! Responsibilities: keep what an embedding service answered beside a browsing index until a
//! published piece holds it, so a build that ends first (killed, the app quit, the computer
//! crashed) does not send those texts again; hand the build that goes on what was kept for it.
//! Not responsible for: which texts are sent or listed (`super::pass`), publishing
//! (`super::build`). An engine in PathKeep's own process makes a vector again faster than a
//! build reads one back, so nothing it answers is kept.
//! Failure modes:
//! - Answers kept for one index serve another: a file names the lineage of the index it was kept
//!   for, and only a build of that lineage reads it. A rebuild, another model or text format and
//!   another archive start a new lineage; a build removes the files of every lineage but the
//!   two its manifests name when it starts.
//! - A crash cuts a file short or leaves garbage in it: files are written without a sync (one a
//!   batch would cost more than the answers it saves), sealed with the archive's key when it is
//!   encrypted, and end with a hash of what they hold otherwise. A file that does not read back
//!   whole, or holds vectors of another dimension than the index, is removed, and the build
//!   sends its texts again.
//! - Files pile up: a publication removes every file its lineage kept so far, since the piece
//!   holds what they held; so do a discarded rebuild and a cleared index. A write a crash left
//!   half done is removed when the next build starts.
use super::pass::{Answer, Keys, Open};
use crate::ai::piece_files::Vectors;
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::io::ErrorKind;
use vault_crypto::{PIECE_DIRECTORY_PREFIX, SealedFileError, SealedFiles};

/// Files are named `answers-<lineage>-<n>`, numbered in the order written.
const PREFIX: &str = "answers-";
const MAGIC: &[u8; 4] = b"PKSA";
const VERSION: u8 = 1;

/// The answers kept for one index while a build of it runs.
pub(crate) struct Answers<'a> {
    files: &'a SealedFiles,
    /// `answers-<lineage>-`.
    stem: String,
    /// Files kept for this index that its next publication makes needless.
    names: Vec<String>,
    next: u64,
    /// This build keeps what the service answers: not for an engine in this process.
    keep: bool,
}

impl<'a> Answers<'a> {
    /// Has nothing, keeps nothing.
    pub(crate) fn none(files: &'a SealedFiles) -> Self {
        Self { files, stem: String::new(), names: Vec::new(), next: 1, keep: false }
    }
    /// The answers kept for the index of `lineage`; `keep` says whether this build keeps its own.
    pub(crate) fn open(files: &'a SealedFiles, lineage: &str, keep: bool) -> Result<Self> {
        let stem = stem(lineage);
        let mut numbered: Vec<(u64, String)> = names(files)?
            .into_iter()
            .filter_map(|name| Some((number(&name, &stem)?, name)))
            .collect();
        numbered.sort_unstable();
        let next = numbered.last().map_or(1, |(n, _)| n + 1);
        let names = numbered.into_iter().map(|(_, name)| name).collect();
        Ok(Self { files, stem, names, next, keep })
    }

    /// Adds to `open` every kept answer for a text the index lacks, one file at a time. A file
    /// that does not read back whole is removed. Returns how many answers it added.
    pub(crate) fn seed(
        &mut self,
        open: &mut Open<'_>,
        keys: &Keys,
        vectors: &mut Vectors<'_, SealedFiles>,
        dimension: &mut usize,
    ) -> Result<u64> {
        let mut added = 0;
        let mut readable = Vec::with_capacity(self.names.len());
        for name in std::mem::take(&mut self.names) {
            let Some((dim, answers)) = read(self.files, &name, *dimension) else {
                remove(self.files, &name);
                continue;
            };
            if *dimension == 0 && answers.iter().any(|(_, record)| record.is_some()) {
                *dimension = dim;
            }
            for (key, record) in &answers {
                added += u64::from(open.seed(*key, record.as_deref(), keys, vectors)?);
            }
            readable.push(name);
        }
        self.names = readable;
        Ok(added)
    }

    /// Keeps the answers of one batch of texts of `dimension`. Returns whether it wrote them.
    pub(crate) fn keep(&mut self, answers: &[Answer], dimension: usize) -> Result<bool> {
        if !self.keep || answers.is_empty() {
            return Ok(false);
        }
        let name = format!("{}{}", self.stem, self.next);
        self.next += 1;
        self.files.write_unsynced(None, &name, &encode(answers, dimension))?;
        self.names.push(name);
        Ok(true)
    }

    /// A publication of the index holds every answer kept so far: their files go.
    pub(crate) fn published(&mut self) {
        for name in self.names.drain(..) {
            remove(self.files, &name);
        }
    }
}

/// Removes the answers kept for every index but those of `lineages`, and the writes a crash
/// left half done. Called before a build reads any, so no write is under way.
pub(crate) fn remove_others(files: &SealedFiles, lineages: &[&str]) -> Result<()> {
    let stems: Vec<String> = lineages.iter().map(|lineage| stem(lineage)).collect();
    for name in names(files)? {
        if !stems.iter().any(|stem| number(&name, stem).is_some()) {
            remove(files, &name);
        }
    }
    Ok(())
}

/// Removes the answers kept for the index of `lineage`, and any write of them a crash left.
pub(crate) fn remove_lineage(files: &SealedFiles, lineage: &str) -> Result<()> {
    let stem = stem(lineage);
    for name in names(files)? {
        if name.strip_prefix('.').unwrap_or(&name).starts_with(&stem) {
            remove(files, &name);
        }
    }
    Ok(())
}

/// Removes every answer kept beside the index.
pub(crate) fn remove_all(files: &SealedFiles) -> Result<()> {
    remove_others(files, &[])
}

fn stem(lineage: &str) -> String {
    format!("{PREFIX}{}-", lineage.strip_prefix(PIECE_DIRECTORY_PREFIX).unwrap_or(lineage))
}
fn number(name: &str, stem: &str) -> Option<u64> {
    name.strip_prefix(stem)?.parse().ok()
}

/// The files of kept answers, and the writes of them a crash left half done (`.<name>.pk-tmp`).
fn names(files: &SealedFiles) -> Result<Vec<String>> {
    let entries = match std::fs::read_dir(files.path()) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        let ours = name.starts_with(PREFIX)
            || name.strip_prefix('.').is_some_and(|n| n.starts_with(PREFIX));
        if ours && entry.file_type()?.is_file() {
            names.push(name);
        }
    }
    Ok(names)
}

fn remove(files: &SealedFiles, name: &str) {
    match std::fs::remove_file(files.path().join(name)) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            eprintln!("pathkeep: removing kept semantic index answers {name}: {e}");
        }
        _ => {}
    }
}

/// What a file holds, or `None` when it does not read back whole or holds vectors of another
/// dimension than `dimension` (0: the index has none yet). The file only saves a request, so
/// one that cannot be read for any reason counts as missing.
fn read(files: &SealedFiles, name: &str, dimension: usize) -> Option<(usize, Vec<Answer>)> {
    let bytes = match files.read(None, name) {
        Ok(bytes) => bytes,
        Err(SealedFileError::Io(e)) if e.kind() == ErrorKind::NotFound => return None,
        Err(e) => {
            eprintln!("pathkeep: kept semantic index answers {name} cannot be read: {e}");
            return None;
        }
    };
    let decoded = decode(&bytes);
    if decoded.is_none() {
        eprintln!("pathkeep: kept semantic index answers {name} are cut short or damaged");
    }
    decoded.filter(|(dim, answers)| {
        dimension == 0 || *dim == dimension || answers.iter().all(|(_, record)| record.is_none())
    })
}

/// `PKSA`, version, dimension, count, then per answer a tag (0: nothing, 1: a record), the
/// text's key and its record of `dimension + 4` bytes; then the SHA-256 of all before it.
fn encode(answers: &[Answer], dimension: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(13 + answers.len() * (33 + dimension + 4) + 32);
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.extend_from_slice(&u32::try_from(dimension).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(&u32::try_from(answers.len()).unwrap_or(u32::MAX).to_le_bytes());
    for (key, record) in answers {
        match record {
            None => {
                out.push(0);
                out.extend_from_slice(key);
            }
            Some(record) => {
                debug_assert_eq!(record.len(), dimension + 4);
                out.push(1);
                out.extend_from_slice(key);
                out.extend_from_slice(record);
            }
        }
    }
    let hash = Sha256::digest(&out);
    out.extend_from_slice(&hash);
    out
}

fn decode(bytes: &[u8]) -> Option<(usize, Vec<Answer>)> {
    let (body, hash) = bytes.split_at_checked(bytes.len().checked_sub(32)?)?;
    if Sha256::digest(body).as_slice() != hash {
        return None;
    }
    let rest = body.strip_prefix(MAGIC.as_slice())?;
    let (&version, rest) = rest.split_first()?;
    if version != VERSION {
        return None;
    }
    let (dimension, rest) = rest.split_first_chunk::<4>()?;
    let dimension = u32::from_le_bytes(*dimension) as usize;
    let (count, mut rest) = rest.split_first_chunk::<4>()?;
    let count = u32::from_le_bytes(*count) as usize;
    let mut answers = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let (&tag, after) = rest.split_first()?;
        let (key, after) = after.split_first_chunk::<32>()?;
        rest = match tag {
            0 => {
                answers.push((*key, None));
                after
            }
            1 => {
                let (record, after) = after.split_at_checked(dimension.checked_add(4)?)?;
                answers.push((*key, Some(record.to_vec())));
                after
            }
            _ => return None,
        };
    }
    rest.is_empty().then_some((dimension, answers))
}
