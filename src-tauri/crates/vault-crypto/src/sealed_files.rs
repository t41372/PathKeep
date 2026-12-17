//! Responsibilities: a directory of small files that are written whole and read whole, each
//! compressed, then sealed with a sub-key when the archive is encrypted or kept as it is when it
//! is not. The semantic indexes keep their manifests and the pages of their pieces in one: a
//! file sits at the top of the directory or in one piece directory below it.
//! Not responsible for: what the files hold, naming pieces, or when anything is written or
//! removed (the indexes in `vault-core`).
//! Failure modes: a file sealed under another key, cut short or changed reads as `Damaged`,
//! never as other bytes, so its owner can build it again; a piece name that could leave the
//! directory, or a link where a piece directory should be, is refused; a crash while a file is
//! replaced leaves the old file or the new one, and a replaced file is on disk before the call
//! returns, unless it was written unsynced.
use crate::{EncryptedDirectory, IndexFileError, SubKey, atomic_file};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};
use tantivy::directory::Directory;

/// What a piece directory's name starts with; the rest is letters, digits and dashes.
pub const PIECE_DIRECTORY_PREFIX: &str = "generation-";

/// A file could not be read as written.
#[derive(Debug, thiserror::Error)]
pub enum SealedFileError {
    /// Its bytes are not what was written under this key: damaged, cut short, or sealed under
    /// another key.
    #[error("{0}")]
    Damaged(String),
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// The files of one index, under one root.
#[derive(Clone)]
pub struct SealedFiles {
    root: PathBuf,
    key: Option<Arc<SubKey>>,
}

impl SealedFiles {
    /// Files under `root`, sealed with `key` when there is one.
    pub fn new(root: PathBuf, key: Option<Arc<SubKey>>) -> Self {
        Self { root, key }
    }
    pub fn path(&self) -> &Path {
        &self.root
    }
    pub fn encrypted(&self) -> bool {
        self.key.is_some()
    }
    /// A file of piece `piece`, or of the index itself when `None`.
    pub fn read(&self, piece: Option<&str>, name: &str) -> Result<Vec<u8>, SealedFileError> {
        let dir = self.directory(piece)?;
        let data = match &self.key {
            Some(key) => {
                let sealed = EncryptedDirectory::open_with_subkey(&dir, key.clone(), 1024 * 1024)?;
                sealed.atomic_read(Path::new(name)).map_err(|e| {
                    match IndexFileError::find_in(&e) {
                        Some(damaged) => SealedFileError::Damaged(damaged.to_string()),
                        None => match e {
                            tantivy::directory::error::OpenReadError::FileDoesNotExist(_) => {
                                io::Error::from(io::ErrorKind::NotFound).into()
                            }
                            other => io::Error::other(other).into(),
                        },
                    }
                })?
            }
            None => fs::read(dir.join(name))?,
        };
        zstd::decode_all(data.as_slice())
            .map_err(|e| SealedFileError::Damaged(format!("{name}: {e}")))
    }
    pub fn write(&self, piece: Option<&str>, name: &str, data: &[u8]) -> io::Result<()> {
        let dir = self.directory(piece)?;
        let packed = zstd::encode_all(data, 1)?;
        match &self.key {
            Some(key) => EncryptedDirectory::open_with_subkey(&dir, key.clone(), 1024 * 1024)?
                .atomic_write(Path::new(name), &packed),
            None => atomic_file::replace(&dir.join(name), &packed),
        }
    }
    /// Writes a file as `write` does, without syncing it: a process that dies leaves the old
    /// file or the new one, but a power cut can lose the newest. For files their owner can make
    /// again.
    pub fn write_unsynced(&self, piece: Option<&str>, name: &str, data: &[u8]) -> io::Result<()> {
        let dir = self.directory(piece)?;
        let packed = zstd::encode_all(data, 1)?;
        match &self.key {
            Some(key) => EncryptedDirectory::open_with_subkey(&dir, key.clone(), 1024 * 1024)?
                .write_unsynced(Path::new(name), &packed),
            None => atomic_file::replace_unsynced(&dir.join(name), &packed),
        }
    }
    fn directory(&self, piece: Option<&str>) -> io::Result<PathBuf> {
        let dir = match piece {
            None => self.root.clone(),
            Some(name) if valid_piece_directory(name) => self.root.join(name),
            Some(_) => {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid piece name"));
            }
        };
        if fs::symlink_metadata(&dir)?.file_type().is_symlink() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "linked piece directory"));
        }
        Ok(dir)
    }
}

/// A name `SealedFiles` accepts for a piece directory.
pub fn valid_piece_directory(name: &str) -> bool {
    name.strip_prefix(PIECE_DIRECTORY_PREFIX)
        .is_some_and(|rest| rest.bytes().all(|b| b == b'-' || b.is_ascii_alphanumeric()))
}
