//! Responsibilities: prove the Settings review and confirmation against an isolated desktop
//! owner, real queue, publications and v0.5 files. No provider requests leave this process.
//! Not responsible for: ranking searches or testing the model picker.
use super::*;
use crate::command_error::CommandError;
use std::{fs, path::PathBuf};
use vault_core::{
    AiProviderConfig, AiProviderPurpose, AiProviderRuntime, ControlGate, Vault, ai, ai_queue,
    ai_sidecar::provider_table_name, semantic_index,
};
use vault_store::{Db, Priority};

fn archive(run: impl FnOnce(&DevIpcBridgeState, &Vault)) {
    let (_guard, platform) = isolated_env();
    let root = tempdir().unwrap();
    unsafe {
        std::env::set_var(PROJECT_ROOT_OVERRIDE_ENV, root.path());
        std::env::set_var(TEST_KEYRING_OVERRIDE_ENV, platform.path().join("keyring"));
        std::env::set_var(CHROME_USER_DATA_OVERRIDE_ENV, platform.path().join("chrome"));
    }
    let state =
        DevIpcBridgeState::without_app(SessionState::default(), DEFAULT_DEV_IPC_BRIDGE_PORT);
    ready_block_on(dispatch_command(&state, "initialize_archive", json!({"config":test_config()})))
        .unwrap();
    let vault = state.session.vault().unwrap();
    run(&state, &choose(&vault, "new", true));
}

fn choose(v: &Vault, model: &str, enabled: bool) -> Vault {
    let mut config = v.config().clone();
    config.ai.enabled = true;
    config.ai.semantic_index_enabled = enabled;
    config.ai.auto_index_after_backup = true;
    config.ai.embedding_provider_id = Some("embed".into());
    config.ai.embedding_providers = vec![AiProviderConfig {
        id: "embed".into(),
        purpose: AiProviderPurpose::Embedding,
        default_model: model.into(),
        base_url: Some("http://127.0.0.1:1/v1".into()),
        enabled: true,
        ..Default::default()
    }];
    config.agent_viewer.build_semantic_index = true;
    vault_core::save_config(&ControlGate::acquire(v.paths()), &config).unwrap();
    v.with_config(config)
}

fn provider(v: &Vault) -> AiProviderRuntime {
    AiProviderRuntime { config: v.config().ai.embedding_providers[0].clone(), api_key: None }
}

fn folder(v: &Vault, model: &str) -> PathBuf {
    v.paths()
        .artifact_path(vault_layout::ArtifactId::SemanticIndex)
        .join(provider_table_name("embed", model))
}

fn review(s: &DevIpcBridgeState) -> Value {
    ready_block_on(dispatch_command(s, "review_semantic_indexes", json!({"request":{}}))).unwrap()
}

fn entry<'a>(review: &'a Value, kind: &str, model: &str) -> &'a Value {
    review["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == kind && e["model"] == model)
        .unwrap_or_else(|| panic!("missing {kind} {model} in {review}"))
}

fn delete(s: &DevIpcBridgeState, r: &Value, ids: &[&Value]) -> Result<Value, CommandError> {
    ready_block_on(dispatch_command(
        s,
        "delete_semantic_indexes",
        json!({"request":{"previewId":r["previewId"],"entryIds":ids,"confirm":true}}),
    ))
}

#[test]
fn switching_keeps_the_serving_index_until_the_new_publication() {
    archive(|s, v| {
        let old = choose(v, "old", true);
        ai::build_seeded_index_for_fixture(&old, &provider(&old), 8, false).unwrap();
        let v = choose(&old, "new", true);
        let kept = [("embed".into(), "new".into()), ("embed".into(), "old".into())];
        vault_core::forget_unconfigured_indexes(&v, &kept, None).unwrap();
        let before = review(s);
        let serving = entry(&before, "pages", "old");
        assert_eq!(serving["role"], "serving");
        assert_eq!(serving["chosen"], false);
        assert_eq!(serving["providerId"], "embed");
        assert_eq!(serving["configured"], true);
        assert_eq!(serving["pages"], 0);
        assert_eq!(serving["urlRows"], 0);
        ai::build_seeded_index_for_fixture(&v, &provider(&v), 8, false).unwrap();
        vault_core::forget_unconfigured_indexes(&v, &kept[..1], None).unwrap();
        assert!(!folder(&v, "old").exists());
        let after = review(s);
        assert_eq!(after["entries"].as_array().unwrap().len(), 1);
        assert_eq!(entry(&after, "pages", "new")["role"], "serving");
    });
}

