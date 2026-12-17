//! Every program the app starts goes through `vault_build::command`, which keeps a console
//! program from opening a console window on Windows (`vault-build/src/process.rs`). A plain
//! `Command::new` somewhere in the app's code would bring the window back, once per backup or
//! unlock, and only on Windows, where nobody working on macOS or Linux sees it.
//!
//! The check reads the source: the app's own crate and every crate under `crates/`, test code
//! left out. Test code is a file named `tests.rs` or `*_tests.rs`, a file under a `tests`
//! folder, a crate's `test_support.rs`, the search benchmark (built only for tests), and a
//! file's own tests: everything from a `#[cfg(test)]` line followed by `mod … {` on, where this
//! code base puts them.
//!
//! Failure modes: a new `Command::new` in the app's code; a file this check takes for test code
//! that the app builds (the rule above is the code base's own layout).

use std::{
    fs,
    path::{Path, PathBuf},
};

/// The two places that may call `Command::new`: the helper itself, and the CLI's start of the
/// background app, which `DETACHED_PROCESS` keeps without a console.
const ALLOWED: &[&str] =
    &["crates/vault-build/src/process.rs", "crates/vault-owner-ipc/src/launch.rs"];

/// Test-only modules whose names don't say so: `#[cfg(all(test, unix))] mod benchmark;`.
const TEST_ONLY: &[&str] =
    &["crates/vault-core/src/search/benchmark.rs", "crates/vault-core/src/search/benchmark/"];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" {
                sources(&path, out);
            }
        } else if name.ends_with(".rs")
            && name != "tests.rs"
            && !name.ends_with("_tests.rs")
            && name != "test_support.rs"
        {
            out.push(path);
        }
    }
}

#[test]
fn the_app_starts_every_program_without_a_console_window() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    sources(&root.join("src"), &mut files);
    for krate in fs::read_dir(root.join("crates")).unwrap() {
        let src = krate.unwrap().path().join("src");
        if src.is_dir() {
            sources(&src, &mut files);
        }
    }
    assert!(files.len() > 100, "found only {} source files under {}", files.len(), root.display());
    let mut found = Vec::new();
    for file in files {
        let relative = file.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        if ALLOWED.contains(&relative.as_str())
            || TEST_ONLY.iter().any(|test| relative.starts_with(test))
        {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        for (number, line) in lines.iter().enumerate() {
            let opens_tests = line.trim() == "#[cfg(test)]"
                && lines.get(number + 1).is_some_and(|next| {
                    let next = next.trim();
                    (next.starts_with("mod ") || next.starts_with("pub(crate) mod "))
                        && next.ends_with('{')
                });
            if opens_tests {
                break;
            }
            if line.contains("Command::new(") {
                found.push(format!("{relative}:{}: {}", number + 1, line.trim()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "start these through vault_build::command, or Windows opens a console window for each:\n{}",
        found.join("\n")
    );
}
