//! Responsibilities: bound the store jobs and temporary tables a first Agent backup spends per
//! saved file, on the shape that made a real first backup slow: a conversation with many
//! subagents, each with its `.meta.json`, next to a few plain conversations.
//! Not responsible for: timing (it follows the machine and its load; the counts don't), or what
//! the backup saves (the capture and publication tests own that).
//! Failure modes: every file sends tens of reads and writes, each waited for (2026-12-02, copies
//! of real folders: about 42 reads and 18 writes per saved file, 80 minutes for a first backup
//! of about 51,700 files on an M5 Max); a statement opens an ephemeral table, a new temporary
//! file on disk, once per file; the work per file grows with how many subagents its
//! conversation has.
// Each test file uses a few of the shared builders.
#[allow(dead_code)]
mod support;

use agent_history::{
    AgentHistoryResources, Archive, Harness, SourceRoot,
    capture::{BackupOptions, directory_handle, directory_identity},
    schema_steps,
};
use serde_json::json;
use std::{collections::BTreeMap, fs, path::Path, sync::Arc};
use support::native::{
    CLAUDE_PROJECT, TIME, claude_main, claude_reply, claude_subagent, claude_tool_call,
    claude_user, codex_meta, codex_reply, codex_rollout, codex_user,
};
use vault_store::{Db, Store};

const ROLES: [Db; 2] = [Db::AgentHistoryEvidence, Db::AgentHistoryReadModel];