#[test]
fn deleting_the_fallback_ignores_progress_on_the_chosen_index() {
    archive(|s, v| {
        for phase in ["queued", "paused", "running"] {
            let old = choose(v, "old", true);
            ai::build_seeded_index_for_fixture(&old, &provider(&old), 8, false).unwrap();
            let v = choose(&old, "new", true);
            let dir = folder(&v, "new");
            fs::create_dir_all(&dir).unwrap();
            let job = ai_queue::request_index_job(&v, &Default::default(), false).unwrap().unwrap();
            match phase {
                "paused" => {
                    ai_queue::pause_ai_job(&v, job.id).unwrap();
                }
                "running" => {
                    ai_queue::claim_next_ai_job(&v, 300).unwrap().unwrap();
                }
                _ => {}
            }
            let r = review(s);
            let chosen = entry(&r, "pages", "new");
            assert_eq!(chosen["role"], "building");
            assert_eq!(chosen["buildState"], phase);
            assert_eq!(chosen["serving"], false);
            let old = entry(&r, "pages", "old");
            fs::write(dir.join("answers"), phase).unwrap();
            ai_queue::heartbeat_ai_job(&v, job.id).unwrap();
            let result = delete(s, &r, &[&old["id"]]).unwrap();
            assert_eq!(result, json!({"freedBytes":old["bytes"]}));
            assert!(!folder(&v, "old").exists());
            assert_eq!(fs::read_to_string(dir.join("answers")).unwrap(), phase);
            assert_eq!(ai_queue::load_ai_job(&v, job.id).unwrap().state, phase);
            assert!(!ai_queue::ai_job_stop_requested(&v, job.id).unwrap());
            let state = semantic_index::load_state(&v).unwrap();
            assert_eq!(state.serving, state.chosen);
            assert_eq!(entry(&review(s), "pages", "new")["serving"], true);
            ai_queue::cancel_ai_job(&v, job.id).unwrap();
            if phase == "running" {
                ai_queue::mark_running_ai_job_cancelled(&v, job.id, None).unwrap();
            }
        }
    });
}

#[test]
fn deleting_the_chosen_index_stops_its_job_and_prevents_automatic_first_builds() {
    archive(|s, v| {
        for phase in ["queued", "paused", "running"] {
            ai::build_seeded_index_for_fixture(v, &provider(v), 8, false).unwrap();
            let job = ai_queue::request_index_job(v, &Default::default(), false).unwrap().unwrap();
            if phase == "paused" {
                ai_queue::pause_ai_job(v, job.id).unwrap();
            } else if phase == "running" {
                ai_queue::claim_next_ai_job(v, 300).unwrap().unwrap();
            }
            let r = review(s);
            let chosen = entry(&r, "pages", "new");
            assert_eq!(chosen["chosen"], true);
            assert_eq!(chosen["buildState"], phase);
            delete(s, &r, &[&chosen["id"]]).unwrap();
            assert_eq!(ai_queue::load_ai_job(v, job.id).unwrap().state, "cancelled");
            assert!(!folder(v, "new").exists());
            assert!(!semantic_index::load_state(v).unwrap().chosen_complete);
            assert_eq!(vault_core::ai_index_status(v).unwrap().semantic_sidecar_bytes, 0);
            assert!(ai_queue::request_index_job(v, &Default::default(), true).unwrap().is_none());
            assert_eq!(ai_queue::resume_index_work(v).unwrap(), 0);
        }
    });
}

