//! Responsibilities: what a backup spends on files that have not changed since the last one: the
//! bytes it reads from the tools' folders and the store jobs it sends.
//! Not responsible for: what a changed file costs (`capture_round_trips.rs`), or timing.
//! Failure modes: every backup reads every file whole to learn that it hasn't changed (2026-12-02,
//! the user's scheduled backups: 22 to 28 changed files, about 23.6 GB read and 15 to 20 minutes
//! each, on an M5 Max); an unchanged file costs a store job or more of its own; a file rewritten
//! in place, its size and modification time put back, is taken as unchanged and the new content
//! is never saved; an unchanged database, exported again every backup, leaves its copy behind
//! each time (2026-12-13: 140 Antigravity databases left about 136 copies per backup, and the
//! cleanup took four).
// Each test file uses a few of the shared builders.
#[allow(dead_code)]
mod support;

use agent_history::{
    AgentHistoryResources, Archive, Harness, SourceRoot,
    capture::{BackupOptions, BackupReport, directory_handle, directory_identity},
    schema_steps,
};
use std::{fs, path::Path, sync::Arc};
use support::native::{
    CLAUDE_PROJECT, TIME, claude_main, claude_reply, claude_user, codex_meta, codex_reply,
    codex_rollout, codex_user,
};
use vault_store::{Db, Store};

const ROLES: [Db; 2] = [Db::AgentHistoryEvidence, Db::AgentHistoryReadModel];

/// A fresh encrypted archive with the capture roles, as the desktop opens it.
fn encrypted_archive(root: &Path) -> (Arc<Archive>, Arc<Store>) {
    use vault_crypto::{DataKey, TempCryptIo};
    use vault_layout::ArtifactId;
    use vault_store::Config;

    fs::create_dir(root).unwrap();
    let key = DataKey::from_bytes(zeroize::Zeroizing::new([43; 32]));
    let mut config = Config::new(root);
    config.databases = vec![Db::Scratch, ROLES[0], ROLES[1]];
    config.pair_seals = true;
    for db in ROLES {
        config.migrations.register(db, schema_steps(db));
    }
    config.keys =
        Db::ALL.map(|db| Some(*key.derive(vault_layout::database_spec(db).key).expose_bytes()));
    config.io = Some(TempCryptIo::new(&key).unwrap());
    let index = ArtifactId::AgentHistorySearch;
    let resources = AgentHistoryResources {
        search_path: vault_layout::path(root, index),
        search_key: Some(key.derive(vault_layout::spec(index).file_key.unwrap())),
    };
    let store = Arc::new(Store::open(config).unwrap());
    let archive = Arc::new(
        Archive::from_store_controlled(store.clone(), resources, &Default::default()).unwrap(),
    );
    (archive, store)
}

