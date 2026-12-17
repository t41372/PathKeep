//! Compare a Windows path to its grant one component at a time. File identity,
//! reparse-point checks and the actual open belong to the source reader.
use std::{
    ffi::OsStr,
    path::{Component, Path, Prefix},
};

pub(super) fn suffix<'a>(path: &'a Path, root: &Path) -> Option<&'a Path> {
    let mut parts = path.components();
    for expected in root.components() {
        let actual = parts.next()?;
        let equal = match (actual, expected) {
            (Component::Prefix(a), Component::Prefix(b)) => same_prefix(a.kind(), b.kind()),
            (Component::Normal(a), Component::Normal(b)) => same_name(a, b),
            _ => actual == expected,
        };
        if !equal {
            return None;
        }
    }
    Some(parts.as_path())
}

fn same_prefix(left: Prefix<'_>, right: Prefix<'_>) -> bool {
    match (left, right) {
        (Prefix::Disk(a) | Prefix::VerbatimDisk(a), Prefix::Disk(b) | Prefix::VerbatimDisk(b)) => {
            a.eq_ignore_ascii_case(&b)
        }
        _ => left == right,
    }
}

fn same_name(left: &OsStr, right: &OsStr) -> bool {
    if left.eq_ignore_ascii_case(right) {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};
        let a: Vec<_> = left.encode_wide().collect();
        let b: Vec<_> = right.encode_wide().collect();
        // Native components fit in an i32. Both buffers live through the call.
        unsafe {
            CompareStringOrdinal(a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32, 1)
                == CSTR_EQUAL
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_grants_match_drive_and_name_components() {
        assert!(same_prefix(Prefix::Disk(b'C'), Prefix::VerbatimDisk(b'c')));
        assert!(!same_prefix(Prefix::Disk(b'C'), Prefix::VerbatimDisk(b'D')));
        let grant = Path::new("Profiles/Approved");
        assert_eq!(
            suffix(Path::new("profiles/APPROVED/Output.txt"), grant),
            Some(Path::new("Output.txt"))
        );
        assert_eq!(suffix(Path::new("profiles/Approved-other/Output.txt"), grant), None);
        #[cfg(windows)]
        assert_eq!(
            suffix(
                Path::new("c:/PROFILES/approved/Output.txt"),
                Path::new(r"\\?\C:\Profiles\Approved")
            ),
            Some(Path::new("Output.txt"))
        );
    }
}