#[test]
fn visit_files_and_pages_of_the_same_model_are_distinct_even_when_search_is_off() {
    archive(|s, v| {
        let v = choose(v, "new", false);
        let dir = folder(&v, "new");
        fs::create_dir_all(&dir).unwrap();
        let visits =
            ai::page_vectors::plant_v05_for_tests(&v, "embed", "new", &[(1, vec![1.])]).unwrap();
        let removed =
            ai::page_vectors::plant_v05_for_tests(&v, "gone", "other", &[(2, vec![1.])]).unwrap();
        v.store()
            .write(Db::Intelligence, Priority::Interactive, |db| {
                db.execute("DELETE FROM ai_index_ledger WHERE provider_id='gone'", ())?;
                Ok(())
            })
            .unwrap();
        let r = review(s);
        let old = entry(&r, "visits", "new");
        assert_eq!(old["role"], "older-to-move");
        assert_eq!(entry(&r, "pages", "new")["bytes"], "0");
        let orphan = entry(&r, "visits", "other");
        assert_eq!(orphan["providerId"], "gone");
        assert_eq!(orphan["configured"], false);
        assert_eq!(orphan["role"], "unused");
        let file = visits.join("l1").join(format!("{}.pkvec", provider_table_name("embed", "new")));
        fs::write(&file, b"old format").unwrap();
        // The unselected build may advance. A change to the selected orphan still expires it.
        fs::write(removed.join("extra"), b"changed").unwrap();
        assert_eq!(
            delete(s, &r, &[&orphan["id"], &old["id"]]).unwrap_err().code.as_deref(),
            Some("preview-expired")
        );
        assert!(removed.exists());
        let fresh = review(s);
        let stale = entry(&fresh, "visits", "new");
        assert_eq!(stale["role"], "unused");
        assert_eq!(stale["id"], old["id"]);
        assert_eq!(stale["bytes"], "10");
        let job = ai_queue::request_index_job(&v, &Default::default(), false).unwrap().unwrap();
        delete(s, &fresh, &[&orphan["id"], &stale["id"]]).unwrap();
        assert!(dir.is_dir() && !visits.exists() && !removed.exists());
        assert_eq!(ai_queue::load_ai_job(&v, job.id).unwrap().state, "queued");
        assert_eq!(review(s)["entries"].as_array().unwrap().len(), 1);
    });
}

#[test]
fn a_changed_selection_expires_before_cancellation_and_free_keeps_its_contract() {
    archive(|s, v| {
        ai::build_seeded_index_for_fixture(v, &provider(v), 8, false).unwrap();
        let unreadable = folder(v, "unknown");
        fs::create_dir_all(&unreadable).unwrap();
        fs::write(unreadable.join("current"), b"bad").unwrap();
        let job = ai_queue::request_index_job(v, &Default::default(), false).unwrap().unwrap();
        let r = review(s);
        let unknown =
            r["entries"].as_array().unwrap().iter().find(|e| e["model"].is_null()).unwrap();
        assert_eq!(unknown["role"], "unused");
        let chosen = entry(&r, "pages", "new");
        fs::rename(unreadable.join("current"), unreadable.join("building")).unwrap();
        assert_eq!(
            delete(s, &r, &[&chosen["id"], &unknown["id"]]).unwrap_err().code.as_deref(),
            Some("preview-expired")
        );
        assert_eq!(ai_queue::load_ai_job(v, job.id).unwrap().state, "queued");
        let fresh = review(s);
        v.store()
            .write(Db::Intelligence, Priority::Interactive, |db| {
                db.execute("UPDATE ai_index_ledger SET state='incomplete'", ())?;
                Ok(())
            })
            .unwrap();
        assert_eq!(
            delete(s, &fresh, &[&chosen["id"]]).unwrap_err().code.as_deref(),
            Some("preview-expired")
        );
        assert_eq!(ai_queue::load_ai_job(v, job.id).unwrap().state, "queued");
        ai_queue::cancel_ai_job(v, job.id).unwrap();
        choose(v, "new", false);
        let free = ready_block_on(dispatch_command(
            s,
            "preview_free_semantic_index",
            json!({"request":{}}),
        ))
        .unwrap();
        let r = review(s);
        assert_eq!(delete(s, &r, &[&unknown["id"]]).unwrap()["freedBytes"], "3");
        assert_eq!(
            delete(s, &r, &[&unknown["id"]]).unwrap_err().code.as_deref(),
            Some("preview-expired")
        );
        assert_eq!(
            ready_block_on(dispatch_command(
                s,
                "free_semantic_index",
                json!({"request":{"previewId":free["previewId"],"confirm":true}})
            ))
            .unwrap_err()
            .code
            .as_deref(),
            Some("preview-expired")
        );
        assert!(folder(v, "new").is_dir());
    });
}

