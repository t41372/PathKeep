//! Responsibilities: keep the plans of the statements an Agent backup and the conversation
//! screens run (list, reader, prompt list, branches, info, search, Insights, projects) the same
//! after the archive is closed and opened again, which is what the app does at every launch.
//! Not responsible for: whether a plan is fast, or what the backup saves and the screens show.
//! Failure modes: Turso 0.8.4 breaks a tie between two indexes by the order it loaded them, and a
//! reopened database loads them in another order than the session that created them. The prompt
//! list's lookup of hidden screen copies took the other index after reopening and sorted a whole
//! branch per prompt: a first backup of 5.5 GB took 1,716 s instead of 245 s
//! (`ipc-performance.md` §18). `read_model::pinned` names the index of the statements found then;
//! this test captures the statements as they run, including those assembled at run time, so a
//! new tie shows up wherever it is.
// Each test file uses a few of the shared builders.
#[allow(dead_code)]
mod support;

use agent_history::{
    AgentHistoryResources, Archive, Harness, SearchQuery, SourceRoot,
    capture::{BackupOptions, directory_handle, directory_identity},
    schema_steps,
    search::ScreenQuery,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use support::native::{
    CLAUDE_PROJECT, TIME, claude_main, claude_reply, claude_subagent, claude_tool_call,
    claude_user, codex_meta, codex_reply, codex_rollout, codex_user,
};
use vault_store::{Db, Store};

const ROLES: [Db; 2] = [Db::AgentHistoryEvidence, Db::AgentHistoryReadModel];

/// The encrypted archive as the desktop opens it, new or existing.
fn open(root: &Path) -> (Arc<Archive>, Arc<Store>) {
    use vault_crypto::{DataKey, TempCryptIo};
    use vault_layout::ArtifactId;
    use vault_store::Config;

    fs::create_dir_all(root).unwrap();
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

const CWD: &str = "/synthetic/work";
const PARENT: &str = "00000000-0000-4000-8000-000000000001";

/// A Codex turn as current Codex writes it: its settings, the message the model gets, and the
/// copy its own screen shows, which PathKeep pairs and hides.
fn codex_turn(thread: &str, n: usize) -> Vec<Value> {
    let text = format!("question {n} about the build");
    vec![
        json!({"timestamp":TIME,"type":"turn_context","payload":{"cwd":CWD,"model":"gpt-5-codex"}}),
        codex_user(&text),
        json!({"timestamp":TIME,"type":"event_msg","payload":{"type":"user_message","message":text,"images":[]}}),
        codex_reply(thread, &format!("r{n}"), &format!("answer {n} about the build")),
    ]
}

/// A conversation with subagents and their `.meta.json`, two plain conversations, two current
/// Codex threads and one in the old format, without the screen copy.
fn corpus(claude: &Path, codex: &Path) {
    let mut rows = vec![claude_user(PARENT, "u0", None, CWD, "split this work up")];
    for i in 0..3 {
        let previous = if i == 0 { "u0".to_owned() } else { format!("t{}", i - 1) };
        rows.push(claude_tool_call(PARENT, &format!("t{i}"), &previous, CWD, json!({"n": i})));
    }
    rows.push(claude_reply(PARENT, "a-end", "t2", CWD, "all done"));
    claude_main(claude, PARENT, &rows);
    for i in 0..3 {
        let agent = format!("a{i:04}");
        let file =
            claude_subagent(claude, PARENT, &format!("agent-{agent}.jsonl"), &agent, CWD, "part");
        if i == 2 {
            // A record newer than PathKeep knows: the conversation is partly read, so searching
            // and the list's filter of what was not read run their statements.
            let mut bytes = fs::read(&file).unwrap();
            bytes.extend_from_slice(b"{\"type\":\"future\"}\n");
            support::write(&file, &bytes);
        }
        support::write(
            &claude.join(format!("{CLAUDE_PROJECT}/{PARENT}/subagents/agent-{agent}.meta.json")),
            json!({"agentType": "general-purpose", "description": format!("part {i}"),
                "toolUseId": format!("call-t{i}")})
            .to_string()
            .as_bytes(),
        );
    }
    for n in 2..4 {
        let session = format!("00000000-0000-4000-8000-00000000000{n}");
        claude_main(
            claude,
            &session,
            &[
                claude_user(&session, "u", None, CWD, "a plain question about the build"),
                claude_reply(&session, "a", "u", CWD, "a plain answer"),
            ],
        );
    }
    for n in 0..2 {
        let thread = format!("10000000-0000-4000-8000-00000000000{n}");
        let mut rows = vec![codex_meta(&thread, CWD)];
        for turn in 0..3 {
            rows.extend(codex_turn(&thread, turn));
        }
        codex_rollout(codex, TIME, &thread, &rows);
    }
    let old = "10000000-0000-4000-8000-000000000009";
    codex_rollout(
        codex,
        TIME,
        old,
        &[codex_meta(old, CWD), codex_user("an old question"), codex_reply(old, "r", "an answer")],
    );
}

/// The next day: one more turn in the conversation with subagents and in a Codex thread.
fn grow(claude: &Path, codex: &Path, day: usize) {
    let main = claude.join(format!("{CLAUDE_PROJECT}/{PARENT}.jsonl"));
    let mut text = fs::read_to_string(&main).unwrap();
    let (u, a) = (format!("day{day}-u"), format!("day{day}-a"));
    let previous = if day == 1 { "a-end".to_owned() } else { format!("day{}-a", day - 1) };
    for row in [
        claude_user(PARENT, &u, Some(&previous), CWD, "one more question about the build"),
        claude_reply(PARENT, &a, &u, CWD, "one more answer"),
    ] {
        text.push_str(&format!("{row}\n"));
    }
    fs::write(&main, text).unwrap();
    let thread = "10000000-0000-4000-8000-000000000000";
    let rollout = fs::read_dir(codex.join("sessions/2026/11/10"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.to_string_lossy().contains(thread))
        .unwrap();
    let mut text = fs::read_to_string(&rollout).unwrap();
    for row in codex_turn(thread, 10 + day) {
        text.push_str(&format!("{row}\n"));
    }
    fs::write(&rollout, text).unwrap();
}

fn backup(archive: &Arc<Archive>, roots: &[SourceRoot]) {
    let grants = roots
        .iter()
        .map(|r| (r.root.clone(), directory_identity(&directory_handle(&r.root).unwrap()).unwrap()))
        .collect();
    let lease = archive
        .reserve_backup(BackupOptions {
            approved_directories: Some(grants),
            read_git: false,
            ..Default::default()
        })
        .unwrap();
    let report = lease.execute(archive.start_backup_run().unwrap(), roots, vec![]).unwrap();
    assert_eq!(report.status, "complete", "{:?}", report.issues);
}

fn q<T: serde::de::DeserializeOwned>(v: Value) -> T {
    serde_json::from_value(v).unwrap()
}

/// What a user does after a backup: the list, each conversation's screens, search, Insights and
/// the projects page.
fn read(archive: &Archive) {
    archive.synchronize_search().unwrap();
    let first = archive.chat_list(&q(json!({"limit": 2}))).unwrap();
    archive.chat_list(&q(json!({"limit": 2, "cursor": first["nextCursor"]}))).unwrap();
    archive.chat_list(&q(json!({"harnesses": ["codex"]}))).unwrap();
    archive.chat_counts(&Default::default()).unwrap();
    let partly = archive.chat_list(&q(json!({"flags": ["partlyRead"]}))).unwrap();
    assert_eq!(partly["items"].as_array().unwrap().len(), 1, "{partly}");
    archive.chat_counts(&q(json!({"flags": ["partlyRead"]}))).unwrap();
    let mut end = Value::Null;
    archive
        .stream_conversations(
            None,
            &ScreenQuery::all("answer".into()),
            &Default::default(),
            |kind, p| {
                if kind == "finished" {
                    end = p;
                }
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(end["partlyRead"]["conversations"], 1, "{end}");
    let rows = archive.chat_list(&Default::default()).unwrap()["items"].as_array().unwrap().clone();
    assert!(rows.len() >= 6, "{rows:?}");
    let job = Default::default();
    for row in &rows {
        let id = row["id"].as_str().unwrap();
        archive.chat_header(id).unwrap();
        archive.chat_info(id).unwrap();
        archive.chat_branches(&q(json!({"id": id})), &job).unwrap();
        for anchor in
            [json!({"kind": "start"}), json!({"kind": "end"}), json!({"kind": "rank", "rank": 1})]
        {
            for view in ["visible", "prompts"] {
                archive
                    .chat_window(
                        &q(json!({"id": id, "anchor": anchor, "view": view, "limit": 2})),
                        &job,
                    )
                    .unwrap();
            }
        }
    }
    for (text, harness) in [("build", None), ("question", Some(Harness::Codex)), ("answer", None)] {
        archive
            .search(&SearchQuery { text: text.into(), harness, project_path: None, limit: 20 })
            .unwrap();
    }
    archive
        .agent_insights(
            &Default::default(),
            "UTC",
            support::native::EPOCH,
            &Default::default(),
            &Default::default(),
            |_, _| Ok(()),
        )
        .unwrap();
    archive.project_list().unwrap();
    archive.project_page(&Default::default()).unwrap();
}

/// A grown day backed up and read, with every statement's plans.
fn day(
    archive: &Arc<Archive>,
    store: &Store,
    roots: &[SourceRoot],
    n: usize,
) -> BTreeMap<String, BTreeSet<String>> {
    grow(&roots[0].root, &roots[1].root, n);
    for db in ROLES {
        store.capture_query_plans(db, true).unwrap();
    }
    backup(archive, roots);
    read(archive);
    let mut plans = BTreeMap::<String, BTreeSet<String>>::new();
    for db in ROLES {
        store.capture_query_plans(db, false).unwrap();
        for p in store.take_query_plans(db).unwrap() {
            let sql = p.sql.split_whitespace().collect::<Vec<_>>().join(" ");
            plans.entry(format!("{db:?} {sql}")).or_default().insert(p.steps.join(" / "));
        }
    }
    plans
}

/// What a plan costs as far as its steps say: sorts, full scans (a constant row aside), and index
/// columns its searches constrain. The primary key and another index on the same leading columns
/// serve a statement equally well, and Turso may pick either; that is not a change.
fn cost(plans: &BTreeSet<String>) -> BTreeSet<(usize, usize, usize)> {
    plans
        .iter()
        .map(|plan| {
            let sorts = plan.matches("USE SORTER").count() + plan.matches("TEMP B-TREE").count();
            let scans = plan
                .split(" / ")
                .filter(|step| step.starts_with("SCAN ") && !step.starts_with("SCAN CONSTANT"))
                .count();
            (sorts, scans, plan.matches('?').count())
        })
        .collect()
}

#[test]
fn every_backup_and_screen_statement_keeps_its_plan_after_reopening() {
    let dir = tempfile::tempdir().unwrap();
    // The grant names the folder as the system resolves it (macOS's temp folder is a link).
    let base = dir.path().canonicalize().unwrap();
    let (claude, codex): (PathBuf, PathBuf) = (base.join("claude"), base.join("codex"));
    corpus(&claude, &codex);
    let roots = [
        SourceRoot { harness: Harness::ClaudeCode, root: claude },
        SourceRoot { harness: Harness::Codex, root: codex },
    ];
    let root = base.join("archive");
    let (archive, store) = open(&root);
    backup(&archive, &roots);
    let fresh = day(&archive, &store, &roots, 1);
    drop(archive);
    drop(store);
    let (archive, store) = open(&root);
    let reopened = day(&archive, &store, &roots, 2);
    let both = fresh.keys().filter(|k| reopened.contains_key(*k)).collect::<Vec<_>>();
    let changed = both
        .iter()
        .filter(|sql| cost(&fresh[**sql]) != cost(&reopened[**sql]))
        .map(|sql| {
            format!("{sql}\n  new archive: {:?}\n  reopened:    {:?}", fresh[*sql], reopened[*sql])
        })
        .collect::<Vec<_>>();
    assert!(
        changed.is_empty(),
        "plans that cost more or less after reopening:\n{}",
        changed.join("\n")
    );
    assert!(both.len() > 150, "the two days ran only {} statements in common", both.len());
}
