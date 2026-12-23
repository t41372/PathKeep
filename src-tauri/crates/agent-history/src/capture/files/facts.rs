//! Filesystem evidence for skipping a native read. A probe never grants authority
//! to read a source and a successful comparison never creates new evidence.
use std::{
    fs::{self, File},
    io,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

/// Device and file number, length, modification and change times. Seconds and
/// nanoseconds are kept separately so no platform timestamp is rounded.
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Facts {
    device: u64,
    file: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Facts {
    fn encode(&self) -> String {
        serde_json::to_string(self).expect("integer file facts")
    }

    /// The Unix device number can change between backups of the same file.
    pub(crate) fn matches_saved(&self, text: &str) -> bool {
        let Ok(saved) = serde_json::from_str::<Self>(text) else { return false };
        #[cfg(unix)]
        let saved = Self { device: self.device, ..saved };
        *self == saved
    }

    fn old_enough(&self, started: SystemTime) -> bool {
        let Ok(started) = started.duration_since(UNIX_EPOCH) else { return false };
        let changed = i128::from(self.changed.0) * 1_000_000_000 + i128::from(self.changed.1);
        started.as_nanos() as i128 - changed >= 2_000_000_000
    }

    #[cfg(unix)]
    fn from_metadata(meta: fs::Metadata) -> io::Result<Self> {
        Self::from_pinned(&cap_primitives::fs::Metadata::from_just_metadata(meta))
    }

    #[cfg(unix)]
    pub(crate) fn from_pinned(meta: &cap_primitives::fs::Metadata) -> io::Result<Self> {
        use cap_primitives::fs::MetadataExt;
        if !meta.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self {
            device: meta.dev(),
            file: meta.ino(),
            size: meta.len(),
            modified: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()),
        })
    }

    #[cfg(unix)]
    fn opened(file: &File) -> io::Result<Self> {
        Self::from_metadata(file.metadata()?)
    }

    #[cfg(windows)]
    fn opened(file: &File) -> io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandleEx,
        };
        let info = winapi_util::file::information(file)?;
        super::reject_link(&file.metadata()?).map_err(io::Error::other)?;
        let mut basic = std::mem::MaybeUninit::<FILE_BASIC_INFO>::uninit();
        // SAFETY: the handle stays open and the buffer holds exactly one FILE_BASIC_INFO.
        if unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileBasicInfo,
                basic.as_mut_ptr().cast(),
                size_of::<FILE_BASIC_INFO>() as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the preceding call filled the buffer.
        let basic = unsafe { basic.assume_init() };
        // Some volumes cannot supply a file index or all basic timestamps.
        if info.file_index() == 0 || basic.ChangeTime == 0 || basic.LastWriteTime == 0 {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let time = |ticks: i64| {
            (ticks.div_euclid(10_000_000) - 11_644_473_600, ticks.rem_euclid(10_000_000) * 100)
        };
        Ok(Self {
            device: info.volume_serial_number(),
            file: info.file_index(),
            size: file.metadata()?.len(),
            modified: time(basic.LastWriteTime),
            changed: time(basic.ChangeTime),
        })
    }

    pub(crate) fn at(path: &Path) -> io::Result<Self> {
        #[cfg(unix)]
        {
            Self::from_metadata(fs::symlink_metadata(path)?)
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
                FILE_SHARE_READ, FILE_SHARE_WRITE,
            };
            let file = fs::OpenOptions::new()
                .access_mode(FILE_READ_ATTRIBUTES)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)?;
            Self::opened(&file)
        }
    }

    fn witness(&self, path: &Path, file: &File) -> Option<String> {
        (Self::opened(file).ok()?.eq(self) && Self::at(path).ok()?.eq(self)).then(|| self.encode())
    }

    pub(super) fn verified(self, path: &Path, file: &File, started: SystemTime) -> Option<String> {
        self.old_enough(started).then(|| self.witness(path, file)).flatten()
    }
}
