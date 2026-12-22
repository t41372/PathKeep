//! Responsibilities: Settings receipts for freeing all browsing embeddings while off, or
//! choosing individual indexes to remove. The Agent index keeps its own consent rules.
//! Not responsible for: opening a provider, ranking searches or publishing index files.
use super::{ConfirmFreeIndex, Empty, Refusal, admitted_config, backups, semantic};
use crate::{VaultSession, intelligence::INDEX_EXECUTION};
use anyhow::Result;
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};
use uuid::Uuid;
use vault_core::{
    AiCapability, ControlGate, EmbeddingIndexRef, Vault,
    ai::{self, conversation_vectors as agent, page_vectors as pages},
    archive::ArchiveOpGate,
    semantic_index,
};

struct Preview {
    id: Uuid,
    owner: Weak<vault_store::Store>,
    kept: ai::KeptIndex,
    expires: Instant,
    config_stamp: String,
}
static PREVIEW: Mutex<Option<Preview>> = Mutex::new(None);

fn owner(s: &VaultSession) -> Result<(Vault, ArchiveOpGate)> {
    let paths = vault_core::project_paths()?;
    let config = admitted_config(&paths)?;
    if !config.initialized {
        return Err(Refusal::NotInitialized.into());
    }
    let v = match s.idle_vault()? {
        Some(v) => v,
        None => s.vault().map_err(anyhow::Error::msg)?,
    };
    let op = ArchiveOpGate::try_acquire(v.paths()).ok_or(Refusal::Busy)?;
    v.recheck_root()?;
    if !s.idle_vault()?.is_some_and(|current| Arc::ptr_eq(current.store(), v.store())) {
        return Err(Refusal::Busy.into());
    }
    Ok((v.with_config(config), op))
}

fn check_off(v: &Vault) -> Result<String> {
    let cfg = admitted_config(v.paths())?;
    if vault_core::ensure_ai_capability_enabled(&cfg, AiCapability::SemanticIndex).is_ok() {
        return Err(Refusal::ActionUnavailable.into());
    }
    vault_core::utils::file_sha256_hex(&v.paths().config_path)
}

fn refusal(error: anyhow::Error) -> anyhow::Error {
    match error.downcast_ref::<ai::RemovalRefusal>() {
        Some(ai::RemovalRefusal::Busy) => Refusal::Busy.into(),
        Some(ai::RemovalRefusal::Expired) => Refusal::Expired.into(),
        None => error,
    }
}

/// Review all retained models on this archive, replacing its previous confirmation.
pub fn preview(s: &VaultSession, _: Empty) -> Result<Value> {
    let (v, _op) = owner(s)?;
    let _execution = INDEX_EXECUTION.try_enter().ok_or(Refusal::Busy)?;
    let config_stamp = check_off(&v)?;
    let kept = ai::kept_browsing_index(&v).map_err(refusal)?;
    let id = Uuid::new_v4();
    let reply = json!({"previewId":id,"keptBytes":kept.bytes.to_string()});
    *PREVIEW.lock().unwrap() = Some(Preview {
        id,
        kept,
        owner: Arc::downgrade(v.store()),
        config_stamp,
        expires: Instant::now() + Duration::from_secs(300),
    });
    Ok(reply)
}

/// Consume the reviewed receipt. Settings can change again once the empty pointers commit.
pub fn free(s: &VaultSession, q: ConfirmFreeIndex) -> Result<Value> {
    if !q.confirm {
        return Err(Refusal::InvalidRequest.into());
    }
    let (v, _op) = owner(s)?;
    let _execution = INDEX_EXECUTION.try_enter().ok_or(Refusal::Busy)?;
    let config_stamp = check_off(&v)?;
    let receipt =
        PREVIEW.lock().unwrap().take_if(|p| p.id == q.preview_id).ok_or(Refusal::Expired)?;
    if receipt.expires <= Instant::now()
        || !receipt.owner.ptr_eq(&Arc::downgrade(v.store()))
        || config_stamp != receipt.config_stamp
    {
        return Err(Refusal::Expired.into());
    }
    let _work = crate::foreground_work::begin(crate::ForegroundWork::FreeUpSpace);
    ai::free_browsing_index(&v, &receipt.kept, || {
        let control = ControlGate::acquire(v.paths());
        if check_off(&v)? != receipt.config_stamp || receipt.expires <= Instant::now() {
            return Err(Refusal::Expired.into());
        }
        Ok(control)
    })
    .map_err(refusal)?;
    Ok(json!({"freedBytes":receipt.kept.bytes.to_string(),"keptBytes":"0"}))
}

