//! Responsibilities: validate file authority and stream repeatable native bytes.
//! Not responsible for publication, parsing, SQLite consistency or source mutation.
//! Failure modes are specified first in `tests/capture_files.rs`.
//!
//! The explicitly selected root must not be a symlink. Ambient ancestors may be
//! OS aliases (for example macOS `/var`); they are resolved before establishing
//! authority. Descendant symlinks are rejected. A selected file authorizes only
//! itself, with its parent used as the traversal anchor. Unix opens each relative
//! component through directory descriptors with `O_NOFOLLOW`. Windows validates
//! reparse points before and after opening, but std does not expose a comparable
//! descriptor-relative traversal; hostile concurrent directory replacement is a
//! remaining platform limitation, not a promised security boundary.

use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::SystemTime,
};

use sha2::{Digest, Sha256};

use super::DirectoryIdentity;
use crate::{Error, Result};

pub(crate) mod facts;
mod git;
pub(crate) use git::read_git_file;

const BUFFER_BYTES: usize = 64 * 1024;

/// Evidence from a full bounded read, tied to the file which supplied those bytes.
#[derive(Clone, Debug)]
pub struct FileSnapshot {
    pub(crate) facts: Option<String>,
    pub digest: String,
    pub byte_len: u64,
    path: PathBuf,
    mark: FileMark,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct FileMark {
    len: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64),
    #[cfg(unix)]
    changed: (i64, i64),
}

impl FileMark {
    /// A saved Devin database or WAL mark can predate the current mount.
    pub(super) fn matches_saved(&self, saved: &Self) -> bool {
        #[cfg(unix)]
        let saved = &Self { identity: (self.identity.0, saved.identity.1), ..saved.clone() };
        self == saved
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn from(metadata: &Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            created: metadata.created().ok(),
            #[cfg(unix)]
            identity: (metadata.dev(), metadata.ino()),
            #[cfg(unix)]
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }
    }
}

/// Marks are only needed for the database and WAL directly inside the selected directory.
pub(super) fn file_mark(path: &Path, root: &Path) -> Result<FileMark> {
    let directory = fs::symlink_metadata(root)?;
    reject_link(&directory)?;
    if !directory.is_dir() || path.parent() != Some(root) {
        return Err(Error::InvalidInput("store mark outside the approved directory".into()));
    }
    let metadata = fs::symlink_metadata(path)?;
    reject_link(&metadata)?;
    if !metadata.is_file() {
        return Err(Error::InvalidInput("store mark requires a regular file".into()));
    }
    Ok(FileMark::from(&metadata))
}

/// A metadata query preserves the POSIX locks held by an open SQLite connection.
pub(super) fn matches_witness(path: &Path, witness: &Metadata) -> bool {
    fs::symlink_metadata(path).is_ok_and(|current| {
        current.is_file() && reject_link(&current).is_ok() && same_identity(witness, &current)
    })
}

/// Windows path metadata lacks the stable file ID available on an open handle.
/// Make its final handle comparison only after SQLite released the source.
#[cfg(windows)]
pub(super) fn matches_released_witness(path: &Path, witness: &same_file::Handle) -> bool {
    same_file::Handle::from_path(path).is_ok_and(|current| &current == witness)
}

struct AuthorizedPath {
    path: PathBuf,
    root: PathBuf,
    mark: FileMark,
}

/// Checks root access without enumerating it or following a selected symlink.
pub(crate) fn root_readable(path: &Path) -> bool {
    if !fs::symlink_metadata(path).is_ok_and(|metadata| {
        reject_link(&metadata).is_ok() && (metadata.is_dir() || metadata.is_file())
    }) {
        return false;
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Directory handles require BACKUP_SEMANTICS; OPEN_REPARSE_POINT keeps
        // the selected root from becoming a followed junction during this open.
        options.custom_flags(0x0200_0000 | 0x0020_0000);
    }
    options.open(path).is_ok()
}

