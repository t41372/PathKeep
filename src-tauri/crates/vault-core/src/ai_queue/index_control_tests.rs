//! Responsibilities: protect index ownership and automatic-work consent across queue races.
//! Not responsible for: provider execution or UI flows (reviewer E2E covers those).
use super::*;
use crate::{AiProviderConfig, AppConfig, EmbeddingIndexRef, IndexBuildPause};

fn configured(model: &str) -> Vault {
    let mut config = AppConfig::default();
    config.ai.embedding_provider_id = Some("embed".into());
    config.ai.embedding_providers = vec![AiProviderConfig {
        id: "embed".into(),
        default_model: model.into(),
        ..Default::default()
    }];
    Vault::open_temp().unwrap().with_config(config)
}
fn request(vault: &Vault, automatic: bool) -> Option<AiQueueJob> {
    request_index_job(vault, &AiIndexRequest::default(), automatic).unwrap()
}
fn ready(vault: &Vault, model: &str, finished: &str) {
    ready_as(vault, model, finished, crate::ai::AI_INDEX_LEDGER_VERSION);
}
fn ready_as(vault: &Vault, model: &str, finished: &str, version: &str) {
    let (model, finished, version) = (model.to_owned(), finished.to_owned(), version.to_owned());
    vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        s.execute("INSERT INTO ai_index_ledger(provider_id,model,sidecar_table,index_version,state,build_finished_at)
            VALUES('embed',?1,'test',?3,'ready',?2)", vault_store::params![model, finished, version])?;
        Ok(())
    }).unwrap();
}

/// The complete index of visits v0.5 left for the model: its file, and the row naming it.
fn left_by_v05(vault: &Vault, model: &str) {
    crate::ai::page_vectors::plant_v05_for_tests(vault, "embed", model, &[(1, vec![1.0])]).unwrap();
}

/// Failure modes: the archive closes under a job, and the failure that causes ends the job as
/// needing manual review, when nothing is wrong with it and the next open could carry it on.
#[test]
fn a_job_the_archive_closed_under_runs_again_at_the_next_open() {
    let vault = configured("model");
    let job = request(&vault, false).unwrap();
    claim_next_ai_job(&vault, 300).unwrap().unwrap();
    vault.begin_closing();
    let failure = AiJobFailure { error_message: "cancelled".into(), ..Default::default() };
    mark_ai_job_failed(&vault, job.id, None, &failure, false).unwrap();
    recover_owner_claims(vault.store(), false).unwrap();
    assert_eq!(load_ai_job(&vault, job.id).unwrap().state, "queued");
}