#[test]
fn deletion_requires_confirmation_and_a_nonempty_reviewed_selection() {
    archive(|s, _| {
        let request = |confirm, ids: Value| {
            let payload = json!({"request":{
                "previewId":"f1e73842-94c8-40bd-935d-255e6ace76b3",
                "entryIds":ids, "confirm":confirm
            }});
            ready_block_on(dispatch_command(s, "delete_semantic_indexes", payload))
                .unwrap_err()
                .code
        };
        assert_eq!(request(false, json!(["unknown"])).as_deref(), Some("invalid-request"));
        assert_eq!(request(true, json!([])).as_deref(), Some("invalid-request"));
        assert_eq!(request(true, json!(["unknown"])).as_deref(), Some("preview-expired"));
    });
}

#[cfg(unix)]
#[test]
fn a_linked_model_folder_is_never_followed() {
    archive(|s, v| {
        let outside = tempdir().unwrap();
        let file = outside.path().join("saved");
        fs::write(&file, b"keep").unwrap();
        let dir = folder(v, "new");
        fs::create_dir_all(&dir).unwrap();
        let r = review(s);
        fs::remove_dir(&dir).unwrap();
        std::os::unix::fs::symlink(outside.path(), &dir).unwrap();
        assert!(delete(s, &r, &[&entry(&r, "pages", "new")["id"]]).is_err());
        assert!(
            ready_block_on(dispatch_command(s, "review_semantic_indexes", json!({"request":{}})))
                .is_err()
        );
        assert_eq!(fs::read(file).unwrap(), b"keep");
    });
}

#[test]
fn a_switched_agent_publication_is_visible_but_only_freeable_while_off() {
    archive(|s, v| {
        let old = choose(v, "old", true);
        let archive = old.agent_history().unwrap();
        let runtime = provider(&old);
        // No conversations means no provider call, but a real sealed manifest is published.
        let engine = ai::select_embedding_provider(old.paths(), &runtime).unwrap();
        ready_block_on(ai::conversation_vectors::build(
            &archive,
            &runtime,
            &engine,
            &Default::default(),
            || Ok(()),
            |_, _| {},
            |_| {},
        ))
        .unwrap();
        let v = choose(&old, "new", true);
        let dir = folder(&v, "new");
        fs::create_dir_all(&dir).unwrap();
        let r = review(s);
        let agent = entry(&r, "agent", "old");
        assert_eq!(agent["role"], "unused");
        assert_eq!(agent["passages"], 0);
        assert_eq!(agent["deleteBlockedBy"], "task-action-unavailable");
        assert_eq!(
            delete(s, &r, &[&agent["id"], &entry(&r, "pages", "new")["id"]])
                .unwrap_err()
                .code
                .as_deref(),
            Some("task-action-unavailable")
        );
        assert!(dir.exists());
        choose(&v, "new", false);
        let off = review(s);
        let agent = entry(&off, "agent", "old");
        assert!(agent["deleteBlockedBy"].is_null());
        assert_eq!(delete(s, &off, &[&agent["id"]]).unwrap()["freedBytes"], agent["bytes"]);
        assert!(ai::conversation_vectors::current(&archive).unwrap().is_none());
        assert!(dir.exists());
    });
}

#[test]
fn a_pending_move_never_becomes_an_automatic_first_build_after_deletion() {
    archive(|s, v| {
        let visits =
            ai::page_vectors::plant_v05_for_tests(v, "embed", "new", &[(1, vec![1.])]).unwrap();
        let job = ai_queue::request_index_job(v, &Default::default(), true).unwrap().unwrap();
        let r = review(s);
        let old = entry(&r, "visits", "new");
        delete(s, &r, &[&old["id"]]).unwrap();
        assert!(!visits.exists());
        assert_eq!(ai_queue::load_ai_job(v, job.id).unwrap().state, "cancelled");
        assert_eq!(ai_queue::resume_index_work(v).unwrap(), 0);
    });
}

