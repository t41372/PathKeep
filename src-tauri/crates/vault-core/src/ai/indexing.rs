//! Responsibilities: one build or clear of the browsing semantic index for a provider, with
//! what goes around it: the `runs` row, the ledger row that mirrors whether the index is
//! complete, the job's progress, and the search groups after it; removing the indexes of
//! models no setting names any more.
//! Not responsible for: what a build reads and writes (`page_vectors`), the job queue and its
//! retries (`ai_queue` and the worker).
//! Failure modes: a stopped or failed build leaves the ledger saying ready for an index that
//! is not complete; a build whose job was taken over keeps writing beside the worker that took
//! it; a forget removes the index a running build or a search reads.
//! Tests: semantic-index.spec.ts (builds in the app, pause and resume, model switch).
use super::control::checkpoint_ai_run;
use super::native_ledger::{
    IndexJobSuccess, begin_ai_run, end_failed_ai_run, finalize_ai_run_success,
    record_index_ledger_failure, record_index_ledger_start, record_index_ledger_success,
};
use super::{
    AiRunCancelled, AiRunControl, EmbeddingProvider, IndexBuildLedger, page_vectors,
    validate_provider,
};
use crate::utils::now_rfc3339;
use crate::{
    AiIndexReport, AiIndexRequest, AiProviderPurpose, AiProviderRuntime, IndexBuildPhase,
    IndexBuildProgress, ReembedScope, Vault,
};
use anyhow::Result;
use serde_json::json;
use std::sync::{Arc, Mutex};
use vault_store::{CancelToken, Db, Priority, params_owned as params};

/// Builds the semantic index in the foreground, with nothing to stop it and no job to tell.
pub async fn build_ai_index(
    vault: &Vault,
    provider: &AiProviderRuntime,
    request: &AiIndexRequest,
) -> Result<AiIndexReport> {
    build_ai_index_with_control(vault, provider, request, None, None).await
}

/// Builds (or clears) the semantic index of `provider`'s model. `control` can stop it between
/// steps; `ledger` keeps its progress with the job running it, and its job's success is
/// recorded in the same commit as the ledger's.
pub async fn build_ai_index_with_control(
    vault: &Vault,
    provider: &AiProviderRuntime,
    request: &AiIndexRequest,
    control: Option<Arc<dyn AiRunControl>>,
    ledger: Option<Arc<dyn IndexBuildLedger>>,
) -> Result<AiIndexReport> {
    let engine = || super::select_embedding_provider(vault.paths(), provider);
    build_with(vault, provider, request, control, ledger, engine).await
}

/// Builds as the queue does with `engine` making the vectors, so a test needs no model.
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) async fn build_ai_index_on<E: EmbeddingProvider>(
    vault: &Vault,
    provider: &AiProviderRuntime,
    engine: E,
    request: &AiIndexRequest,
    control: Option<Arc<dyn AiRunControl>>,
    ledger: Option<Arc<dyn IndexBuildLedger>>,
) -> Result<AiIndexReport> {
    build_with(vault, provider, request, control, ledger, move || Ok(engine)).await
}

/// `engine` is asked for only when the request builds: clearing needs no service.
async fn build_with<E: EmbeddingProvider>(
    vault: &Vault,
    provider: &AiProviderRuntime,
    request: &AiIndexRequest,
    control: Option<Arc<dyn AiRunControl>>,
    ledger: Option<Arc<dyn IndexBuildLedger>>,
    engine: impl FnOnce() -> Result<E>,
) -> Result<AiIndexReport> {
    validate_provider(provider, AiProviderPurpose::Embedding)?;
    let run_id = begin_ai_run(
        vault,
        "ai_index",
        "manual",
        json!({
            "providerId": provider.config.id, "model": provider.config.default_model,
            "fullRebuild": request.full_rebuild, "clearOnly": request.clear_only,
            "limit": request.limit,
        }),
    )?;
    let result =
        run(vault, provider, request, control.as_ref(), ledger.as_deref(), run_id, engine).await;
    match &result {
        Ok(_) if !request.clear_only => {
            if let Err(error) =
                super::search_group_snapshots::warm_search_group_snapshots(vault, provider, None)
            {
                eprintln!("warming search groups after index pass: {error:#}");
            }
        }
        Ok(_) => {}
        Err(error) => {
            end_failed_ai_run(vault, run_id, error, json!({}));
            if let Err(recording) =
                record_index_ledger_failure(vault, provider, run_id, &format!("{error:#}"))
            {
                eprintln!("pathkeep: recording index failure: {recording:#}");
            }
        }
    }
    result
}