/// Failure modes: repeated requests create competing writers; pause loses where it was; a full
/// request silently replaces active partial work; a build reuses a clear; another writer starts
/// before the old writer stops.
#[test]
fn ai_queue_build_requests_reuse_progress_and_wait_for_the_previous_writer() {
    let vault = configured("old");
    let first = request(&vault, false).unwrap();
    assert_eq!(request(&vault, false).unwrap().id, first.id);
    let full = AiIndexRequest { full_rebuild: true, ..Default::default() };
    assert_eq!(request_index_job(&vault, &full, false).unwrap().unwrap().id, first.id);
    claim_next_ai_job(&vault, 300).unwrap().unwrap();
    let progress = crate::IndexBuildProgress {
        phase: crate::IndexBuildPhase::Pages,
        done: 64,
        total: Some(200),
        made: 64,
    };
    persist_index_progress(&vault, first.id, progress, true).unwrap();
    pause_ai_job(&vault, first.id).unwrap();
    mark_running_ai_job_cancelled(&vault, first.id, None).unwrap();
    assert_eq!(load_ai_job(&vault, first.id).unwrap().paused_by, Some(IndexBuildPause::User));
    assert_eq!(request(&vault, false).unwrap().id, first.id);
    let AiJobPayload::Index { progress: kept, .. } = load_ai_job_payload(&vault, first.id).unwrap()
    else {
        panic!("index")
    };
    assert_eq!(kept, progress, "a paused build still says where it was");
    claim_next_ai_job(&vault, 300).unwrap().unwrap();
    let mut config = vault.config().clone();
    config.ai.embedding_providers[0].default_model = "new".into();
    let changed = vault.with_config(config);
    let next = request(&changed, false).unwrap();
    assert_ne!(next.id, first.id);
    assert!(claim_next_ai_job(&changed, 300).unwrap().is_none());
    mark_running_ai_job_cancelled(&changed, first.id, None).unwrap();
    assert_eq!(claim_next_ai_job(&changed, 300).unwrap().unwrap().id, next.id);

    let vault = configured("model");
    let clear = enqueue_index_job(
        &vault,
        &AiIndexRequest {
            provider_id: Some("embed".into()),
            clear_only: true,
            ..Default::default()
        },
        false,
    )
    .unwrap();
    claim_next_ai_job(&vault, 300).unwrap().unwrap();
    let build = request(&vault, false).unwrap();
    assert_ne!(build.id, clear.id);
    assert_eq!(build.job_type, "index-build");
    assert!(ai_job_stop_requested(&vault, clear.id).unwrap());
    assert!(claim_next_ai_job(&vault, 300).unwrap().is_none());
    mark_running_ai_job_cancelled(&vault, clear.id, None).unwrap();
    assert_eq!(claim_next_ai_job(&vault, 300).unwrap().unwrap().id, build.id);
}

/// Failure modes: backup restarts an unfinished/cancelled first fill; it duplicates active work;
/// queue resume wakes a user/service pause; a pending pause becomes runnable after restart.
#[test]
fn ai_queue_backups_and_queue_resume_cannot_restart_work_the_user_stopped() {
    let vault = configured("model");
    assert!(request(&vault, true).is_none());
    ready(&vault, "model", "2026-10-15T00:00:00Z");
    let first = request(&vault, true).unwrap();
    assert!(request(&vault, true).is_none());
    pause_ai_job(&vault, first.id).unwrap();
    assert_eq!(resume_paused_jobs(&vault).unwrap(), 0);
    assert!(request(&vault, true).is_none());
    replay_ai_job(&vault, first.id, false).unwrap();
    claim_next_ai_job(&vault, 300).unwrap().unwrap();
    pause_ai_job(&vault, first.id).unwrap();
    recover_owner_claims(vault.store(), false).unwrap();
    assert_eq!(load_ai_job(&vault, first.id).unwrap().state, "paused");
    assert!(claim_next_ai_job(&vault, 300).unwrap().is_none());
    replay_ai_job(&vault, first.id, false).unwrap();
    claim_next_ai_job(&vault, 300).unwrap().unwrap();
    mark_ai_job_failed(
        &vault,
        first.id,
        None,
        &AiJobFailure {
            error_code: Some("service-unavailable".into()),
            error_message: "Failed to load model".into(),
            retryable: true,
            retry_after_seconds: 30,
            ..Default::default()
        },
        true,
    )
    .unwrap();
    assert_eq!(load_ai_job(&vault, first.id).unwrap().paused_by, Some(IndexBuildPause::Service));
    assert_eq!(resume_paused_jobs(&vault).unwrap(), 0);
    replay_ai_job(&vault, first.id, true).unwrap();
    assert_eq!(resume_paused_jobs(&vault).unwrap(), 1);
}