#[test]
fn resuming_a_move_can_still_copy_visits_beside_a_partial_page_index() {
    archive(|s, v| {
        for phase in ["paused", "running"] {
            let visits =
                ai::page_vectors::plant_v05_for_tests(v, "embed", "new", &[(1, vec![1.])]).unwrap();
            let pages = folder(v, "new");
            fs::create_dir_all(&pages).unwrap();
            fs::write(pages.join("answers"), b"already embedded").unwrap();
            // A started move owns the page ledger and still copies from the v0.5 lineage.
            v.store().write(Db::Intelligence, Priority::Interactive, |db| {
                db.execute("UPDATE ai_index_ledger SET state='incomplete',index_version='semantic-pages-v1'", ())?;
                Ok(())
            }).unwrap();
            let job = ai_queue::request_index_job(v, &Default::default(), false).unwrap().unwrap();
            if phase == "paused" {
                ai_queue::pause_ai_job(v, job.id).unwrap();
            } else {
                ai_queue::claim_next_ai_job(v, 300).unwrap().unwrap();
            }
            let r = review(s);
            let source = entry(&r, "visits", "new");
            assert_eq!(source["role"], "older-to-move");
            assert_eq!(source["chosen"], true);
            assert_eq!(source["buildState"], phase);
            assert_eq!(entry(&r, "pages", "new")["buildState"], phase);
            delete(s, &r, &[&source["id"]]).unwrap();
            assert_eq!(ai_queue::load_ai_job(v, job.id).unwrap().state, "cancelled");
            assert!(!visits.exists());
            assert_eq!(fs::read(pages.join("answers")).unwrap(), b"already embedded");
            let row = v
                .store()
                .read(Db::Intelligence, |db| {
                    db.query_one("SELECT state,index_version FROM ai_index_ledger", (), |r| {
                        Ok((r.get::<String>(0)?, r.get::<String>(1)?))
                    })
                })
                .unwrap();
            assert_eq!(row, ("incomplete".into(), "semantic-pages-v1".into()));
            assert_eq!(ai_queue::resume_index_work(v).unwrap(), 0);
        }
    });
}

#[test]
fn deleting_only_the_empty_page_folder_keeps_visit_reuse_manual() {
    archive(|s, v| {
        let visits =
            ai::page_vectors::plant_v05_for_tests(v, "embed", "new", &[(1, vec![1.])]).unwrap();
        fs::create_dir_all(folder(v, "new")).unwrap();
        let r = review(s);
        delete(s, &r, &[&entry(&r, "pages", "new")["id"]]).unwrap();
        assert_eq!(ai_queue::resume_index_work(v).unwrap(), 0);
        assert!(visits.is_dir());
        assert_eq!(entry(&review(s), "visits", "new")["role"], "older-to-move");
    });
}

#[test]
fn deleting_a_growing_index_counts_batches_written_after_review() {
    archive(|s, v| {
        let pages = folder(v, "new");
        fs::create_dir_all(&pages).unwrap();
        let job = ai_queue::request_index_job(v, &Default::default(), false).unwrap().unwrap();
        ai_queue::claim_next_ai_job(v, 300).unwrap().unwrap();
        let r = review(s);
        let chosen = entry(&r, "pages", "new");
        assert_eq!(chosen["bytes"], "0");
        fs::write(pages.join("answers"), b"new batch").unwrap();
        let result = delete(s, &r, &[&chosen["id"]]).unwrap();
        assert_eq!(result["freedBytes"], "9");
        assert!(!pages.exists());
        assert_eq!(ai_queue::load_ai_job(v, job.id).unwrap().state, "cancelled");
    });
}

#[test]
fn a_damaged_agent_store_does_not_hide_browsing_indexes() {
    archive(|s, v| {
        choose(v, "new", false);
        let pages = folder(v, "new");
        fs::create_dir_all(&pages).unwrap();
        let agent =
            v.paths().artifact_path(vault_layout::ArtifactId::AgentHistorySearch).join("semantic");
        fs::create_dir_all(&agent).unwrap();
        fs::write(agent.join("current"), b"retained").unwrap();
        let db = v.store().database_path(Db::AgentHistoryReadModel).to_owned();
        s.session.close_vault().unwrap();
        fs::write(db, b"bad").unwrap();
        let reopened = s.session.vault().unwrap();
        assert!(reopened.conversation_availability().is_err());
        let r = review(s);
        assert_eq!(r["entries"].as_array().unwrap().len(), 1);
        delete(s, &r, &[&entry(&r, "pages", "new")["id"]]).unwrap();
        assert!(!pages.exists());
        assert!(agent.join("current").exists());
    });
}