/// `claude` Claude Code conversations and `codex` Codex rollouts of about 40 KB each: long
/// enough that reading them shows.
fn corpus(root: &Path, claude: usize, codex: usize) {
    let cwd = "/synthetic/work";
    let long = "a sentence of a long answer, repeated so the file has some size. ".repeat(600);
    let codex_root = root.join("codex");
    let root = root.join("claude");
    for n in 0..claude {
        let session = format!("00000000-0000-4000-8000-{n:012}");
        claude_main(
            &root,
            &session,
            &[
                claude_user(&session, "u", None, cwd, &format!("question {n}")),
                claude_reply(&session, "a", "u", cwd, &long),
            ],
        );
    }
    for n in 0..codex {
        let thread = format!("10000000-0000-4000-8000-{n:012}");
        codex_rollout(
            &codex_root,
            TIME,
            &thread,
            &[codex_meta(&thread, cwd), codex_user("a question"), codex_reply(&thread, "r", &long)],
        );
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    files: u64,
    roots: [SourceRoot; 2],
    archive: Arc<Archive>,
    store: Arc<Store>,
}

struct Backup {
    report: BackupReport,
    read: u64,
    /// Store jobs it sent, all databases and both kinds together.
    jobs: u64,
    /// Pages the stores' live data grew by, both databases together.
    grew: i64,
}

impl Fixture {
    fn new(claude: usize, codex: usize) -> Self {
        let dir = tempfile::tempdir().unwrap();
        // The grant names the folder as the system resolves it (macOS's temp folder is a link).
        let base = dir.path().canonicalize().unwrap();
        corpus(&base, claude, codex);
        // A file changed less than two seconds before a backup read it is read again by the next
        // one, whatever its times say (a write in the same clock tick can't be told apart). The
        // user's files are older than that when a scheduled backup comes.
        std::thread::sleep(std::time::Duration::from_millis(2_100));
        let roots = [
            SourceRoot { harness: Harness::ClaudeCode, root: base.join("claude") },
            SourceRoot { harness: Harness::Codex, root: base.join("codex") },
        ];
        let (archive, store) = encrypted_archive(&dir.path().join("archive"));
        Self { _dir: dir, files: (claude + codex) as u64, roots, archive, store }
    }

    fn backup(&self) -> Backup {
        let grants = self
            .roots
            .iter()
            .map(|r| {
                (r.root.clone(), directory_identity(&directory_handle(&r.root).unwrap()).unwrap())
            })
            .collect();
        let lease = self
            .archive
            .reserve_backup(BackupOptions {
                approved_directories: Some(grants),
                ..Default::default()
            })
            .unwrap();
        let jobs = || {
            ROLES.iter().map(|db| self.store.metrics(*db)).map(|m| m.read_jobs + m.write_jobs).sum()
        };
        let before: u64 = jobs();
        let size_before = self.live_pages();
        let report =
            lease.execute(self.archive.start_backup_run().unwrap(), &self.roots, vec![]).unwrap();
        assert_eq!(report.status, "complete", "{:?}", report.issues);
        let jobs = jobs() - before;
        Backup {
            read: lease.source_bytes_read(),
            jobs,
            grew: self.live_pages() - size_before,
            report,
        }
    }

    #[cfg(unix)]
    fn renumber_volume(&self) {
        let observed = self
            .store
            .write(
                Db::AgentHistoryEvidence,
                vault_store::Priority::Interactive,
                support::native::previous_mount_facts,
            )
            .unwrap();
        assert_eq!(observed as u64, self.files, "each file must have a previous observation");
    }

    /// Pages the stores use, free pages left out, both databases together.
    fn live_pages(&self) -> i64 {
        ROLES
            .iter()
            .map(|db| {
                let (pages, free) = self.store.read(*db, |s| s.page_counts()).unwrap();
                pages - free
            })
            .sum()
    }
}

/// A first backup and then one with nothing changed.
fn unchanged_backup(claude: usize, codex: usize) -> Backup {
    let fixture = Fixture::new(claude, codex);
    let first = fixture.backup();
    assert_eq!(first.report.captured, fixture.files);
    #[cfg(unix)]
    fixture.renumber_volume();
    let second = fixture.backup();
    println!(
        "files={} first: read={} jobs={}; nothing changed: read={} jobs={} grew={}",
        fixture.files, first.read, first.jobs, second.read, second.jobs, second.grew
    );
    assert_eq!((second.report.captured, second.report.unchanged), (0, fixture.files));
    assert!(
        second.read * 100 <= first.read,
        "a backup with nothing changed read {} bytes of the tools' {} files; the first read {}",
        second.read,
        fixture.files,
        first.read
    );
    second
}

/// Measured 2026-12-02: a scheduled backup that found 22 changed files among about 51,700 read
/// about 23.6 GB. Whether a file changed is told by what the file system says about it, as
/// `backup-integrity.md` does for a browser's history file; only a file it says changed is read.
///
/// What a backup costs besides its files (starting and finishing the run) stays. What an
/// unchanged file adds is at most a store job for every ten of them, and nothing the archive
/// keeps: measured the same day, each unchanged file added about 18 jobs and 350 bytes that
/// nothing removes, about 18 MB per backup of those 51,700 files, every hour by default.
#[test]
fn a_backup_with_nothing_changed_reads_next_to_nothing_and_sends_few_jobs() {
    let small = unchanged_backup(40, 10);
    let large = unchanged_backup(160, 40);
    assert!(
        large.jobs.saturating_sub(small.jobs) * 10 <= 150,
        "{} store jobs for 50 unchanged files, {} for 200",
        small.jobs,
        large.jobs
    );
    // A page or two of noise: where the run's own records fall.
    assert!(
        large.grew - small.grew <= 2,
        "the archive grew by {} pages for 50 unchanged files, {} for 200",
        small.grew,
        large.grew
    );
}

/// A file whose bytes changed is saved again even when its size and modification time are what
/// they were: an editor or a sync tool can put the time back, but not the file system's own
/// record that the file was written (its change time) or which file it is.
#[test]
fn a_file_rewritten_with_its_old_size_and_time_is_saved_again() {
    use std::io::Write;
    let fixture = Fixture::new(40, 10);
    fixture.backup();
    #[cfg(unix)]
    fixture.renumber_volume();
    let rollout = fixture.roots[1].root.join(format!(
        "sessions/2026/11/10/rollout-{TIME}-10000000-0000-4000-8000-000000000000.jsonl"
    ));
    writeln!(
        fs::OpenOptions::new().append(true).open(&rollout).unwrap(),
        "{}",
        codex_user("a follow-up")
    )
    .unwrap();
    let file = fixture.roots[0]
        .root
        .join(format!("{CLAUDE_PROJECT}/00000000-0000-4000-8000-000000000007.jsonl"));
    let before = fs::read(&file).unwrap();
    let modified = fs::metadata(&file).unwrap().modified().unwrap();
    let after = String::from_utf8(before.clone()).unwrap().replace("question 7", "question X");
    assert_eq!(after.len(), before.len());
    fs::write(&file, after).unwrap();
    fs::File::options().write(true).open(&file).unwrap().set_modified(modified).unwrap();
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), modified);
    // Past the two seconds in which any change is read again: only the change time, which
    // nobody can put back, tells this file from the one saved.
    std::thread::sleep(std::time::Duration::from_millis(2_100));
    let second = fixture.backup();
    assert_eq!(second.report.captured, 2);
    let sources = fixture.archive.list_sources(&Default::default()).unwrap().items;
    for path in [rollout, file] {
        let saved =
            sources.iter().find(|s| Path::new(&s.root).join(&s.relative_path) == path).unwrap();
        let mut raw = Vec::new();
        fixture.archive.write_raw(saved.latest_revision_id.unwrap(), &mut raw).unwrap();
        assert_eq!(raw, fs::read(path).unwrap());
    }
}

