//! Responsibilities: the archive a development build of 0.6 wrote while the conversation read
//! model still held a copy of every record (`tests/fixtures/v0.6-dev-archive`): making it, and
//! opening it with this build. No 0.6 has been released, so that read model is replaced, not
//! migrated: the first open builds it again from the evidence, and everything the person set
//! (stars, put away, trash, titles, project choices, Insights preferences) lives in the evidence
//! and must come through.
//! Not responsible for: released archives (contracts, group5) or how the rebuild is done.

use super::support::*;
use agent_history::{
    Archive, SourceRoot, archive::ConversationMark, capture::BackupOptions,
    insights::PreferencePatch, projects::ProjectEdit, query::SessionQuery, search::ScreenQuery,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use vault_store::CancelToken;

const FIXTURE: &str = "../../../tests/fixtures/v0.6-dev-archive";
/// The title the person gave one conversation; the word is in no conversation's text.
const TITLE: &str = "Certificate renewal quillwort";
const PROJECT_NAME: &str = "Tide tables";
const SECTION_NAME: &str = "Client work";

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE)
}

/// Every saved conversation, trashed or not, by the id its tool gave it.
fn by_native_id(archive: &Archive) -> BTreeMap<String, agent_history::query::SessionView> {
    let mut found = BTreeMap::new();
    for trash in ["exclude", "only"] {
        let mut cursor = None;
        loop {
            let page = archive
                .list_sessions(&SessionQuery {
                    trash: trash.into(),
                    put_away: "include".into(),
                    after: cursor.clone(),
                    ..Default::default()
                })
                .unwrap();
            for item in page.items {
                found.insert(item.native_id.clone(), item);
            }
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
    }
    found
}

fn project_edit(archive: &Archive, action: Value) {
    let version = archive.project_list().unwrap()["version"].clone();
    let edit: ProjectEdit =
        serde_json::from_value(json!({"version": version, "action": action})).unwrap();
    archive.edit_project(edit).unwrap();
}

/// Records search as History runs it: every conversation, every kind of text. Returns the
/// cards' conversation ids.
fn search(archive: &Archive, word: &str) -> Vec<String> {
    let mut cards = Vec::new();
    archive
        .stream_conversations(
            None,
            &ScreenQuery::all(word.into()),
            &CancelToken::new(),
            |kind, payload| {
                if kind == "groups" {
                    for item in payload["items"].as_array().unwrap() {
                        cards.push(item["id"].as_str().unwrap().to_owned());
                    }
                }
                Ok(())
            },
        )
        .unwrap();
    cards
}

fn fixture_read_model(root: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open_with_flags(
        root.join(vault_layout::database_path(vault_store::Db::AgentHistoryReadModel)),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
}

/// The transitional baseline also has ah_events. The ledger distinguishes a
/// genuine old fixture from a new model with the same projection tables.
fn ledger(root: &Path) -> (i64, i64, i64) {
    fixture_read_model(root)
        .query_row("SELECT count(*),min(version),max(version) FROM __pk_migrations", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap()
}

fn read_model_tables(root: &Path) -> Vec<String> {
    let db = fixture_read_model(root);
    let mut statement =
        db.prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name").unwrap();
    statement.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
}

fn conversation<'a>(facts: &'a Value, key: &str) -> &'a Value {
    facts["conversations"].as_array().unwrap().iter().find(|c| c["key"] == key).unwrap()
}

/// Makes `tests/fixtures/v0.6-dev-archive` from the synthetic Agent histories; its README has
/// the commands. It must be made by a build from before the read model stopped holding a copy
/// of every record, which the open test checks.
#[test]
#[ignore = "makes tests/fixtures/v0.6-dev-archive; see its README"]
fn make_the_development_archive() {
    let facts_file = std::env::var_os("PATHKEEP_DEV_ARCHIVE_FACTS")
        .expect("PATHKEEP_DEV_ARCHIVE_FACTS names the facts writeSyntheticAgents returned");
    let facts: Value = serde_json::from_slice(&fs::read(facts_file).unwrap()).unwrap();
    let f = Fixture::new(false);
    let archive = f.vault().agent_history().unwrap();
    let roots = ["claude-code", "codex", "pi", "deepseek"]
        .into_iter()
        .map(|tool| SourceRoot {
            harness: tool.parse().unwrap(),
            root: PathBuf::from(facts["roots"][tool].as_str().unwrap()),
        })
        .collect::<Vec<_>>();
    archive.backup(&roots, &BackupOptions { read_git: false, ..Default::default() }).unwrap();
    archive.synchronize_search().unwrap();
    let saved = by_native_id(&archive);
    let id = |key: &str| {
        let native = conversation(&facts, key)["nativeId"].as_str().unwrap();
        saved[native].id.clone()
    };
    let mark = |key: &str, mark: ConversationMark| {
        archive.mark_conversation(&id(key), &mark, true).unwrap();
    };
    let scope = &facts["scenes"]["searchScope"];
    let starred = scope["claude-code"]["conversation"].as_str().unwrap();
    let put_away = scope["codex"]["conversation"].as_str().unwrap();
    let renamed = scope["pi"]["conversation"].as_str().unwrap();
    let trashed = "claude-code-01";
    mark(starred, ConversationMark { starred: Some(true), ..Default::default() });
    mark(put_away, ConversationMark { put_away: Some(true), ..Default::default() });
    mark(renamed, ConversationMark { title: Some(Some(TITLE.into())), ..Default::default() });
    mark(trashed, ConversationMark { trash: Some(true), ..Default::default() });
    let tidepool = archive.project_list().unwrap()["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["mainFolder"].as_str().is_some_and(|f| f.ends_with("/tidepool")))
        .unwrap()
        .clone();
    project_edit(&archive, json!({"kind":"rename","id":tidepool["id"],"name":PROJECT_NAME}));
    project_edit(&archive, json!({"kind":"createSection","name":SECTION_NAME,"parent":null}));
    let section = archive.project_list().unwrap()["arrangement"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["name"] == SECTION_NAME)
        .unwrap()["id"]
        .clone();
    project_edit(&archive, json!({"kind":"move","id":tidepool["id"],"parent":section,"index":0}));
    let preferences: PreferencePatch = serde_json::from_value(
        json!({"range":"90d","equivalent":"workdays","showCost":false,"estimateCost":false}),
    )
    .unwrap();
    let preferences = archive.update_insight_preferences(preferences).unwrap();
    archive.synchronize_search().unwrap();

    let allowed = |tool: &str| -> Vec<Value> {
        ["person", "assistant", "thinking", "shellCommand", "personCommand"]
            .iter()
            .flat_map(|kind| scope[tool]["words"][kind].as_array().unwrap().clone())
            .collect()
    };
    let excluded = |tool: &str| -> Vec<Value> {
        ["toolInput", "toolOutput", "injected", "attachment", "metadata"]
            .iter()
            .flat_map(|kind| scope[tool]["words"][kind].as_array().unwrap().clone())
            .collect()
    };
    let native = |key: &str| conversation(&facts, key)["nativeId"].clone();
    let searched = ["claude-code", "codex", "pi", "deepseek"]
        .iter()
        .map(|tool| {
            json!({
                "nativeId": native(scope[tool]["conversation"].as_str().unwrap()),
                "allowed": allowed(tool),
                "excluded": excluded(tool),
            })
        })
        .collect::<Vec<_>>();
    // A conversation in a format this build can't read shows no records; it must not
    // start showing nothing either.
    let readable = saved
        .values()
        .filter(|item| archive.chat_header(&item.id).unwrap()["visibleRecords"].as_u64() > Some(0))
        .map(|item| item.native_id.clone())
        .collect::<Vec<_>>();
    let expected = json!({
        "conversations": saved.len(),
        "readable": readable,
        "starred": native(starred),
        "putAway": native(put_away),
        "trashed": native(trashed),
        "renamed": {"nativeId": native(renamed), "title": TITLE, "word": "quillwort"},
        "project": {"mainFolder": tidepool["mainFolder"], "name": PROJECT_NAME, "section": SECTION_NAME},
        "insightPreferences": serde_json::to_value(&preferences).unwrap(),
        "search": searched,
    });
    drop(archive);
    f.session.close_vault().unwrap();
    let tables = read_model_tables(&f.root);
    assert!(
        tables.iter().any(|t| t == "ah_events"),
        "this build no longer copies every record into the read model; the fixture must come from one that does"
    );
    assert_eq!(ledger(&f.root), (191, 1, 191), "the fixture must be made with the legacy reader");
    let out = fixture_dir();
    fs::create_dir_all(&out).unwrap();
    let file = fs::File::create(out.join("data.tar.gz")).unwrap();
    let mut tar =
        tar::Builder::new(flate2::write::GzEncoder::new(file, flate2::Compression::best()));
    tar.append_dir_all(".", &f.root).unwrap();
    tar.into_inner().unwrap().finish().unwrap();
    fs::write(out.join("expected.json"), serde_json::to_vec_pretty(&expected).unwrap()).unwrap();
}

/// Open a private copy of the committed development archive through the desktop owner.
fn unpack_development_archive() -> (Fixture, Value) {
    let dir = fixture_dir();
    let expected: Value =
        serde_json::from_slice(&fs::read(dir.join("expected.json")).unwrap()).unwrap();
    let f = Fixture::new(false);
    f.session.close_vault().unwrap();
    fs::remove_dir_all(&f.root).unwrap();
    fs::create_dir_all(&f.root).unwrap();
    let file = fs::File::open(dir.join("data.tar.gz")).unwrap();
    tar::Archive::new(flate2::read::GzDecoder::new(file)).unpack(&f.root).unwrap();
    // The fixture is what it says: its read model holds the per-record copy.
    assert!(read_model_tables(&f.root).iter().any(|t| t == "ah_events"));

    assert_eq!(ledger(&f.root), (191, 1, 191), "expected the committed legacy reader");
    (f, expected)
}

fn open_development_archive() -> (Fixture, vault_core::Vault, Value) {
    let (f, expected) = unpack_development_archive();
    let vault = f.reopen(false);
    // No repair prompt: History and its stores open as they are.
    vault.conversation_availability().unwrap();
    assert!(vault.available_kinds().contains(&vault_layout::DataScope::AgentHistory));
    (f, vault, expected)
}

fn listed_when_ready(
    archive: &Archive,
    expected: &Value,
) -> BTreeMap<String, agent_history::query::SessionView> {
    let total = expected["conversations"].as_u64().unwrap() as usize;
    let saved = by_native_id(archive);
    assert_eq!(saved.len(), total, "every saved conversation is listed");
    saved
}

#[test]
fn a_development_archive_opens_with_a_rebuilt_read_model_and_every_choice_kept() {
    let (f, expected) = unpack_development_archive();
    // Schema and reconciliation writes may change pages. Every saved revision must survive.
    let before = replacement::saved_bytes(&f.root);
    let mut events = Vec::new();
    let session = &f.session;
    let vault = vault_core::with_archive_upgrade_progress(
        |event| events.push(serde_json::to_value(event).unwrap()),
        || session.background_vault().map_err(anyhow::Error::msg),
    )
    .unwrap();
    vault.conversation_availability().unwrap();
    assert!(vault.available_kinds().contains(&vault_layout::DataScope::AgentHistory));
    let phases: Vec<_> = events
        .iter()
        .filter(|e| !e["done"].as_bool().unwrap())
        .map(|e| e["phase"].as_str().unwrap())
        .collect();
    assert_eq!(phases.first(), Some(&"schemaMigration"), "expected E migration before replacement");
    let rebuilding = phases.iter().position(|p| *p == "conversationRebuild").unwrap();
    assert!(
        events[..rebuilding]
            .iter()
            .all(|e| e["phase"] == "schemaMigration" && e["database"] == "AgentHistoryEvidence")
    );
    let steps =
        vault_core::store_schema::schema_version(vault_store::Db::AgentHistoryEvidence) as u64 - 72;
    let progress: Vec<_> = events[..rebuilding]
        .iter()
        .map(|e| (e["processed"].as_u64().unwrap(), e["total"].as_u64().unwrap()))
        .collect();
    assert_eq!(progress, (0..=steps).map(|done| (done, steps)).collect::<Vec<_>>());
    assert!(!phases[rebuilding..].contains(&"schemaMigration"));
    // The fixture has 63 physical transcripts. Its 62 projected sources
    // include one current-only copy excluded from the lexical pass.
    for (phase, sources) in [("conversationRebuild", 63), ("conversationSearch", 61)] {
        let ticks: Vec<_> = events.iter().filter(|e| e["phase"] == phase).collect();
        assert!(!ticks.is_empty(), "missing {phase} on open: {events:?}");
        assert_eq!(ticks.first().unwrap()["processed"], 0);
        assert_eq!(ticks.last().unwrap()["processed"], sources);
        assert!(ticks.iter().all(|e| e["total"] == sources && e["done"] == false));
    }
    assert_eq!(events.last().unwrap()["done"], true);
    replacement::assert_current_e(&f.root);
    // The Tasks ledger joins E74 notices. Its first page must use canonical E
    // and leave the same empty workspace as the open itself.
    let runs = vault_worker::data_kinds::backups::list_runs(
        session,
        serde_json::from_value(
            json!({"space":"agent-history","includeArchiveWide":true,"limit":1}),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(!runs["items"].as_array().unwrap().is_empty());
    replacement::assert_stage_clean(&f.root);
    assert!(replacement::saved_bytes(&f.root) == before);

    let archive = vault.agent_history().unwrap();
    let saved = listed_when_ready(&archive, &expected);
    for item in saved.values() {
        archive.chat_header(&item.id).unwrap();
    }
    for native in expected["readable"].as_array().unwrap() {
        let item = &saved[native.as_str().unwrap()];
        let header = archive.chat_header(&item.id).unwrap();
        assert!(
            header["visibleRecords"].as_u64() > Some(0),
            "{} {} opens with its records",
            item.harness,
            item.native_id
        );
    }

    let item = |field: &str| &saved[expected[field].as_str().unwrap()];
    assert!(item("starred").starred);
    assert!(item("putAway").put_away);
    assert!(item("trashed").trashed);
    let renamed = &saved[expected["renamed"]["nativeId"].as_str().unwrap()];
    assert_eq!(renamed.title.as_deref(), expected["renamed"]["title"].as_str());
    assert_eq!(renamed.title_source, "user");
    let projects = archive.project_list().unwrap();
    let project = projects["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["mainFolder"] == expected["project"]["mainFolder"])
        .expect("the renamed project is listed");
    assert_eq!(project["displayName"], expected["project"]["name"]);
    let section = projects["arrangement"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["name"] == expected["project"]["section"])
        .expect("the section the person made is kept");
    assert!(
        projects["arrangement"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["id"] == project["id"] && node["parent"] == section["id"]),
        "the project stays in the person's section"
    );
    assert_eq!(
        serde_json::to_value(archive.insight_preferences().unwrap()).unwrap(),
        expected["insightPreferences"]
    );

    drop(archive);
    drop(vault);
    f.session.close_vault().unwrap();
    assert_eq!(
        ledger(&f.root),
        (1, 1000, 1000),
        "first open must install the fresh reader baseline"
    );
    assert!(replacement::saved_bytes(&f.root) == before);
    let instance = || {
        fixture_read_model(&f.root)
            .query_row("SELECT instance FROM ah_reader_instance WHERE id=1", [], |r| {
                r.get::<_, String>(0)
            })
            .unwrap()
    };
    let first_instance = instance();
    let mut second = Vec::new();
    let session = &f.session;
    let again = vault_core::with_archive_upgrade_progress(
        |p| second.push(p),
        || session.background_vault().map_err(anyhow::Error::msg),
    )
    .unwrap();
    assert!(second.iter().all(|p| p.done), "second open started an upgrade: {second:?}");
    drop(again);
    f.session.close_vault().unwrap();
    assert!(replacement::saved_bytes(&f.root) == before);
    assert_eq!(ledger(&f.root), (1, 1000, 1000));
    assert_eq!(instance(), first_instance);
}

#[test]
#[ignore = "WORK-AH-ARCHIVE-SIZE: pending authored-only search and removal of the per-record copy"]
fn the_rebuilt_development_archive_searches_authored_text_without_a_per_record_copy() {
    let (f, vault, expected) = open_development_archive();
    let archive = vault.agent_history().unwrap();
    let saved = listed_when_ready(&archive, &expected);
    let renamed = &saved[expected["renamed"]["nativeId"].as_str().unwrap()];

    // What the new build must change. Collected, so one run shows every part still missing.
    archive.synchronize_search().unwrap();
    let native_of =
        |id: &str| saved.values().find(|item| item.id == id).map(|item| item.native_id.clone());
    let mut missing = Vec::new();
    let title_hits = search(&archive, expected["renamed"]["word"].as_str().unwrap());
    if title_hits.iter().map(|id| native_of(id)).collect::<Vec<_>>()
        != [Some(renamed.native_id.clone())]
    {
        missing.push(format!("the renamed title's word finds {title_hits:?}"));
    }
    for conversation in expected["search"].as_array().unwrap() {
        let owner = conversation["nativeId"].as_str().unwrap();
        for word in conversation["allowed"].as_array().unwrap() {
            let hits = search(&archive, word.as_str().unwrap());
            if hits.iter().map(|id| native_of(id)).collect::<Vec<_>>() != [Some(owner.into())] {
                missing.push(format!("{word} (searched text of {owner}) finds {hits:?}"));
            }
        }
        for word in conversation["excluded"].as_array().unwrap() {
            let hits = search(&archive, word.as_str().unwrap());
            if !hits.is_empty() {
                missing.push(format!("{word} (not searched) finds {hits:?}"));
            }
        }
    }
    drop(archive);
    drop(vault);
    f.session.close_vault().unwrap();
    if read_model_tables(&f.root).iter().any(|t| t == "ah_events") {
        missing.push("the read model still has ah_events".into());
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

#[path = "dev_archive/replacement.rs"]
mod replacement;