struct Review {
    id: Uuid,
    owner: Weak<vault_store::Store>,
    expires: Instant,
    chosen: Option<EmbeddingIndexRef>,
    browsing: Vec<pages::ReviewedIndex>,
    agent: Option<agent::KeptIndex>,
}
static REVIEW: Mutex<Option<Review>> = Mutex::new(None);

/// The UI returns only ids from this owner's review, never a path or a model supplied by hand.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteIndexes {
    preview_id: Uuid,
    entry_ids: Vec<String>,
    confirm: bool,
}

/// Show the saved model even when it no longer serves or its service has been removed.
pub fn review(s: &VaultSession, _: Empty) -> Result<Value> {
    let (v, _op) = owner(s)?;
    let browsing = pages::review_indexes(&v)?;
    let cfg = v.config();
    let configured = |id: &str| cfg.ai.embedding_providers.iter().any(|p| p.id == id);
    let mut entries = Vec::new();
    for index in &browsing {
        let pair = index.pair.as_ref();
        entries.push(json!({
            "id": index.id,
            "kind": index.kind,
            "providerId": pair.map(|p| &p.provider_id),
            "model": pair.map(|p| &p.model),
            "configured": pair.map(|p| configured(&p.provider_id)),
            "bytes": index.bytes.to_string(),
            "pages": index.pages,
            "urlRows": index.url_rows,
            "passages": null,
            "role": index.role,
            "chosen": index.chosen,
            "serving": index.serving,
            "buildState": index.build_state,
            "deleteBlockedBy": null,
        }));
    }
    let agent = semantic::removal::review(&v).map(|(entry, kept)| {
        entries.push(entry);
        kept
    });
    let id = Uuid::new_v4();
    *REVIEW.lock().unwrap() = Some(Review {
        id,
        owner: Arc::downgrade(v.store()),
        expires: Instant::now() + Duration::from_secs(300),
        chosen: semantic_index::chosen(cfg),
        browsing,
        agent,
    });
    Ok(json!({"previewId":id,"entries":entries}))
}

/// Validate the entire selection before changing either archive. Only a selected browsing
/// build can make this wait for the index worker.
pub fn delete(s: &VaultSession, q: DeleteIndexes) -> Result<Value> {
    let mut ids: std::collections::HashSet<_> = q.entry_ids.iter().map(String::as_str).collect();
    if !q.confirm || ids.is_empty() || ids.len() != q.entry_ids.len() {
        return Err(Refusal::InvalidRequest.into());
    }
    let (v, _op) = owner(s)?;
    let r = REVIEW.lock().unwrap().take_if(|r| r.id == q.preview_id).ok_or(Refusal::Expired)?;
    if r.expires <= Instant::now()
        || !r.owner.ptr_eq(&Arc::downgrade(v.store()))
        || r.chosen != semantic_index::chosen(v.config())
    {
        return Err(Refusal::Expired.into());
    }
    let selected: Vec<_> = r.browsing.into_iter().filter(|i| ids.remove(i.id.as_str())).collect();
    let agent = r.agent.filter(|_| ids.remove("agent"));
    if !ids.is_empty() {
        return Err(Refusal::Expired.into());
    }
    let _work = crate::foreground_work::begin(crate::ForegroundWork::FreeUpSpace);
    if let Some(expected) = &agent {
        backups::admitted(s, true)?;
        if !selected.is_empty() {
            let _gate = ControlGate::acquire(v.paths());
            semantic::removal::check_off(&v)?;
            if agent::kept_index(v.agent_history()?.as_ref())? != *expected {
                return Err(Refusal::Expired.into());
            }
        }
    }
    // A browsing writer may still be stopping. Settings must remain writable meanwhile.
    let mut bytes = 0;
    if !selected.is_empty() {
        bytes = pages::delete_indexes(&v, selected, &INDEX_EXECUTION).map_err(refusal)?;
    }
    if let Some(kept) = agent {
        let _gate = ControlGate::acquire(v.paths());
        semantic::removal::check_off(&v)?;
        semantic::removal::remove(&v, &kept)?;
        bytes += kept.bytes;
    }
    Ok(json!({"freedBytes":bytes.to_string()}))
}

