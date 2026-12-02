//! Exercise the worker's unfiltered discovery and preview with conflicting native
//! tool settings. Neither path may open or enumerate a decoy directory.
use agent_history::capture::{default_sources, known_sources};
use serde_json::{from_value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};
use vault_worker::{VaultSession, data_kinds::preview};

const CHILD: &str = "PATHKEEP_DISCOVERY_TEST_ROOT";
const OVERRIDE: &str = "CHB_AGENT_TOOLS_HOME";
const BODY: &str = "conversations/0e0c7b2a-1f3d-4c5e-8a9b-0c1d2e3f4a5b.pb";
/// Every tool's folder under the override, in discovery order, with one file and whether the
/// preview counts it: Devin's store is checked as a database, and seven bytes aren't one.
const ROOTS: [(&str, &str, bool); 10] = [
    (".claude", "projects/project/main.jsonl", true),
    (".codex", "sessions/rollout-main.jsonl", true),
    (".pi/agent", "sessions/main.jsonl", true),
    (".dsh", "sessions/project/session.v1.jsonl", true),
    (DEVIN, "sessions.db", false),
    (".gemini/antigravity", BODY, true),
    (".gemini/antigravity-cli", BODY, true),
    (".gemini/antigravity-ide", BODY, true),
    (".gemini/antigravity-backup", BODY, true),
    ("Claude", "claude-code-sessions/account/session.json", true),
];
#[cfg(windows)]
const DEVIN: &str = "devin/cli";
#[cfg(not(windows))]
const DEVIN: &str = ".local/share/devin/cli";

#[test]
fn one_override_isolates_presence_preview_and_capture_defaults() {
    if let Some(root) = std::env::var_os(CHILD) {
        if std::env::var_os(OVERRIDE).unwrap().is_empty() {
            assert!(known_sources().is_empty());
            assert!(default_sources().is_empty());
            check_empty_preview(json!({"purpose":"enable"}));
            check_empty_preview(json!({"purpose":"rescan","tools":["pi"]}));
            for invalid in [json!({"tools":[]}), json!({"rootIds":["invalid"]})] {
                let mut req = invalid;
                req["purpose"] = json!("rescan");
                assert!(
                    preview::start(&VaultSession::default(), from_value(req).unwrap()).is_err()
                );
            }
        } else if !Path::new(&root).exists() {
            assert_eq!(known_sources().len(), ROOTS.len());
            assert!(default_sources().is_empty());
            check_empty_preview(json!({"purpose":"enable"}));
        } else {
            check_worker(&PathBuf::from(root));
        }
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let isolated = temp.path().join("tool fixtures");
    for (root, file, _) in ROOTS {
        let path = isolated.join(root).join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"fixture").unwrap();
    }

    let decoy = temp.path().join("ordinary home");
    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", "one_override_isolates_presence_preview_and_capture_defaults"])
        .env(CHILD, &isolated)
        .env(OVERRIDE, &isolated)
        .env("CHB_PROJECT_ROOT", temp.path().join("archive"))
        .env("HOME", &decoy)
        .env("USERPROFILE", &decoy)
        .env("XDG_CONFIG_HOME", &decoy)
        .env("XDG_DATA_HOME", &decoy);

    let mut watched = Vec::new();
    for variable in [
        "CLAUDE_CONFIG_DIR",
        "CODEX_HOME",
        "CODEX_SQLITE_HOME",
        "PI_CODING_AGENT_DIR",
        "PI_CODING_AGENT_SESSION_DIR",
        "DSH_HOME",
    ] {
        let dir = decoy.join(variable);
        child.env(variable, &dir);
        watched.push(dir);
    }
    // Cover the ordinary Claude Desktop locations too, including macOS where
    // changing the native tool variables doesn't redirect application data.
    watched.extend([decoy.join("Claude"), decoy.join("Library/Application Support/Claude")]);
    // Devin follows XDG_DATA_HOME (here the decoy) or ~/.local/share; Antigravity lives in ~/.gemini.
    watched.extend([decoy.join("devin/cli"), decoy.join(".local/share/devin/cli")]);
    watched.extend(
        ["antigravity", "antigravity-cli", "antigravity-ide", "antigravity-backup"]
            .map(|name| decoy.join(".gemini").join(name)),
    );
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
    for dir in watched.clone() {
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sentinel.jsonl");
        fs::write(&file, b"outside").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .set_times(fs::FileTimes::new().set_accessed(old))
            .unwrap();
        #[cfg(unix)]
        fs::File::open(&dir).unwrap().set_times(fs::FileTimes::new().set_accessed(old)).unwrap();
        watched.push(file);
    }
    #[cfg(target_os = "linux")]
    let opens = watch_opens(&watched);
    let status = child.status().unwrap();
    let empty_status = child.env(OVERRIDE, "").status().unwrap();
    let missing = temp.path().join("no-tools-installed");
    let missing_status = child.env(OVERRIDE, &missing).env(CHILD, &missing).status().unwrap();
    for path in watched {
        let meta = fs::metadata(&path).unwrap();
        if cfg!(unix) || meta.is_file() {
            assert_eq!(meta.accessed().unwrap(), old, "accessed {}", path.display());
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::io::Read;
        let error = (&opens).read(&mut [0; 4096]).expect_err("opened a decoy");
        assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
    }
    assert!(status.success() && empty_status.success() && missing_status.success());
}

fn check_empty_preview(request: serde_json::Value) {
    let mut frames =
        preview::start(&VaultSession::default(), from_value(request).unwrap()).unwrap();
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        while let Some(frame) = frames.next_frame().await {
            if frame["type"] == "finished" {
                assert_eq!(frame["payload"]["rows"], json!([]));
                assert_eq!(frame["payload"]["totals"]["files"], "0");
                return;
            }
        }
        panic!("empty preview lost its report");
    });
}