/// Failure modes: a partial chosen model hides the last complete index; removed services serve
/// deleted vectors; completion time loses to model name; ready chosen loses to newer old models.
#[test]
fn ai_queue_search_uses_the_latest_complete_configured_pair_until_chosen_is_ready() {
    let vault = configured("chosen");
    ready(&vault, "older", "2026-10-13T00:00:00Z");
    ready(&vault, "previous", "2026-10-14T00:00:00Z");
    let state = crate::semantic_index::load_state(&vault).unwrap();
    assert!(!state.chosen_complete);
    assert_eq!(
        state.serving,
        Some(EmbeddingIndexRef { provider_id: "embed".into(), model: "previous".into() })
    );
    ready(&vault, "chosen", "2026-10-12T00:00:00Z");
    let state = crate::semantic_index::load_state(&vault).unwrap();
    assert!(state.chosen_complete);
    assert_eq!(state.serving, state.chosen);
    let mut config = vault.config().clone();
    config.ai.embedding_providers.clear();
    let state = crate::semantic_index::load_state(&vault.with_config(config)).unwrap();
    assert!(state.serving.is_none());
}

/// Failure modes: the row v0.5 left for a model's complete index of visits makes the model's
/// index of pages look complete, or the one searches fall back to, before it is built; or keeps
/// the update after a backup, and the archive's opening, from asking for the build that moves
/// its vectors; or the opening asks for it when updates after backups are off, or twice.
#[test]
fn a_v05_index_counts_as_moving_not_complete_and_its_update_is_asked_for() {
    let vault = configured("chosen");
    left_by_v05(&vault, "chosen");
    left_by_v05(&vault, "older");
    let state = crate::semantic_index::load_state(&vault).unwrap();
    assert!(!state.chosen_complete);
    assert_eq!(state.serving, state.chosen, "no index of visits serves");

    // Updates after backups are off: the opening asks for nothing.
    assert_eq!(resume_index_work(&vault).unwrap(), 0);
    let mut config = vault.config().clone();
    config.ai.enabled = true;
    config.ai.semantic_index_enabled = true;
    config.ai.auto_index_after_backup = true;
    let vault = vault.with_config(config);
    assert_eq!(resume_index_work(&vault).unwrap(), 1, "the opening asks for the move");
    assert_eq!(resume_index_work(&vault).unwrap(), 1, "and only once");
    let queued = crate::ai_queue_status(&vault).unwrap();
    assert_eq!(queued.index_queued, 1);
    cancel_ai_job(&vault, queued.recent_jobs[0].id).unwrap();
    assert!(request(&vault, true).is_some(), "an update after a backup asks for it too");
}

/// Failure modes: Settings says the chosen model has no index yet while its v0.5 index waits to
/// be moved (§9 of `semantic-index-incremental-tradeoff.md`: it says the build moves it); or says
/// one waits when the row names no files (handed to 0.5.0, which has not built since), when the
/// row is another model's, or once an index of pages has replaced it.
#[test]
fn settings_learns_of_a_v05_index_only_while_the_chosen_one_has_files_to_move() {
    let vault = configured("chosen");
    let waiting = |vault: &Vault| crate::semantic_index::load_state(vault).unwrap().older_to_move;
    let set = |vault: &Vault, sql: &'static str| {
        vault
            .write(Db::Intelligence, Priority::Interactive, move |s| Ok(s.execute(sql, ())?))
            .unwrap();
    };
    assert!(!waiting(&vault), "no row");
    left_by_v05(&vault, "older");
    assert!(!waiting(&vault), "another model's v0.5 index");
    left_by_v05(&vault, "chosen");
    assert!(waiting(&vault), "the chosen model's v0.5 index");
    set(&vault, "UPDATE ai_index_ledger SET sidecar_table='' WHERE model='chosen'");
    assert!(!waiting(&vault), "a row handed to 0.5.0 names no files");
    left_by_v05(&vault, "chosen");
    set(&vault, "UPDATE ai_index_ledger SET state='building' WHERE model='chosen'");
    assert!(!waiting(&vault), "0.5.0 building its index again");
    set(
        &vault,
        "UPDATE ai_index_ledger SET state='ready',index_version='semantic-pages-v1' WHERE model='chosen'",
    );
    let state = crate::semantic_index::load_state(&vault).unwrap();
    assert!(state.chosen_complete && !state.older_to_move, "an index of pages replaced it");
}

