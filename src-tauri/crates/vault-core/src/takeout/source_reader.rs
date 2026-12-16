//! Responsibilities: bound memory while consuming local files and ZIP entries.
//! Not responsible for: classification, parser rules or database writes.
//! Failure modes: whole-file allocation, a ZIP entry outlives its archive, I/O
//! failures or ZIP checksum errors after a JSON value disappear. Tests: Takeout import and parser reader_tests.
use super::*;
use std::io::{self, BufReader, Read};

/// Check at buffer refills so a long preview or quarantine copy can stop during a single entry.
struct CheckedReader<'a, R> {
    source: R,
    cancel: &'a vault_store::CancelToken,
}

impl<R: Read> Read for CheckedReader<'_, R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.cancel.check().map_err(io::Error::other)?;
        self.source.read(bytes)
    }
}

pub(super) fn with_reader<T>(
    source: &Path,
    file: &TakeoutFile,
    cancel: &vault_store::CancelToken,
    read: impl FnOnce(&mut dyn Read) -> Result<T>,
) -> Result<T> {
    cancel.check()?;
    let result = if file.from_zip {
        let mut zip = ZipArchive::new(fs::File::open(source)?)?;
        let entry = zip.by_name(&file.path)?;
        let size = entry.size();
        // Validate the JSON through its last declared byte. The final read below checks
        // the ZIP CRC after the importer commits its parsed prefix, as for older exports.
        let mut reader = BufReader::new(CheckedReader { source: entry, cancel });
        finish(&mut reader, cancel, |reader| read(&mut reader.take(size)))
    } else {
        let source = fs::File::open(&file.path)?;
        finish(&mut BufReader::new(CheckedReader { source, cancel }), cancel, read)
    };
    cancel.check()?;
    result
}

fn finish<T>(
    reader: &mut dyn Read,
    cancel: &vault_store::CancelToken,
    read: impl FnOnce(&mut dyn Read) -> Result<T>,
) -> Result<T> {
    let result = read(reader)?;
    // A successful callback must also pass the transport and ZIP checks at EOF.
    let mut bytes = [0; 8192];
    loop {
        cancel.check()?;
        if reader.read(&mut bytes)? == 0 {
            break;
        }
    }
    Ok(result)
}