#[test]
fn review_does_not_reconcile_an_agent_first_save() {
    archive(|s, v| {
        let agent =
            v.paths().artifact_path(vault_layout::ArtifactId::AgentHistorySearch).join("semantic");
        fs::create_dir_all(&agent).unwrap();
        fs::write(agent.join("current"), b"retained").unwrap();
        // On an off space, backup recovery consumes the pending request without launching it.
        let mut cfg = v.config().clone();
        cfg.capture_policy.selection_ref = Some("previous-selection".into());
        cfg.capture_policy.pending_first_save = Some("pending-save".into());
        vault_core::save_config(&ControlGate::acquire(v.paths()), &cfg).unwrap();
        let r = review(s);
        assert!(r["entries"].as_array().unwrap().iter().any(|e| e["kind"] == "agent"));
        assert_eq!(
            vault_core::load_config(v.paths()).unwrap().capture_policy.pending_first_save,
            cfg.capture_policy.pending_first_save
        );
    });
}

#[cfg(unix)]
#[test]
fn an_inner_link_is_ignored_by_inventory_and_never_followed_by_free() {
    archive(|s, v| {
        choose(v, "new", false);
        let outside = tempdir().unwrap();
        let target = outside.path().join("saved");
        fs::write(&target, b"keep").unwrap();
        let pages = folder(v, "new");
        fs::create_dir_all(&pages).unwrap();
        fs::write(pages.join("answers"), b"abc").unwrap();
        std::os::unix::fs::symlink(outside.path(), pages.join("link")).unwrap();
        let free = ready_block_on(dispatch_command(
            s,
            "preview_free_semantic_index",
            json!({"request":{}}),
        ))
        .unwrap();
        assert_eq!(free["keptBytes"], "3");
        assert_eq!(entry(&review(s), "pages", "new")["bytes"], "3");
        ready_block_on(dispatch_command(
            s,
            "free_semantic_index",
            json!({"request":{
                "previewId":free["previewId"],"confirm":true
            }}),
        ))
        .unwrap();
        assert!(!pages.exists());
        assert_eq!(fs::read(target).unwrap(), b"keep");
    });
}

#[test]
fn legacy_sidecars_are_one_selectable_entry_in_the_browsing_total() {
    archive(|s, v| {
        let pages = folder(v, "new");
        fs::create_dir_all(&pages).unwrap();
        fs::write(pages.join("answers"), b"abc").unwrap();
        let legacy = &v.paths().semantic_index_dir;
        fs::create_dir_all(legacy.join("pieces")).unwrap();
        fs::write(legacy.join("current"), b"v1").unwrap();
        fs::write(legacy.join("pieces/data"), b"saved").unwrap();
        let r = review(s);
        let entries = r["entries"].as_array().unwrap();
        let total: u64 =
            entries.iter().map(|e| e["bytes"].as_str().unwrap().parse::<u64>().unwrap()).sum();
        assert_eq!(total, vault_core::ai_index_status(v).unwrap().semantic_sidecar_bytes);
        let old = entries.iter().find(|e| e["kind"] == "legacy").unwrap();
        assert_eq!(old["bytes"], "7");
        assert_eq!(old["role"], "unused");
        assert!(
            old["model"].is_null() && old["providerId"].is_null() && old["configured"].is_null()
        );
        assert_eq!(old["chosen"], false);
        fs::rename(legacy.join("current"), legacy.join("other")).unwrap();
        assert_eq!(
            delete(s, &r, &[&old["id"]]).unwrap_err().code.as_deref(),
            Some("preview-expired")
        );
        let new = review(s);
        assert_eq!(delete(s, &new, &[&old["id"]]).unwrap()["freedBytes"], "7");
        assert!(!legacy.exists() && pages.exists());
        assert_eq!(vault_core::ai_index_status(v).unwrap().semantic_sidecar_bytes, 3);
    });
}
