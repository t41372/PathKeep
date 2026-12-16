//! Times what encrypting the archive's side files would cost, so the trade-off between keeping
//! them plaintext and encrypting them is decided on numbers. Two shapes:
//! - one large file, like a browser checkpoint (a full copy of the browser's History): a plain
//!   copy with fsync and a SHA-256 of the bytes, which is what a checkpoint costs today, against
//!   streaming it through the artifact codec, and decrypting it back into a plain file the
//!   parser can open;
//! - many small files, like stored page text (at most 12,000 characters each): a plain write and
//!   rename, the same with a flush to the disk, and an encrypted one through the same codec,
//!   which flushes each file.
//!
//! Run it in release, with a folder on the disk to measure and the large file's size in MiB:
//! `cargo run --release -p vault-crypto --example artifact_throughput -- <dir> [MiB] [files]`.
//! On the target machine run it under the same CPU and memory limits as the app (`perf/linux.sh`
//! uses four CPUs and 8 GB). The folder is emptied before and after.
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    time::Instant,
};
use vault_crypto::{DataKey, decrypt_artifact, encrypt_artifact};
use zeroize::Zeroizing;

fn main() {
    let mut args = std::env::args().skip(1);
    let root = std::path::PathBuf::from(args.next().expect("a folder to measure in"));
    let mib: u64 = args.next().map_or(1024, |v| v.parse().expect("MiB"));
    let files: usize = args.next().map_or(20_000, |v| v.parse().expect("file count"));
    if root.exists() {
        fs::remove_dir_all(&root).expect("emptying the folder");
    }
    fs::create_dir_all(&root).expect("creating the folder");
    let key = DataKey::from_bytes(Zeroizing::new([0x42; 32]));

    let source = root.join("History");
    write_source(&source, mib);
    let bytes = mib * 1024 * 1024;
    println!("large file: {mib} MiB");

    for round in 1..=3 {
        let plain = root.join(format!("plain-{round}"));
        let started = Instant::now();
        let digest = copy_plain(&source, &plain);
        report("plain copy + fsync + sha256", round, bytes, started);

        let sealed = root.join(format!("sealed-{round}"));
        fs::create_dir_all(&sealed).unwrap();
        let started = Instant::now();
        let (written, sealed_digest) = encrypt(&source, &sealed, &key);
        report("encrypt + fsync + sha256", round, bytes, started);
        assert_eq!(written, bytes);
        assert_eq!(digest, sealed_digest);

        let opened = root.join(format!("opened-{round}"));
        let started = Instant::now();
        let mut output = fs::File::create(&opened).unwrap();
        let read = decrypt_artifact(&sealed, "History", &key, &mut output, || false).unwrap();
        output.sync_all().unwrap();
        report("decrypt to a plain file + fsync", round, bytes, started);
        assert_eq!(read, bytes);

        let stored = fs::metadata(sealed.join("History")).unwrap().len();
        if round == 1 {
            println!("  stored size: {stored} bytes for {bytes} ({:+} bytes)", stored - bytes);
        }
        for path in [&plain, &opened] {
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir_all(&sealed).unwrap();
    }
    fs::remove_file(&source).unwrap();

    println!("small files: {files} × 12,000 bytes");
    let text = vec![b'x'; 12_000];
    for round in 1..=3 {
        let plain = root.join(format!("text-plain-{round}"));
        let started = Instant::now();
        for n in 0..files {
            let dir = plain.join(format!("{:02x}", n % 256));
            fs::create_dir_all(&dir).unwrap();
            let target = dir.join(format!("{n}.txt"));
            let temp = dir.join(format!("{n}.tmp"));
            fs::write(&temp, &text).unwrap();
            fs::rename(&temp, &target).unwrap();
        }
        report_files("plain write + rename", round, files, started);

        // The encrypted write ends with a flush to the disk; this is the plain write with the
        // same flush, to tell the cost of the flush from the cost of the encryption.
        let flushed = root.join(format!("text-flushed-{round}"));
        let started = Instant::now();
        for n in 0..files {
            let dir = flushed.join(format!("{:02x}", n % 256));
            fs::create_dir_all(&dir).unwrap();
            let target = dir.join(format!("{n}.txt"));
            let temp = dir.join(format!("{n}.tmp"));
            let mut file = fs::File::create(&temp).unwrap();
            file.write_all(&text).unwrap();
            file.sync_data().unwrap();
            fs::rename(&temp, &target).unwrap();
        }
        report_files("plain write + flush + rename", round, files, started);
        fs::remove_dir_all(&flushed).unwrap();

        let sealed = root.join(format!("text-sealed-{round}"));
        let started = Instant::now();
        for n in 0..files {
            let dir = sealed.join(format!("{:02x}", n % 256));
            fs::create_dir_all(&dir).unwrap();
            encrypt_artifact(&dir, &format!("{n}.txt"), &key, &mut text.as_slice(), || false)
                .unwrap();
        }
        report_files("encrypt + fsync", round, files, started);

        let started = Instant::now();
        for n in 0..files {
            let dir = sealed.join(format!("{:02x}", n % 256));
            let mut out = Vec::with_capacity(12_000);
            decrypt_artifact(&dir, &format!("{n}.txt"), &key, &mut out, || false).unwrap();
            assert_eq!(out.len(), 12_000);
        }
        report_files("decrypt", round, files, started);
        fs::remove_dir_all(&plain).unwrap();
        fs::remove_dir_all(&sealed).unwrap();
    }
    fs::remove_dir_all(&root).unwrap();
}

/// Bytes that don't compress or repeat, so no layer can shortcut them.
fn write_source(path: &Path, mib: u64) {
    let mut file = fs::File::create(path).unwrap();
    let mut block = vec![0u8; 1024 * 1024];
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..mib {
        for chunk in block.chunks_mut(8) {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            chunk.copy_from_slice(&state.to_le_bytes());
        }
        file.write_all(&block).unwrap();
    }
    file.sync_all().unwrap();
}

/// What a checkpoint does today: copy, fsync, and hash the copy.
fn copy_plain(source: &Path, target: &Path) -> [u8; 32] {
    fs::copy(source, target).unwrap();
    fs::File::open(target).unwrap().sync_all().unwrap();
    let mut hasher = Sha256::new();
    let mut file = fs::File::open(target).unwrap();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let n = file.read(&mut buffer).unwrap();
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    hasher.finalize().into()
}

/// The encrypted checkpoint: one pass that hashes the plaintext and encrypts it.
fn encrypt(source: &Path, dir: &Path, key: &DataKey) -> (u64, [u8; 32]) {
    struct Hashing<R> {
        inner: R,
        hasher: Sha256,
    }
    impl<R: Read> Read for Hashing<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.hasher.update(&buf[..n]);
            Ok(n)
        }
    }
    let mut input = Hashing { inner: fs::File::open(source).unwrap(), hasher: Sha256::new() };
    let written = encrypt_artifact(dir, "History", key, &mut input, || false).unwrap();
    (written, input.hasher.finalize().into())
}

fn report(what: &str, round: u32, bytes: u64, started: Instant) {
    let seconds = started.elapsed().as_secs_f64();
    let rate = bytes as f64 / seconds / 1024.0 / 1024.0;
    println!("  round {round} {what}: {:.0} ms, {rate:.0} MiB/s", seconds * 1000.0);
}

fn report_files(what: &str, round: u32, files: usize, started: Instant) {
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "  round {round} {what}: {:.0} ms, {:.1} µs per file",
        seconds * 1000.0,
        seconds * 1e6 / files as f64
    );
}