async fn run<E: EmbeddingProvider>(
    vault: &Vault,
    provider: &AiProviderRuntime,
    request: &AiIndexRequest,
    control: Option<&Arc<dyn AiRunControl>>,
    ledger: Option<&dyn IndexBuildLedger>,
    run_id: i64,
    engine: impl FnOnce() -> Result<E>,
) -> Result<AiIndexReport> {
    let (id, model) = (&provider.config.id, &provider.config.default_model);
    record_index_ledger_start(vault, provider, run_id, &now_rfc3339(), request)?;
    checkpoint_ai_run(control, "Index build stopped before it began.")?;
    let (pages, made, skipped, notes) = if request.clear_only {
        page_vectors::clear(vault, id, model)?;
        (0, 0, 0, vec!["Cleared the semantic index.".to_owned()])
    } else {
        let engine = engine()?;
        let options = page_vectors::Options {
            // A working set reads like an update: the index keeps only pages' texts anyway.
            rebuild: request.full_rebuild || request.scope == ReembedScope::Full,
            limit: request.limit.map(u64::from),
        };
        // The progress callback can't stop the build itself: a lost lease waits for the next
        // checkpoint, before the build reads or writes anything more.
        let lost = Mutex::new(None::<anyhow::Error>);
        let built = page_vectors::build(
            vault,
            provider,
            &engine,
            options,
            &CancelToken::new(),
            || {
                checkpoint_ai_run(control, "Index build stopped.")?;
                match lost.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    Some(error) => Err(error),
                    None => Ok(()),
                }
            },
            |progress| {
                let Some(ledger) = ledger else { return };
                if let Err(error) = ledger.record(job_progress(progress), progress.saved) {
                    lost.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(error);
                }
            },
            |_| {},
        )
        .await?;
        eprintln!("pathkeep: semantic index of {model}: {}", built.report);
        let generation = &built.generation;
        let notes = vec![format!(
            "The index holds {} page(s) with {} vector(s); the embedding service made {} of them \
             in this build and had nothing for {} text(s).",
            generation.pages,
            generation.vectors,
            built.report.made(),
            built.report.skipped(),
        )];
        (generation.pages, built.report.made(), built.report.skipped(), notes)
    };
    let finished_at = now_rfc3339();
    let job = ledger
        .and_then(IndexBuildLedger::job_id)
        .map(|id| IndexJobSuccess { id, summary: index_success_summary(pages, made) });
    let read = if request.clear_only { None } else { page_vectors::read_to(vault, id, model)? };
    if !record_index_ledger_success(vault, provider, run_id, &finished_at, request, read, job)? {
        return Err(AiRunCancelled::new("Index build stopped before completion.").into());
    }
    // The ledger and the queue's success have committed: a failure to record the run cannot
    // turn this into a failed build.
    if let Err(error) = finalize_ai_run_success(
        vault,
        run_id,
        json!({
            "providerId": id, "model": model, "pages": pages, "made": made, "skipped": skipped,
        }),
    ) {
        eprintln!("pathkeep: recording completed index run {run_id}: {error:#}");
    }
    Ok(AiIndexReport {
        job_id: None,
        run_id: Some(run_id),
        provider_id: id.clone(),
        model: model.clone(),
        pages,
        made,
        skipped,
        last_indexed_at: finished_at,
        notes,
    })
}

/// The summary a finished build's job keeps.
pub fn index_success_summary(pages: u64, made: u64) -> String {
    format!("{pages} page(s) indexed, {made} new vector(s).")
}

/// The progress a job keeps: the count is of pages, in the phases that read pages.
fn job_progress(progress: page_vectors::Progress) -> IndexBuildProgress {
    let (phase, counted) = match progress.phase {
        page_vectors::Phase::Starting => (IndexBuildPhase::Planning, false),
        page_vectors::Phase::Pages => (IndexBuildPhase::Pages, true),
        page_vectors::Phase::Changes => (IndexBuildPhase::Changes, true),
        page_vectors::Phase::Searches => (IndexBuildPhase::Searches, false),
        page_vectors::Phase::Merging => (IndexBuildPhase::Merging, false),
    };
    IndexBuildProgress {
        phase,
        done: if counted { progress.done } else { 0 },
        total: counted.then_some(progress.total),
        made: progress.made,
    }
}

/// Removes the index and the ledger row of every model `configured` doesn't name: a removed
/// service's, another model's than the one chosen. The caller keeps the chosen model and the
/// one searches read, so no build or search reads what this removes. Returns how many models'
/// indexes it removed.
pub fn forget_unconfigured_indexes(
    vault: &Vault,
    configured: &[(String, String)],
    control: Option<&Arc<dyn AiRunControl>>,
) -> Result<usize> {
    let indexed = vault.read(Db::Intelligence, |s| {
        Ok(s.query("SELECT provider_id,model FROM ai_index_ledger", (), |r| {
            Ok((r.get::<String>(0)?, r.get::<String>(1)?))
        })?)
    })?;
    for (provider, model) in indexed {
        if configured.contains(&(provider.clone(), model.clone())) {
            continue;
        }
        checkpoint_ai_run(control, "Index cleanup was stopped.")?;
        vault.write(Db::Intelligence, Priority::Batch, move |s| {
            s.execute(
                "DELETE FROM ai_index_ledger WHERE provider_id=?1 AND model=?2",
                params![provider, model],
            )?;
            Ok(())
        })?;
    }
    // By folder, not by ledger row: a build stopped before its first ledger write left files.
    page_vectors::remove_other_visit_indexes(vault, configured)?;
    page_vectors::remove_others(vault, configured)
}
