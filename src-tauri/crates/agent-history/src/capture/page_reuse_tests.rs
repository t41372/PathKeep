//! Measure allocation and collection on a live owner across successive Claude Code appends.
use super::*;
use crate::Harness;
use serde_json::json;
use std::{fs, io::Write, path::Path};
use vault_store::Db;

fn page_counts(archive: &Archive) -> (i64, i64) {
    archive.store.read(Db::AgentHistoryReadModel, |s| s.page_counts()).unwrap()
}

/// Append turns to one parent and its two subagents, preserving each native ID chain.
fn append_turns(root: &Path, turns: std::ops::Range<usize>) -> u64 {
    let project = root.join("projects/-work");
    let children = project.join("parent/subagents");
    fs::create_dir_all(&children).unwrap();
    let mut total = 0;
    for agent in [None, Some("one"), Some("two")] {
        let path = agent.map_or_else(
            || project.join("parent.jsonl"),
            |id| children.join(format!("agent-{id}.jsonl")),
        );
        let mut file = fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
        let before = file.metadata().unwrap().len();
        let id = agent.unwrap_or("main");
        for turn in turns.clone() {
            let prompt = format!("{id}-{turn}-u");
            let reply = format!("{id}-{turn}-a");
            let prior = turn.checked_sub(1).map(|n| format!("{id}-{n}-a"));
            let mut user = json!({"type":"user","uuid":prompt,"parentUuid":prior,
                "message":{"role":"user","content":format!("Check module {turn}.")}});
            let mut assistant = json!({"type":"assistant","uuid":reply,"parentUuid":prompt,
                "message":{"id":reply,"role":"assistant","model":"test","usage":{"input_tokens":24,"output_tokens":8},
                "content":[{"type":"text","text":format!("Module {turn} passed.")}]}});
            for row in [&mut user, &mut assistant] {
                row["sessionId"] = json!("parent");
                row["cwd"] = json!("/synthetic/project");
                row["timestamp"] = json!("2026-11-11T12:00:00Z");
                if let Some(agent) = agent {
                    row["agentId"] = json!(agent);
                    row["isSidechain"] = json!(true);
                }
                serde_json::to_writer(&mut file, row).unwrap();
                file.write_all(b"\n").unwrap();
            }
        }
        total += file.metadata().unwrap().len() - before;
    }
    total
}

#[test]
fn claude_appends_reuse_pages_from_previous_publications() {
    for encrypted in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("archive");
        let archive = if encrypted {
            Archive::create_with_params(
                &root,
                b"fixture",
                vault_crypto::KdfParams { memory_kib: 32, iterations: 1, lanes: 1 },
            )
        } else {
            Archive::create_unencrypted(&root)
        }
        .unwrap();
        let source = SourceRoot { harness: Harness::ClaudeCode, root: dir.path().join("claude") };
        let mut largest_release = 0;
        let mut start = 0;
        for run in 0..=20 {
            let end = start + if run == 0 { 96 } else { 1 };
            let bytes = append_turns(&source.root, start..end);
            start = end;
            let (_, before) = page_counts(&archive);
            let sample = |enable| {
                archive
                    .store
                    .write(Db::AgentHistoryReadModel, vault_store::Priority::Batch, move |s| {
                        s.sample_page_releases(enable)
                    })
                    .unwrap()
            };
            sample(true);
            let options = BackupOptions { read_git: false, ..Default::default() };
            let report = archive.backup(std::slice::from_ref(&source), &options).unwrap();
            assert_eq!(report.status, "complete");
            let counts = archive.chat_counts(&Default::default()).unwrap();
            assert_eq!(
                (counts["savedRoots"].as_u64(), counts["savedChildren"].as_u64()),
                (Some(1), Some(2))
            );
            let (pages, free) = page_counts(&archive);
            let mut readings = sample(false);
            readings.push(free);
            // Sum increases between successful statements of committed writer jobs. A release followed
            // by allocation between two readings can only raise the true total.
            let released: i64 = readings.windows(2).map(|pair| (pair[1] - pair[0]).max(0)).sum();
            let minimum = readings.iter().min().unwrap();
            largest_release = largest_release.max(released);
            let live = pages - free;
            println!(
                "reuse encrypted={encrypted} run={run} pages={pages} free={free} live={live} appended={bytes} minimum={minimum} released={released}"
            );
            if run == 0 {
                assert!(free <= 2);
            }
            if run >= 2 {
                assert!(*minimum < before, "the append must reuse previously free pages");
            }
            // A replacement can leave a few B-tree pages untouched at its low-water
            // mark. That residue must stay bounded as successive heads get larger.
            const MAX_CARRY: i64 = 16;
            assert!(*minimum <= MAX_CARRY, "free pages accumulated across appends");
            assert!(free <= largest_release + MAX_CARRY);
        }
    }
}