/// A database is exported again at every backup, and an export equal to the saved one is a
/// duplicate. Its copy used to wait for cleanup, which takes four per backup: someone with more
/// unchanged databases than that (140 Antigravity conversations, 2026-12-13) kept the rest of
/// the copies for good, a manifest each, every hour.
#[test]
fn an_unchanged_database_leaves_no_copy_behind() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("codex");
    fs::create_dir_all(&root).unwrap();
    for n in 1..=6 {
        let connection =
            rusqlite::Connection::open(root.join(format!("state_{n}.sqlite"))).unwrap();
        connection
            .execute_batch(&format!(
                "CREATE TABLE threads(id TEXT PRIMARY KEY, title TEXT);
                 INSERT INTO threads VALUES('thread-{n}','synthetic title {n}');"
            ))
            .unwrap();
    }
    let archive_root = dir.path().join("archive");
    let archive = Archive::create_unencrypted(&archive_root).unwrap();
    let source = SourceRoot { harness: Harness::Codex, root: root.clone() };
    let options = BackupOptions { read_git: false, ..Default::default() };
    for _ in 0..3 {
        archive.backup(std::slice::from_ref(&source), &options).unwrap();
    }
    drop(archive);
    let evidence = rusqlite::Connection::open(vault_layout::path(
        &archive_root,
        vault_layout::ArtifactId::AgentHistoryEvidence,
    ))
    .unwrap();
    let states: Vec<(String, i64)> = evidence
        .prepare("SELECT state, count(*) FROM ah_revisions GROUP BY state ORDER BY state")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(states, [("complete".to_owned(), 6)], "one revision per database: {states:?}");
}
