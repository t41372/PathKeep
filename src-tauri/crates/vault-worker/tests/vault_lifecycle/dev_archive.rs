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
    time::{Duration, Instant},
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

fn read_model_tables(root: &Path) -> Vec<String> {
    let db = rusqlite::Connection::open_with_flags(
        root.join(vault_layout::database_path(vault_store::Db::AgentHistoryReadModel)),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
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
    let out = fixture_dir();
    fs::create_dir_all(&out).unwrap();
    let file = fs::File::create(out.join("data.tar.gz")).unwrap();
    let mut tar =
        tar::Builder::new(flate2::write::GzEncoder::new(file, flate2::Compression::best()));
    tar.append_dir_all(".", &f.root).unwrap();
    tar.into_inner().unwrap().finish().unwrap();
    fs::write(out.join("expected.json"), serde_json::to_vec_pretty(&expected).unwrap()).unwrap();
}

/// What the first open of a development archive must give: no repair, every conversation
/// listed and readable, everything the person set, Records search over what was said and the
/// shell commands run (no other tool input, no tool output), and a read model without the
/// per-record copy.
#[test]
#[ignore = "WORK-AH-ARCHIVE-SIZE: red until the read model's content copies are removed"]
fn a_development_archive_opens_with_a_rebuilt_read_model_and_every_choice_kept() {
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

    let vault = f.reopen(false);
    // No repair prompt: History and its stores open as they are.
    vault.conversation_availability().unwrap();
    assert!(vault.available_kinds().contains(&vault_layout::DataScope::AgentHistory));
    let archive = vault.agent_history().unwrap();

    // The read model may be rebuilt in the background; History lists every conversation
    // once it is done.
    let total = expected["conversations"].as_u64().unwrap() as usize;
    let deadline = Instant::now() + Duration::from_secs(120);
    let saved = loop {
        let saved = by_native_id(&archive);
        if saved.len() == total || Instant::now() > deadline {
            break saved;
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    assert_eq!(saved.len(), total, "every saved conversation is listed");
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
