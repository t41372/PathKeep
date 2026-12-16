//! Browsing originals, including the edits held beside rebuildable Insights tables.
use super::*;
use vault_store::{Db, Priority};
use vault_worker as w;

const URL: &str = "https://annotations.example.test/page";

pub(super) fn stars(session: &VaultSession, sample: Option<Sample>) -> Value {
    let vault = session.vault().unwrap();
    if let Some(sample) = sample {
        for (kind, key) in [
            ("domain", sample.mark("star") + ".test"),
            ("url", format!("https://{}.test/", sample.mark("page"))),
        ] {
            w::set_star(&vault, request(json!({"entityKind":kind,"entityKey":key}))).unwrap();
        }
    }
    let mut keys: Vec<_> = w::list_stars(&vault, None, Default::default(), None, None)
        .unwrap()
        .items
        .into_iter()
        .map(|item| (item.entity_kind.as_str(), item.entity_key))
        .collect();
    keys.sort();
    json!(keys)
}

pub(super) fn notes(session: &VaultSession, sample: Option<Sample>) -> Value {
    let vault = session.vault().unwrap();
    if let Some(sample) = sample {
        w::set_notes(&vault, request(json!({"url":URL,"notes":sample.mark("note")}))).unwrap();
    }
    json!(w::get_annotation(&vault, URL).unwrap().map(|a| a.notes))
}

pub(super) fn tags(session: &VaultSession, sample: Option<Sample>) -> Value {
    let vault = session.vault().unwrap();
    if let Some(sample) = sample {
        w::replace_tags(
            &vault,
            request(json!({"url":URL,"tags":[sample.mark("one"),sample.mark("two")]})),
        )
        .unwrap();
    }
    json!(w::get_annotation(&vault, URL).unwrap().map(|a| a.tags))
}

pub(super) fn categories(session: &VaultSession, sample: Option<Sample>) -> Value {
    if let Some(sample) = sample {
        w::set_site_category(
            &session.vault().unwrap(),
            "category.example.test",
            Some(if sample.second { "travel" } else { "education" }),
        )
        .unwrap();
    }
    strings(
        session,
        Db::Intelligence,
        "SELECT domain_category FROM site_dictionary_overrides WHERE target_value='category.example.test'",
    )
}

pub(super) fn rules(session: &VaultSession, sample: Option<Sample>) -> Value {
    let vault = session.vault().unwrap();
    if let Some(sample) = sample {
        let rule = json!({
            "ruleId":"catalog", "engineId":"catalog", "displayName":sample.mark("catalog"),
            "hostPattern":"catalog.test", "queryParamKey":sample.mark("term"),
            "enabled":true, "note":sample.mark("rule")
        });
        w::upsert_search_engine_rule(&vault, &request(rule)).unwrap();
    }
    json!(
        w::list_search_engine_rules(&vault)
            .unwrap()
            .into_iter()
            .filter(|r| r.rule_id == "catalog")
            .map(|r| (r.display_name, r.query_param_key, r.note))
            .collect::<Vec<_>>()
    )
}