/// Failure modes: a pause/cancel arriving between the worker's stop read and error write leaves
/// a running orphan or is overwritten as service failure; progress that saved nothing erases
/// retry attempts; a queue resume erases a stop already seen by the worker.
#[test]
fn ai_queue_stop_wins_a_concurrent_failure_and_only_saved_progress_renews_retries() {
    let vault = configured("model");
    let job = request(&vault, false).unwrap();
    claim_next_ai_job(&vault, 300).unwrap().unwrap();
    let reading = crate::IndexBuildProgress {
        phase: crate::IndexBuildPhase::Pages,
        done: 0,
        total: Some(1700),
        made: 0,
    };
    persist_index_progress(&vault, job.id, reading, false).unwrap();
    assert_eq!(load_ai_job(&vault, job.id).unwrap().attempt, 1, "nothing saved is not progress");
    let saved = crate::IndexBuildProgress { done: 1024, made: 1024, ..reading };
    persist_index_progress(&vault, job.id, saved, true).unwrap();
    assert_eq!(load_ai_job(&vault, job.id).unwrap().attempt, 0, "a saved piece earns retries back");
    pause_queued_jobs(&vault).unwrap();
    assert_eq!(resume_paused_jobs(&vault).unwrap(), 0);
    assert!(ai_job_stop_requested(&vault, job.id).unwrap());
    let result = mark_ai_job_failed(
        &vault,
        job.id,
        None,
        &AiJobFailure {
            error_code: Some("service-unavailable".into()),
            error_message: "offline".into(),
            retryable: true,
            retry_after_seconds: 30,
            ..Default::default()
        },
        false,
    )
    .unwrap();
    assert_eq!(result.state, "paused");
    assert_eq!(result.paused_by, Some(IndexBuildPause::Queue));
    assert_eq!(resume_paused_jobs(&vault).unwrap(), 1);
    let resumed = claim_next_ai_job(&vault, 300).unwrap().unwrap();
    let AiJobPayload::Index { progress, .. } = resumed.payload else {
        panic!("expected index job")
    };
    assert_eq!(progress, saved, "where the build was survives the reclaim");
    persist_index_progress(&vault, job.id, saved, false).unwrap();
    assert_eq!(load_ai_job(&vault, job.id).unwrap().attempt, 1, "saving nothing is not progress");
}

/// Failure modes: a job of no model that v0.5 left in the queue, with or without the cursor of
/// its index of visits, is assigned to today's model; an acknowledged queue resume is lost across
/// a crash; an active queue pause wakes up.
#[test]
fn ai_queue_recovery_preserves_pause_ownership_and_retires_jobs_of_no_model() {
    for queue_paused in [false, true] {
        let vault = configured("model");
        let job = request(&vault, false).unwrap();
        claim_next_ai_job(&vault, 300).unwrap().unwrap();
        pause_queued_jobs(&vault).unwrap();
        recover_owner_claims(vault.store(), queue_paused).unwrap();
        assert_eq!(
            load_ai_job(&vault, job.id).unwrap().state,
            if queue_paused { "paused" } else { "queued" }
        );
    }
    for (provider_id, next_history_id) in [None, Some("embed".to_owned())]
        .into_iter()
        .flat_map(|id| [0, 65].map(|cursor| (id.clone(), cursor)))
    {
        let vault = configured("model");
        let job = request(&vault, false).unwrap();
        // As v0.5 wrote it: no model, and where its index of visits was.
        let legacy = serde_json::json!({
            "kind": "index",
            "request": AiIndexRequest {
                provider_id,
                full_rebuild: true,
                scope: crate::ReembedScope::Full,
                ..Default::default()
            },
            "model": null,
            "cursor": {
                "nextHistoryId": next_history_id,
                "embeddedSoFar": if next_history_id == 0 { 0 } else { 64 },
            },
        });
        let json = legacy.to_string();
        vault
            .write(Db::Intelligence, Priority::Interactive, move |s| {
                s.execute(
                    "UPDATE ai_jobs SET payload_json=?1 WHERE id=?2",
                    vault_store::params![json, job.id],
                )?;
                Ok(())
            })
            .unwrap();
        recover_owner_claims(vault.store(), false).unwrap();
        assert_eq!(load_ai_job(&vault, job.id).unwrap().state, "cancelled");
        assert!(claim_next_ai_job(&vault, 300).unwrap().is_none());
    }
}