/// Hashes a regular file without trusting a timestamp/length freshness shortcut.
/// Appends, replacement and truncation during the bounded read reject the result.
pub fn inspect(path: &Path, root: &Path, cancel: &dyn Fn() -> bool) -> Result<FileSnapshot> {
    SourceFiles::default().inspect_bound(path, root, None, cancel)
}
/// Writes only an inspected version and verifies its digest before returning.
/// On any error the output may contain provisional bytes; callers must discard
/// their unpublished revision. Destination write errors remain ordinary I/O errors.
pub fn copy_verified(
    path: &Path,
    root: &Path,
    expected: &FileSnapshot,
    output: &mut dyn Write,
    cancel: &dyn Fn() -> bool,
) -> Result<()> {
    SourceFiles::default().copy_bound(path, root, expected, output, None, cancel)
}
/// One source I/O domain per archive. The exclusive producer lease delimits the
/// desktop log's byte total, including re-reads and discarded lane work.
#[derive(Default)]
pub(crate) struct SourceFiles(AtomicU64);

pub(super) struct SourceReader<'a> {
    file: File,
    total: &'a AtomicU64,
    read: u64,
}
impl Read for SourceReader<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let n = self.file.read(out)?;
        self.read += n as u64;
        Ok(n)
    }
}
impl Drop for SourceReader<'_> {
    fn drop(&mut self) {
        self.total.fetch_add(self.read, Relaxed);
    }
}
impl SourceFiles {
    pub(super) fn bytes_read(&self) -> u64 {
        self.0.load(Relaxed)
    }
    fn reader(&self, file: File) -> SourceReader<'_> {
        SourceReader { file, total: &self.0, read: 0 }
    }
    pub(super) fn inspect_bound(
        &self,
        path: &Path,
        root: &Path,
        expected: Option<&DirectoryIdentity>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<FileSnapshot> {
        self.inspect_buffered(path, root, expected, cancel, 0).map(|(snapshot, _)| snapshot)
    }

    /// The optional lookahead buffer is allocated only after the authorized open
    /// establishes a bounded length. Larger files still get a streaming digest.
    pub(super) fn inspect_buffered(
        &self,
        path: &Path,
        root: &Path,
        expected: Option<&DirectoryIdentity>,
        cancel: &dyn Fn() -> bool,
        limit: u64,
    ) -> Result<(FileSnapshot, Option<Vec<u8>>)> {
        cancelled(cancel)?;
        let started = SystemTime::now();
        let authorized = authorize(path, root)?;
        let before = facts::Facts::at(&authorized.path).ok();
        let file = open_authorized(&authorized, expected)?;
        let mut input = self.reader(file);
        let mut bytes = (limit > 0 && authorized.mark.len <= limit)
            .then(|| Vec::with_capacity(authorized.mark.len as usize));
        let digest = read_prefix(
            &mut input,
            authorized.mark.len,
            bytes.as_mut().map(|v| v as &mut dyn Write),
            cancel,
        )?;
        validate_after(&input.file, path, root, &authorized)?;
        cancelled(cancel)?;
        Ok((
            FileSnapshot {
                facts: before.and_then(|probe| probe.verified(path, &input.file, started)),
                digest,
                byte_len: authorized.mark.len,
                path: authorized.path,
                mark: authorized.mark,
            },
            bytes,
        ))
    }

    /// A lane reads exactly the inspected length and computes its digest while
    /// producing chunks and reader pages. The ordered copy still verifies the grant.
    pub(super) fn inspect_stream<T>(
        &self,
        path: &Path,
        root: &Path,
        expected: Option<&DirectoryIdentity>,
        inspect: impl FnOnce(&mut dyn Read, u64) -> Result<(String, T)>,
    ) -> Result<(FileSnapshot, T)> {
        let started = SystemTime::now();
        let authorized = authorize(path, root)?;
        let before = facts::Facts::at(&authorized.path).ok();
        let file = open_authorized(&authorized, expected)?;
        let mut input = self.reader(file);
        let len = authorized.mark.len;
        let (digest, output) = inspect(&mut (&mut input).take(len), len)?;
        if input.read != len {
            return Err(changed("source truncated during inspection"));
        }
        validate_after(&input.file, path, root, &authorized)?;
        let facts = before.and_then(|probe| probe.verified(path, &input.file, started));
        Ok((
            FileSnapshot {
                facts,
                digest,
                byte_len: len,
                path: authorized.path,
                mark: authorized.mark,
            },
            output,
        ))
    }

    /// Grant the capture planner a regular file handle under the reviewed directory.
    pub(super) fn open_header(
        &self,
        path: &Path,
        root: &Path,
        directory: Option<&DirectoryIdentity>,
    ) -> Result<SourceReader<'_>> {
        open_source(path, root, directory).map(|(_, file)| self.reader(file))
    }

    /// Recheck the granted path against the open handle that supplied this capture.
    pub(super) fn confirm_prepared(
        &self,
        path: &Path,
        root: &Path,
        snapshot: &FileSnapshot,
        directory: Option<&DirectoryIdentity>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        cancelled(cancel)?;
        if let Some(witness) = &snapshot.facts {
            if matches_facts(path, root, directory, witness) {
                return Ok(());
            }
            return Err(changed("file changed after native preparation"));
        }
        self.copy_bound(path, root, snapshot, &mut std::io::sink(), directory, cancel)
    }

    pub(super) fn copy_bound(
        &self,
        path: &Path,
        root: &Path,
        expected: &FileSnapshot,
        output: &mut dyn Write,
        directory: Option<&DirectoryIdentity>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        cancelled(cancel)?;
        let (authorized, file) = open_source(path, root, directory).map_err(changed_if_missing)?;
        if authorized.path != expected.path || authorized.mark != expected.mark {
            return Err(changed("file metadata or identity no longer matches inspection"));
        }
        let mut input = self.reader(file);
        let digest = read_prefix(&mut input, expected.byte_len, Some(output), cancel)?;
        validate_after(&input.file, path, root, &authorized)?;
        if digest != expected.digest {
            return Err(changed("file contents no longer match inspection"));
        }
        cancelled(cancel)
    }
}