/// Each sample's own chat, and one with the same id on both sides, so a merge shows which side
/// keeps a chat both have.
pub(super) fn ask(session: &VaultSession, sample: Option<Sample>) -> Value {
    let vault = session.vault().unwrap();
    if let Some(sample) = sample {
        for id in [sample.mark("ask"), "ask-shared".into()] {
            w::save_ai_conversation(
                &vault,
                &vault_core::SaveAgentConversationRequest {
                    id: id.clone(),
                    provider_id: Some(sample.mark("asked-provider")),
                    messages: vec![vault_core::AgentMessage {
                        id: sample.mark(&format!("{id}-msg")),
                        role: "user".into(),
                        content: sample.mark("question"),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            )
            .unwrap();
            w::rename_ai_conversation(
                &vault,
                &request(json!({"id":id,"title":sample.mark("renamed")})),
            )
            .unwrap();
        }
    }
    let mut out = json!({});
    let mut cursor = None;
    loop {
        let page = w::list_ai_conversations(
            &vault,
            &vault_core::ListAgentConversationsRequest { limit: Some(200), cursor },
        )
        .unwrap();
        for summary in page.conversations {
            let chat = w::load_ai_conversation(&vault, &summary.id).unwrap().unwrap();
            out[summary.id] = json!([chat.summary.title, chat.summary.provider_id, chat.messages]);
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break out;
        }
    }
}

fn dismiss(session: &VaultSession, task: String) {
    w::data_kinds::backups::control(
        session,
        request(json!({"taskId":task,"action":"dismiss"})),
        events(),
    )
    .unwrap();
}

pub(super) fn run_dismissal(session: &VaultSession, sample: Option<Sample>) -> Value {
    if let Some(sample) = sample {
        let stamp = if sample.second { "2026-11-10T10:00:00Z" } else { "2026-11-09T10:00:00Z" };
        // With stats, as every backup run since 0.3 is written: the schedule's status reads
        // them once a schedule is installed, and a NULL there failed every scenario on Windows
        // (on Linux the suite only writes a plan and never asks).
        let sql = "INSERT INTO runs(run_type,trigger,started_at,finished_at,status,stats_json)
                   VALUES('backup','manual',?1,?1,'partial','{}') RETURNING id";
        let id = session
            .vault()
            .unwrap()
            .store()
            .write(Db::Archive, Priority::Interactive, move |tx| {
                tx.query_one(sql, [stamp], |r| Ok(r.get::<i64>(0)?))
            })
            .unwrap();
        dismiss(session, format!("browsing:run/{id}"));
    }
    strings(
        session,
        Db::Archive,
        "SELECT name FROM archive_meta WHERE name LIKE 'taskDismissal/run/%' AND value='1' ORDER BY name",
    )
}

pub(super) fn queue_dismissal(session: &VaultSession, sample: Option<Sample>) -> Value {
    if let Some(sample) = sample {
        let stamp = if sample.second { "2026-11-10T10:00:00Z" } else { "2026-11-09T10:00:00Z" };
        let sql="INSERT INTO ai_jobs(job_type,state,priority,attempt,payload_json,available_at,created_at,updated_at)
                   VALUES('index-build','failed',100,1,'{}',?1,?1,?1) RETURNING id";
        let id = session
            .vault()
            .unwrap()
            .store()
            .write(Db::Intelligence, Priority::Interactive, move |tx| {
                tx.query_one(sql, [stamp], |r| Ok(r.get::<i64>(0)?))
            })
            .unwrap();
        dismiss(session, format!("browsing:index/{id}"));
    }
    strings(
        session,
        Db::Archive,
        "SELECT name FROM archive_meta WHERE name LIKE 'taskDismissal/job/%' AND value='1' ORDER BY name",
    )
}

pub(super) fn import_labels(session: &VaultSession, sample: Option<Sample>) -> Value {
    let vault = session.vault().unwrap();
    if let Some(sample) = sample {
        let source = vault.paths().app_root.parent().unwrap().join("chrome/Default/History");
        let input = json!({
            "sourcePath":source,"browserFamily":"chrome","browserName":sample.mark("browser"),
            "profileId":sample.mark("invariant-profile"),"profileName":sample.mark("laptop"),"dryRun":false
        });
        let imported = w::import_browser_history_source(&vault, None, &request(input)).unwrap();
        let batch = imported.import_batch.expect("manual history import");
        w::revert_import_batch_detail(&vault, batch.id).unwrap();
        if sample.second {
            w::restore_import_batch_detail(&vault, batch.id).unwrap();
        }
    }
    strings(
        session,
        Db::Archive,
        "SELECT json_array(p.browser_product,p.profile_name,p.profile_key,b.status) FROM source_profiles p JOIN import_batches b ON b.profile_id=p.profile_key WHERE p.profile_key LIKE 'invariant-profile-%' ORDER BY p.profile_key",
    )
}

pub(super) fn browsing_files(session: &VaultSession, sample: Option<Sample>) -> Value {
    let vault = session.vault().unwrap();
    if let Some(sample) = sample {
        crate::support::seed_page_text(&vault, &sample.mark("saved page text"));
    }
    let paths = vault
        .store()
        .read(Db::Archive, |tx| {
            tx.query("SELECT file_path FROM snapshots ORDER BY id", (), |r| Ok(r.get::<String>(0)?))
        })
        .unwrap();
    let checkpoints: Vec<_> = paths
        .iter()
        .map(|path| {
            let path = std::path::Path::new(path);
            assert!(path.exists(), "missing checkpoint {}", path.display());
            path.strip_prefix(&vault.paths().app_root).unwrap()
        })
        .collect();
    let blobs = vault.store().read(Db::Intelligence, |tx| {
        tx.query("SELECT readable_text_blob_path FROM page_content_enrichments WHERE readable_text_blob_path IS NOT NULL ORDER BY canonical_url", (), |r| Ok(r.get::<String>(0)?))
    }).unwrap();
    let bodies: Vec<_> = blobs
        .iter()
        .map(|path| {
            std::fs::read_to_string(vault.paths().intelligence_blobs_dir.join(path)).unwrap()
        })
        .collect();
    json!({"checkpoints": checkpoints, "savedText": bodies})
}
