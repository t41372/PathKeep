//! Bound preview memory and publish only verified quarantine entries.
use super::*;
use std::io::Write;

#[cfg(target_os = "linux")]
#[test]
fn bounded_input_preview_of_a_large_compressed_entry() {
    const INPUT: &str = "PATHKEEP_PREVIEW_LIMIT_FIXTURE";
    if let Some(path) = std::env::var_os(INPUT) {
        // Allow for the child’s existing test harness and shared library mappings.
        let stats = fs::read_to_string("/proc/self/statm").unwrap();
        let mapped = stats.split_whitespace().next().unwrap().parse::<u64>().unwrap()
            * unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
        let limit =
            libc::rlimit { rlim_cur: mapped + 16 * 1024 * 1024, rlim_max: libc::RLIM_INFINITY };
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_AS, &limit) }, 0);
        let report = inspect_takeout(
            &sample_paths(Path::new(&path).parent().unwrap()),
            &TakeoutRequest { source_path: Path::new(&path).display().to_string(), dry_run: true },
        )
        .unwrap();
        assert_eq!(report.candidate_items, 1);
        assert_eq!(report.preview_entries.len(), 1);
        return;
    }
    let dir = tempdir().unwrap();
    let path = dir.path().join("large.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    zip.start_file(
        "Chrome/BrowserHistory.json",
        zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated),
    )
    .unwrap();
    zip.write_all(br#"{"Browser History":["#).unwrap();
    let padding = [b' '; 65536];
    for _ in 0..640 {
        zip.write_all(&padding).unwrap();
    }
    zip.write_all(br#"{"url":"https://large.test","time_usec":1000000}]}"#).unwrap();
    zip.finish().unwrap();
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("bounded_input_preview_of_a_large_compressed_entry")
        .arg("--nocapture")
        .env(INPUT, &path)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "preview exceeded the memory limit or lost the record: {}",
        String::from_utf8_lossy(&child.stderr)
    );
}

#[test]
fn bounded_input_quarantine_preserves_the_previous_copy_on_crc_failure() {
    let dir = tempdir().unwrap();
    let archive = dir.path().join("review.zip");
    let paths = sample_paths(dir.path());
    let entry = "Chrome/History-extra.json";
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file(entry, zip::write::SimpleFileOptions::default()).unwrap();
    zip.write_all(b"new bytes").unwrap();
    let mut bytes = zip.finish().unwrap().into_inner();
    let central = bytes.windows(4).position(|b| b == b"PK\x01\x02").unwrap();
    bytes[central + 16..central + 20].fill(0);
    fs::write(&archive, bytes).unwrap();
    let destination = paths.quarantine_dir.join("review").join(entry);
    fs::create_dir_all(destination.parent().unwrap()).unwrap();
    fs::write(&destination, b"verified").unwrap();
    let file = TakeoutFile { path: entry.into(), from_zip: true };
    assert!(
        inspect::quarantine_takeout_file(&paths, &archive, &file, &vault_store::CancelToken::new())
            .is_err()
    );
    assert_eq!(fs::read(&destination).unwrap(), b"verified");
    assert_eq!(fs::read_dir(destination.parent().unwrap()).unwrap().count(), 1);
}