/// Establishes an approved canonical file path without following source symlinks.
/// Capture must still validate the open handle; an inventory path is not a lease.
pub fn ensure_source_path(path: &Path, root: &Path) -> Result<PathBuf> {
    Ok(authorize(path, root)?.path)
}

pub(super) fn grant_suffix<'a>(candidate: &'a Path, grant: &Path) -> Option<&'a Path> {
    #[cfg(windows)]
    {
        super::windows_paths::suffix(candidate, grant)
    }
    #[cfg(not(windows))]
    {
        candidate.strip_prefix(grant).ok()
    }
}

fn authorize(path: &Path, root: &Path) -> Result<AuthorizedPath> {
    let selected = absolute(root)?;
    let candidate = absolute(path)?;
    let metadata = fs::symlink_metadata(&selected)?;
    reject_link(&metadata)?;
    let selected_file = metadata.is_file();
    if !selected_file && !metadata.is_dir() {
        return Err(Error::InvalidInput("source root is not a regular file or directory".into()));
    }
    let anchor = if selected_file {
        selected.parent().ok_or_else(|| Error::InvalidInput("source has no parent".into()))?
    } else {
        selected.as_path()
    };
    let canonical_root = fs::canonicalize(anchor)?;
    let selected_canonical = if selected_file {
        canonical_root.join(
            selected
                .file_name()
                .ok_or_else(|| Error::InvalidInput("source has no filename".into()))?,
        )
    } else {
        canonical_root.clone()
    };
    if selected_file
        && ![&selected, &selected_canonical].into_iter().any(|grant| {
            grant_suffix(&candidate, grant).is_some_and(|suffix| suffix.as_os_str().is_empty())
        })
    {
        return Err(Error::InvalidInput("a file source authorizes only the selected file".into()));
    }
    let relative = grant_suffix(&candidate, anchor)
        .or_else(|| grant_suffix(&candidate, &canonical_root))
        .ok_or_else(|| Error::InvalidInput("source path is outside the selected root".into()))?;
    if relative.as_os_str().is_empty() {
        return Err(Error::InvalidInput("source path must name a regular file".into()));
    }
    let mut resolved = canonical_root.clone();
    let mut components = relative.components().peekable();
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            return Err(Error::InvalidInput(
                "source path contains a non-relative component".into(),
            ));
        };
        resolved.push(name);
        let metadata = fs::symlink_metadata(&resolved)?;
        reject_link(&metadata)?;
        if components.peek().is_some() && !metadata.is_dir() {
            return Err(Error::InvalidInput("source ancestor is not a directory".into()));
        }
    }
    let file_metadata = fs::symlink_metadata(&resolved)?;
    reject_link(&file_metadata)?;
    if !file_metadata.is_file() {
        return Err(Error::InvalidInput("source is not a regular file".into()));
    }
    let confirmed_root = fs::symlink_metadata(&selected)?;
    reject_link(&confirmed_root)?;
    if !same_identity(&metadata, &confirmed_root) || fs::canonicalize(anchor)? != canonical_root {
        return Err(changed("selected root changed while validating its path"));
    }
    let canonical_path = fs::canonicalize(&resolved)?;
    if grant_suffix(&canonical_path, &canonical_root).is_none() {
        return Err(Error::InvalidInput("source path escaped its approved root".into()));
    }
    Ok(AuthorizedPath {
        path: canonical_path,
        root: canonical_root,
        mark: FileMark::from(&file_metadata),
    })
}