/// The last batch can still land after cancellation. An automatic request that races that
/// batch must find no complete ledger, even while deletion waits for the worker to exit.
#[test]
fn deleting_a_running_index_waits_for_its_last_write_and_closes_automatic_admission() {
    use crate::tests::{
        PROJECT_ROOT_OVERRIDE_ENV, TEST_KEYRING_OVERRIDE_ENV, chrome_user_data_fixture,
        configured_ai_config, lock_env,
    };
    use serde_json::from_value;
    use std::fs;
    use std::time::{Duration, Instant};
    use tempfile::tempdir;
    use vault_core::{ai, ai_queue};

    let _guard = lock_env();
    let dir = tempdir().unwrap();
    let chrome = chrome_user_data_fixture(dir.path());
    unsafe {
        std::env::set_var(PROJECT_ROOT_OVERRIDE_ENV, dir.path().join("archive"));
        std::env::set_var("CHB_CHROME_USER_DATA_DIR", chrome);
        std::env::set_var(TEST_KEYRING_OVERRIDE_ENV, dir.path().join("test-keyring"));
        std::env::set_var("PATHKEEP_PLATFORM_TEST_SANDBOX_DIR", dir.path().join("platform"));
    }
    let cfg = configured_ai_config();
    crate::initialize_archive_database(&cfg, None).unwrap();
    let session = VaultSession::default();
    let v = session.background_vault().unwrap().with_config(cfg.clone());
    session.wait_for_open_work();
    vault_platform::run_backup(&v, None).unwrap();
    let provider = vault_core::AiProviderRuntime {
        config: cfg.ai.embedding_providers[0].clone(),
        api_key: None,
    };
    ai::build_seeded_index_for_fixture(&v, &provider, 8, false).unwrap();
    let folder = v.paths().artifact_path(vault_layout::ArtifactId::SemanticIndex).join(
        vault_core::ai_sidecar::provider_table_name(
            &provider.config.id,
            &provider.config.default_model,
        ),
    );
    let permit = INDEX_EXECUTION.enter();
    let job = ai_queue::request_index_job(&v, &Default::default(), false).unwrap().unwrap();
    ai_queue::claim_next_ai_job(&v, 300).unwrap().unwrap();
    let r = review(&session, from_value(json!({})).unwrap()).unwrap();
    assert_eq!(r["entries"][0]["pages"], 1);
    assert_eq!(r["entries"][0]["urlRows"], 1);
    let deletion = std::thread::spawn(move || {
        delete(
            &session,
            from_value(json!({
                "previewId":r["previewId"],"entryIds":[r["entries"][0]["id"]],"confirm":true
            }))
            .unwrap(),
        )
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ai_queue::ai_job_stop_requested(&v, job.id).unwrap() {
        assert!(!deletion.is_finished() && Instant::now() < deadline, "the job never got a stop");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!deletion.is_finished());
    assert!(!vault_core::semantic_index::load_state(&v).unwrap().chosen_complete);
    fs::write(folder.join("answers"), b"last batch").unwrap();
    ai_queue::mark_running_ai_job_cancelled(&v, job.id, None).unwrap();
    assert!(ai_queue::request_index_job(&v, &Default::default(), true).unwrap().is_none());
    drop(permit);
    deletion.join().unwrap().unwrap();
    assert!(!folder.exists());
    assert_eq!(vault_core::list_history(&v, Default::default()).unwrap().items.len(), 1);
}

/// A settings save must finish while the browsing writer still has its permit. Re-enabling
/// Agent indexing in that window must protect its publication at the second check.
#[test]
fn mixed_deletion_releases_settings_while_waiting_and_rechecks_agent_permission() {
    use crate::tests::{
        PROJECT_ROOT_OVERRIDE_ENV, TEST_KEYRING_OVERRIDE_ENV, configured_ai_config, lock_env,
    };
    use serde_json::from_value;
    use std::{fs, sync::mpsc};
    use vault_core::ai_queue;

    let _guard = lock_env();
    let dir = tempfile::tempdir().unwrap();
    unsafe {
        std::env::set_var(PROJECT_ROOT_OVERRIDE_ENV, dir.path().join("archive"));
        std::env::set_var(TEST_KEYRING_OVERRIDE_ENV, dir.path().join("test-keyring"));
        std::env::set_var("PATHKEEP_PLATFORM_TEST_SANDBOX_DIR", dir.path().join("platform"));
    }
    let mut cfg = configured_ai_config();
    cfg.agent_viewer.build_semantic_index = false;
    crate::initialize_archive_database(&cfg, None).unwrap();
    let session = VaultSession::default();
    let v = session.background_vault().unwrap().with_config(cfg.clone());
    session.wait_for_open_work();
    let provider = &cfg.ai.embedding_providers[0];
    let pages = v
        .paths()
        .artifact_path(vault_layout::ArtifactId::SemanticIndex)
        .join(vault_core::ai_sidecar::provider_table_name(&provider.id, &provider.default_model));
    fs::create_dir_all(&pages).unwrap();
    let agent = v.agent_history().unwrap();
    let files = agent.semantic_files(&Default::default()).unwrap();
    fs::create_dir_all(files.path()).unwrap();
    files.write(None, "current", b"kept publication").unwrap();
    let current = files.path().join("current");
    drop(files);
    let permit = INDEX_EXECUTION.enter();
    let job = ai_queue::request_index_job(&v, &Default::default(), false).unwrap().unwrap();
    ai_queue::claim_next_ai_job(&v, 300).unwrap().unwrap();
    let r = review(&session, from_value(json!({})).unwrap()).unwrap();
    let ids: Vec<_> = r["entries"].as_array().unwrap().iter().map(|e| &e["id"]).collect();
    assert_eq!(ids.len(), 2);
    let request =
        from_value(json!({"previewId":r["previewId"],"entryIds":ids,"confirm":true})).unwrap();
    let worker = session.clone();
    let deletion = std::thread::spawn(move || delete(&worker, request));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ai_queue::ai_job_stop_requested(&v, job.id).unwrap() {
        assert!(!deletion.is_finished() && Instant::now() < deadline, "the job never got a stop");
        std::thread::sleep(Duration::from_millis(5));
    }
    let (saved, done) = mpsc::channel();
    let paths = v.paths().clone();
    let settings = std::thread::spawn(move || {
        cfg.agent_viewer.build_semantic_index = true;
        vault_core::save_config(&ControlGate::acquire(&paths), &cfg).unwrap();
        saved.send(()).unwrap();
    });
    let completed = done.recv_timeout(Duration::from_secs(3));
    drop(permit);
    settings.join().unwrap();
    let result = deletion.join().unwrap();
    completed.expect("settings were held while waiting for the browsing writer");
    assert_eq!(result.unwrap_err().to_string(), "task-action-unavailable");
    assert!(!pages.exists() && current.exists());
}