fn check_worker(home: &Path) {
    // The rows show each folder the way the system writes it: `\` on Windows.
    let expected: Vec<_> = ROOTS
        .iter()
        .map(|(name, ..)| name.split('/').fold(home.to_owned(), |path, part| path.join(part)))
        .collect();
    let paths = |roots: Vec<agent_history::SourceRoot>| {
        roots.into_iter().map(|r| r.root).collect::<Vec<_>>()
    };
    fs::rename(home.join(".dsh"), home.join("removed-tool")).unwrap();
    assert_eq!(paths(known_sources()), expected);
    assert_eq!(
        paths(default_sources()),
        expected.clone().into_iter().filter(|p| !p.ends_with(".dsh")).collect::<Vec<_>>()
    );
    fs::rename(home.join("removed-tool"), home.join(".dsh")).unwrap();
    let read =
        preview::detect(from_value(json!({"kinds":["agent-history"]})).unwrap(), None).unwrap();
    let rows = read["sources"].as_array().unwrap();
    assert_eq!(rows.len(), expected.len());
    for (row, path) in rows.iter().zip(&expected) {
        assert_eq!(row["path"], json!(path));
        assert_eq!(row["found"], true);
    }
    let mut frames =
        preview::start(&VaultSession::default(), from_value(json!({"purpose":"enable"})).unwrap())
            .unwrap();
    let report =
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(
            async {
                while let Some(frame) = frames.next_frame().await {
                    if frame["type"] == "finished" {
                        return frame["payload"].clone();
                    }
                }
                panic!("preview closed without inventory");
            },
        );
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), expected.len());
    for ((row, path), (.., counted)) in rows.iter().zip(&expected).zip(ROOTS) {
        assert_eq!(row["path"], json!(path));
        let (files, bytes) = if counted { ("1", "7") } else { ("0", "0") };
        assert_eq!(row["counts"]["files"], files, "{}", path.display());
        assert_eq!(row["counts"]["sourceBytes"], bytes, "{}", path.display());
    }
    assert_eq!(paths(default_sources()), expected);
}

#[cfg(target_os = "linux")]
fn watch_opens(paths: &[PathBuf]) -> fs::File {
    use std::{
        ffi::CString,
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::ffi::OsStrExt,
        },
    };
    let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    assert!(fd >= 0);
    let file = unsafe { fs::File::from_raw_fd(fd) };
    for path in paths {
        let path = CString::new(path.as_os_str().as_bytes()).unwrap();
        assert!(
            unsafe { libc::inotify_add_watch(file.as_raw_fd(), path.as_ptr(), libc::IN_OPEN) } >= 0
        );
    }
    file
}