fn absolute(path: &Path) -> Result<PathBuf> {
    let joined =
        if path.is_absolute() { path.to_owned() } else { std::env::current_dir()?.join(path) };
    let mut normalized = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    return Err(Error::InvalidInput(
                        "source path escapes the filesystem root".into(),
                    ));
                }
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    Ok(normalized)
}

fn reject_link(metadata: &Metadata) -> Result<()> {
    #[cfg(windows)]
    let reparse = {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
    };
    #[cfg(not(windows))]
    let reparse = false;
    if metadata.file_type().is_symlink() || reparse {
        Err(Error::InvalidInput("source symlinks and reparse points are not followed".into()))
    } else {
        Ok(())
    }
}

fn same_identity(left: &Metadata, right: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        left.dev() == right.dev() && left.ino() == right.ino()
    }
    #[cfg(not(unix))]
    {
        left.file_type() == right.file_type() && left.created().ok() == right.created().ok()
    }
}

pub(super) fn matches_facts(
    path: &Path,
    root: &Path,
    expected: Option<&DirectoryIdentity>,
    facts: &str,
) -> bool {
    let Ok(authorized) = authorize(path, root) else { return false };
    if let Some(expected) = expected
        && !super::directory_handle(&authorized.root)
            .and_then(|handle| super::directory_identity(&handle))
            .is_ok_and(|id| id == *expected)
    {
        return false;
    }
    facts::Facts::at(&authorized.path).is_ok_and(|probe| probe.matches_saved(facts))
}

fn open_source(
    path: &Path,
    root: &Path,
    expected: Option<&DirectoryIdentity>,
) -> Result<(AuthorizedPath, File)> {
    let authorized = authorize(path, root)?;
    let input = open_authorized(&authorized, expected)?;
    Ok((authorized, input))
}

fn open_authorized(
    authorized: &AuthorizedPath,
    expected: Option<&DirectoryIdentity>,
) -> Result<File> {
    let input = open_regular(authorized, expected)?;
    let metadata = input.metadata()?;
    if !metadata.is_file() || FileMark::from(&metadata) != authorized.mark {
        return Err(changed("opened file differs from the authorized source"));
    }
    Ok(input)
}

#[cfg(unix)]
fn open_regular(authorized: &AuthorizedPath, expected: Option<&DirectoryIdentity>) -> Result<File> {
    use std::{
        ffi::CString,
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::{ffi::OsStrExt, fs::OpenOptionsExt},
        },
    };
    let mut directory = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&authorized.root)?;
    if let Some(expected) = expected
        && super::grant::file_identity(&directory)? != *expected
    {
        return Err(changed("approved directory was replaced"));
    }
    let relative = authorized
        .path
        .strip_prefix(&authorized.root)
        .map_err(|_| Error::InvalidInput("source path escaped its traversal root".into()))?;
    let mut components = relative.components().peekable();
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            return Err(Error::InvalidInput("invalid relative source path".into()));
        };
        let name = CString::new(name.as_bytes())
            .map_err(|_| Error::InvalidInput("source path contains a NUL byte".into()))?;
        let last = components.peek().is_none();
        let flags = libc::O_RDONLY
            | libc::O_NOFOLLOW
            | libc::O_CLOEXEC
            | if last { libc::O_NONBLOCK } else { libc::O_DIRECTORY };
        // SAFETY: directory owns a live directory descriptor; name is a valid
        // NUL-terminated component. The returned descriptor is owned below.
        let descriptor = unsafe { libc::openat(directory.as_raw_fd(), name.as_ptr(), flags) };
        if descriptor < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        // SAFETY: successful openat returned a new descriptor not owned elsewhere.
        let opened = unsafe { File::from_raw_fd(descriptor) };
        if last {
            return Ok(opened);
        }
        directory = opened;
    }
    Err(Error::InvalidInput("source path has no file component".into()))
}

