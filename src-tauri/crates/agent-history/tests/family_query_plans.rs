//! Query plans for searches over conversation families (a conversation and its subagents).
//! Turso 0.8.3 re-runs a recursive CTE for every row of an outer loop, so a family query has
//! to start from the tree. The SQL is captured from the screen's own call, so a change of
//! caller or statement shows up here.
#[allow(dead_code)]
#[path = "support/size_store.rs"]
mod size_store;
#[allow(dead_code)]
mod support;

use agent_history::{Archive, Harness, SourceRoot, search::ScreenQuery};
use serde_json::{from_value, json};
use std::{path::Path, sync::Arc};
use support::{fixtures, native};
use vault_store::{Db, QueryPlan, Store};

const R: Db = Db::AgentHistoryReadModel;

fn family(dir: &Path) -> (Archive, Arc<Store>) {
    let data = dir.join("archive");
    let a = Archive::create_unencrypted(&data).unwrap();
    let claude = dir.join("claude");
    native::claude_main(
        &claude,
        "main",
        &[native::claude_user("main", "u", None, "/project", "main message")],
    );
    native::claude_main(
        &claude,
        "other",
        &[native::claude_user("other", "other-u", None, "/project", "another main message")],
    );
    native::claude_subagent(
        &claude,
        "main",
        "agent-hidden.jsonl",
        "hidden",
        "/project",
        "hidden message",
    );
    native::claude_subagent(
        &claude,
        "main",
        "agent-visible.jsonl",
        "visible",
        "/project",
        "visible message",
    );
    let pi = dir.join("pi");
    let duplicate = dir.join("pi-copy");
    let file = fixtures::pi(&pi, "/project", "standalone", "standalone message");
    let copy = duplicate.join(file.strip_prefix(&pi).unwrap());
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::copy(file, copy).unwrap();
    a.backup(
        &[
            SourceRoot { harness: Harness::ClaudeCode, root: claude },
            SourceRoot { harness: Harness::Pi, root: pi },
            SourceRoot { harness: Harness::Pi, root: duplicate },
        ],
        &Default::default(),
    )
    .unwrap();
    drop(a);
    let (archive, store) = size_store::open(&data, false);
    let child = store.read(R, |tx| {
        tx.query_one("SELECT id FROM ah_chat_summary WHERE live=1 AND parent IS NOT NULL ORDER BY id LIMIT 1", (), |r| Ok(r.get::<String>(0)?))
    }).unwrap();
    archive.mark_conversation(&child, &from_value(json!({"trash":true})).unwrap(), true).unwrap();
    (archive, store)
}

fn search_plans(archive: &Archive, store: &Store) -> Vec<QueryPlan> {
    store.capture_query_plans(R, true).unwrap();
    archive
        .stream_conversations(
            None,
            &ScreenQuery::all("/message/".into()),
            &Default::default(),
            |_, _| Ok(()),
        )
        .unwrap();
    store.capture_query_plans(R, false).unwrap();
    store.take_query_plans(R).unwrap()
}

fn source_plan(plans: &[QueryPlan]) -> &QueryPlan {
    plans
        .iter()
        .find(|p| p.sql.contains("SELECT i.conversation,i.source,i.projection"))
        .expect("family source query")
}

#[test]
fn records_drives_source_lookups_from_the_selected_tree() {
    let dir = tempfile::tempdir().unwrap();
    let (archive, store) = family(dir.path());
    let plans = search_plans(&archive, &store);
    let plan = source_plan(&plans);
    assert_eq!(plan.steps.first().map(String::as_str), Some("SCAN tree"), "{plan:?}");
    assert!(
        plan.steps.iter().any(|s| s.starts_with("SEARCH m ")
            && s.contains("publication=?")
            && s.contains("source=?")),
        "{plan:?}"
    );
    assert!(
        plan.steps.iter().any(|s| s.starts_with("SEARCH v ") && s.contains("token=?")),
        "{plan:?}"
    );
    assert!(
        plan.steps.iter().any(|s| s.contains("SEARCH i USING INDEX ah_search_conversation")),
        "{plan:?}"
    );
}
