//! Local, rebuildable semantic pages live inside the Agent search role. This gives them the
//! same encryption, disk accounting and lifecycle as the lexical index. The caller owns ranking.
use crate::{Archive, Error, Result, archive::lifetime::Job};
use std::{fs, path::Path};
use vault_crypto::{SealedFileError, SealedFiles};
use vault_store::CancelToken;

pub struct SemanticFiles {
    reader_instance: String,
    files: SealedFiles,
    _lease: Job,
}
impl Archive {
    pub fn semantic_files(&self, cancel: &CancelToken) -> Result<SemanticFiles> {
        let lease = self.jobs.track(cancel)?;
        super::index::validate_parent(self)?;
        for dir in [&self.search_path, &self.search_path.join("semantic")] {
            match fs::symlink_metadata(dir) {
                Ok(m) if !m.is_dir() => {
                    return Err(Error::InvalidInput("expected owned semantic directory".into()));
                }
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        Ok(SemanticFiles {
            reader_instance: self.reader_instance().to_owned(),
            files: SealedFiles::new(
                self.search_path.join("semantic"),
                self.search_key.lock().unwrap().clone(),
            ),
            _lease: lease,
        })
    }
}
impl SemanticFiles {
    pub fn reader_instance(&self) -> &str {
        &self.reader_instance
    }
    pub fn path(&self) -> &Path {
        self.files.path()
    }
    /// A file whose content cannot be decoded (damaged, cut short, encrypted under another
    /// key) is `Error::Integrity`: the caller can build it again. Failing to read it at all
    /// is `Error::Io`, which says nothing about what the file holds.
    pub fn read(&self, generation: Option<&str>, name: &str) -> Result<Vec<u8>> {
        self.files.read(generation, name).map_err(|e| match e {
            SealedFileError::Damaged(why) => Error::Integrity(why),
            SealedFileError::Io(e) => e.into(),
        })
    }
    pub fn write(&self, generation: Option<&str>, name: &str, data: &[u8]) -> Result<()> {
        Ok(self.files.write(generation, name, data)?)
    }
}