/// A fresh encrypted archive with the capture roles, as the desktop opens it.
fn encrypted_archive(root: &Path) -> (Arc<Archive>, Arc<Store>) {
    use vault_crypto::{DataKey, TempCryptIo};
    use vault_layout::ArtifactId;
    use vault_store::Config;

    fs::create_dir(root).unwrap();
    let key = DataKey::from_bytes(zeroize::Zeroizing::new([41; 32]));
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

/// One Claude Code conversation that launched `subagents` subagents, each a transcript and a
/// `.meta.json` naming the call that launched it, plus four plain conversations and two Codex
/// rollouts. Returns how many files it wrote.
fn corpus(claude: &Path, codex: &Path, subagents: usize) -> u64 {
    let cwd = "/synthetic/work";
    let parent = "00000000-0000-4000-8000-000000000001";
    let mut rows = vec![claude_user(parent, "u0", None, cwd, "split this work up")];
    for i in 0..subagents {
        let previous = if i == 0 { "u0".to_owned() } else { format!("t{}", i - 1) };
        rows.push(claude_tool_call(parent, &format!("t{i}"), &previous, cwd, json!({"n": i})));
    }
    rows.push(claude_reply(parent, "a-end", &format!("t{}", subagents - 1), cwd, "all done"));
    claude_main(claude, parent, &rows);
    for i in 0..subagents {
        let agent = format!("a{i:04}");
        claude_subagent(claude, parent, &format!("agent-{agent}.jsonl"), &agent, cwd, "part");
        support::write(
            &claude.join(format!("{CLAUDE_PROJECT}/{parent}/subagents/agent-{agent}.meta.json")),
            json!({"agentType": "general-purpose", "description": format!("part {i}"),
                "toolUseId": format!("call-t{i}")})
            .to_string()
            .as_bytes(),
        );
    }
    for n in 2..6 {
        let session = format!("00000000-0000-4000-8000-00000000000{n}");
        claude_main(
            claude,
            &session,
            &[
                claude_user(&session, "u", None, cwd, "a plain question"),
                claude_reply(&session, "a", "u", cwd, "a plain answer"),
            ],
        );
    }
    for n in 0..2 {
        let thread = format!("10000000-0000-4000-8000-00000000000{n}");
        codex_rollout(
            codex,
            TIME,
            &thread,
            &[
                codex_meta(&thread, cwd),
                codex_user("a question"),
                codex_reply(&thread, "r", "an answer"),
            ],
        );
    }
    2 * subagents as u64 + 1 + 4 + 2
}

struct Run {
    saved: u64,
    /// Reads and writes per saved file, Evidence then ReadModel.
    jobs: [[f64; 2]; 2],
    /// Statements that opened an ephemeral table, and how often, when asked for.
    ephemeral: BTreeMap<String, u64>,
}

fn first_backup(subagents: usize, census: bool) -> Run {
    let dir = tempfile::tempdir().unwrap();
    // The grant names the folder as the system resolves it (macOS's temp folder is a link).
    let base = dir.path().canonicalize().unwrap();
    let (claude, codex) = (base.join("claude"), base.join("codex"));
    let written = corpus(&claude, &codex, subagents);
    let roots = [
        SourceRoot { harness: Harness::ClaudeCode, root: claude },
        SourceRoot { harness: Harness::Codex, root: codex },
    ];
    let (archive, store) = encrypted_archive(&dir.path().join("archive"));
    if census {
        for db in ROLES {
            store.capture_query_plans(db, true).unwrap();
        }
    }
    let grants = roots
        .iter()
        .map(|r| (r.root.clone(), directory_identity(&directory_handle(&r.root).unwrap()).unwrap()))
        .collect();
    let lease = archive
        .reserve_backup(BackupOptions { approved_directories: Some(grants), ..Default::default() })
        .unwrap();
    let before = ROLES.map(|db| store.metrics(db));
    let report = lease.execute(archive.start_backup_run().unwrap(), &roots, vec![]).unwrap();
    assert_eq!(report.status, "complete", "{:?}", report.issues);
    assert_eq!(report.captured, written, "every file is saved once");
    let saved = report.captured as f64;
    let jobs = [0, 1].map(|i| {
        let after = store.metrics(ROLES[i]);
        [
            (after.read_jobs - before[i].read_jobs) as f64 / saved,
            (after.write_jobs - before[i].write_jobs) as f64 / saved,
        ]
    });
    let mut ephemeral = BTreeMap::new();
    if census {
        for db in ROLES {
            for sql in store.take_ephemeral_tables(db).unwrap() {
                *ephemeral
                    .entry(sql.split_whitespace().collect::<Vec<_>>().join(" "))
                    .or_default() += 1;
            }
        }
    }
    println!(
        "subagents={subagents} saved={} jobs per saved file [[E r,w],[R r,w]]={jobs:?}",
        report.captured
    );
    Run { saved: report.captured, jobs, ephemeral }
}

/// Measured 2026-12-02 on copies of real folders, per saved file: Evidence about 19 reads and
/// 4.5 writes, ReadModel 22–31 reads and 12–14 writes. A file's reads that only feed a write
/// belong in that write; what is left is set by the backup's ordering (raw commit, source
/// switch, membership), not by how the code happens to be split.
#[test]
fn a_saved_file_costs_a_few_store_jobs_however_many_subagents_its_conversation_has() {
    let small = first_backup(40, false);
    let large = first_backup(160, false);
    for run in [&small, &large] {
        let [[e_reads, e_writes], [r_reads, r_writes]] = run.jobs;
        assert!(
            e_reads <= 4.0,
            "Evidence reads per saved file: {e_reads:.1} ({} saved)",
            run.saved
        );
        assert!(e_writes <= 5.0, "Evidence writes per saved file: {e_writes:.1}");
        assert!(r_reads <= 4.0, "ReadModel reads per saved file: {r_reads:.1}");
        assert!(r_writes <= 6.0, "ReadModel writes per saved file: {r_writes:.1}");
    }
    let total = |run: &Run| run.jobs.iter().flatten().sum::<f64>();
    assert!(
        total(&large) <= total(&small) * 1.1 + 0.5,
        "jobs per saved file grow with the conversation: {:.1} at 40 subagents, {:.1} at 160",
        total(&small),
        total(&large)
    );
}

/// An ephemeral table is a new temporary file (`temp_store=FILE`), created and removed on disk.
/// A few for the whole backup are fine; one per saved file is what made each file cost a
/// directory created and deleted.
#[test]
fn a_backup_opens_ephemeral_tables_a_few_times_not_once_per_file() {
    let run = first_backup(40, true);
    let total: u64 = run.ephemeral.values().sum();
    assert!(
        total <= 5,
        "{total} ephemeral tables for {} saved files:\n{}",
        run.saved,
        run.ephemeral
            .iter()
            .map(|(sql, n)| format!("{n:5} {sql:.200}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}