/// Failure modes: a worker dies on the last service retry, startup requeues the claim and the
/// attempt guard turns an unavailable service into failed or replaces the service's words.
#[test]
fn ai_queue_an_interrupted_last_service_retry_pauses_with_the_original_error() {
    let vault = configured("model");
    let job = request(&vault, false).unwrap();
    vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        s.execute("UPDATE ai_jobs SET attempt=max_attempts,error_code='service-unavailable',error_message='Failed to load model: Operation canceled' WHERE id=?1", [job.id])?; Ok(())
    }).unwrap();
    assert!(claim_next_ai_job(&vault, 300).unwrap().is_none());
    let paused = load_ai_job(&vault, job.id).unwrap();
    assert_eq!(paused.state, "paused");
    assert_eq!(paused.paused_by, Some(IndexBuildPause::Service));
    assert_eq!(paused.error_message.as_deref(), Some("Failed to load model: Operation canceled"));
}

/// Failure modes: corrupted JSON hides the whole status, an exhausted malformed queue head
/// rolls back quarantine and blocks valid work, or cancelling that row rolls back too.
#[test]
fn ai_queue_a_corrupt_payload_cannot_hide_or_block_valid_work() {
    let vault = configured("model");
    let broken = request(&vault, false).unwrap();
    vault
        .write(Db::Intelligence, Priority::Interactive, move |s| {
            s.execute(
                "UPDATE ai_jobs SET payload_json='{',attempt=max_attempts WHERE id=?1",
                [broken.id],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(load_ai_queue_status(&vault, false, 1, 8).is_ok());
    let valid = request(&vault, false).unwrap();
    assert_eq!(claim_next_ai_job(&vault, 300).unwrap().unwrap().id, valid.id);
    assert_eq!(load_ai_job(&vault, broken.id).unwrap().state, "failed");
    cancel_ai_job(&vault, valid.id).unwrap();
    mark_running_ai_job_cancelled(&vault, valid.id, None).unwrap();
    let another = request(&vault, false).unwrap();
    vault
        .write(Db::Intelligence, Priority::Interactive, move |s| {
            s.execute("UPDATE ai_jobs SET payload_json='{' WHERE id=?1", [another.id])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(cancel_ai_job(&vault, another.id).unwrap().state, "cancelled");
}

/// Failure modes: cancelling or pausing a queued update, rebuild or clear demotes the complete index,
/// making search drop it and the next build wipe it. Neither action may change readiness.
#[test]
fn ai_queue_stopping_a_queued_job_keeps_the_complete_index_ready() {
    for (pause, full_rebuild, clear_only) in [false, true].into_iter().flat_map(|pause| {
        [(false, false), (true, false), (false, true)].map(|(full, clear)| (pause, full, clear))
    }) {
        let vault = configured("model");
        ready(&vault, "model", "2026-10-15T00:00:00Z");
        let request = AiIndexRequest { full_rebuild, clear_only, ..Default::default() };
        let job = request_index_job(&vault, &request, false).unwrap().unwrap();
        if pause {
            pause_ai_job(&vault, job.id).unwrap();
        } else {
            cancel_ai_job(&vault, job.id).unwrap();
        }
        let state = crate::semantic_index::load_state(&vault).unwrap();
        assert!(state.chosen_complete);
        assert_eq!(state.serving, state.chosen);
    }
}