#[cfg(not(unix))]
fn open_regular(authorized: &AuthorizedPath, expected: Option<&DirectoryIdentity>) -> Result<File> {
    if let Some(expected) = expected {
        let root = super::directory_handle(&authorized.root)?;
        if super::directory_identity(&root)? != *expected {
            return Err(changed("approved directory was replaced"));
        }
        let relative = grant_suffix(&authorized.path, &authorized.root)
            .ok_or_else(|| Error::InvalidInput("source escaped the approved directory".into()))?;
        let mut options = cap_primitives::fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use cap_primitives::fs::OpenOptionsExt;
            options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
        }
        let file = cap_primitives::fs::open(root.as_file(), relative, &options)?;
        reject_link(&file.metadata()?)?;
        return Ok(file);
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000);
    }
    let file = options.open(&authorized.path)?;
    reject_link(&file.metadata()?)?;
    Ok(file)
}

fn read_prefix(
    input: &mut impl Read,
    byte_len: u64,
    mut output: Option<&mut dyn Write>,
    cancel: &dyn Fn() -> bool,
) -> Result<String> {
    let mut digest = Sha256::new();
    let mut buffer = [0u8; BUFFER_BYTES];
    let mut remaining = byte_len;
    while remaining > 0 {
        cancelled(cancel)?;
        let amount = remaining.min(BUFFER_BYTES as u64) as usize;
        let read = input.read(&mut buffer[..amount])?;
        if read == 0 {
            return Err(changed("source was truncated during capture"));
        }
        digest.update(&buffer[..read]);
        if let Some(writer) = output.as_deref_mut() {
            writer.write_all(&buffer[..read])?;
        }
        remaining -= read as u64;
    }
    cancelled(cancel)?;
    let trailing = input.read(&mut buffer[..1])?;
    if trailing != 0 {
        return Err(changed("source grew during capture"));
    }
    Ok(hex::encode(digest.finalize()))
}

fn validate_after(input: &File, path: &Path, root: &Path, before: &AuthorizedPath) -> Result<()> {
    let after = authorize(path, root).map_err(changed_if_missing)?;
    if after.path != before.path
        || after.root != before.root
        || after.mark != before.mark
        || FileMark::from(&input.metadata()?) != before.mark
    {
        return Err(changed("source changed while its bytes were read"));
    }
    Ok(())
}

fn changed_if_missing(error: Error) -> Error {
    match error {
        Error::Io(error) if error.kind() == std::io::ErrorKind::NotFound => {
            changed("source disappeared after inspection")
        }
        other => other,
    }
}

fn changed(reason: &str) -> Error {
    Error::SourceChanged(reason.into())
}

fn cancelled(cancel: &dyn Fn() -> bool) -> Result<()> {
    if cancel() { Err(Error::Cancelled) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recent_lane_read_requires_grant_bound_digest_verification() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("recent");
        fs::write(&path, b"fresh bytes").unwrap();
        let files = SourceFiles::default();
        let (snapshot, ()) = files
            .inspect_stream(&path, temp.path(), None, |reader, len| {
                Ok((read_prefix(&mut &mut *reader, len, None, &|| false)?, ()))
            })
            .unwrap();
        let before = files.bytes_read();
        files.confirm_prepared(&path, temp.path(), &snapshot, None, &|| false).unwrap();
        assert_eq!(files.bytes_read() - before, snapshot.byte_len);
    }
}
