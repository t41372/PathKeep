//! Responsibilities: preserve scheduled backup attempt evidence inside the owner.
//! Not responsible for: CLI transport or database implementation.
//! Failure modes: keyring/config/archive failure leaves no evidence; due skip or write
//! contention is misclassified. Tests: below and owner_requests/tests.rs.
use crate::{
    archive_flows::run_scheduled_backup_with_progress, context::load_background_backup_config,
};
use anyhow::{Error, Result};
use vault_core::{
    BackupReport, DataKind, ScheduleAttemptRecorder as AttemptRecorder,
    ScheduledBackupAttemptOutcome, ScheduledBackupAttemptPhase, ScheduledKindResult,
};
pub(super) fn run_scheduled_backup_cli(
    progress: &vault_owner_ipc::Progress,
    session: Option<&crate::VaultSession>,
    vault: &impl Fn() -> Result<vault_core::Vault>,
    session_key: Option<&str>,
) -> Result<String> {
    // The attempt ledger is written before the config is read, so that a failure to read it is
    // on record. An archive this build may not use gets no record: nothing is written into it.
    let paths = crate::context::usable_root()?;
    let mut attempt = AttemptRecorder::begin(&paths)?;

    attempt.advance(ScheduledBackupAttemptPhase::Keyring)?;
    let key = session_key;

    attempt.advance(ScheduledBackupAttemptPhase::Config)?;
    let config = match load_background_backup_config(&paths) {
        Ok(config) => config,
        Err(error) => {
            return Err(finalize_attempt_failure(&mut attempt, "config", error));
        }
    };

    let capture = session.map(|s| crate::data_kinds::backups::start_shared(s, true));
    run_kinds(
        &mut attempt,
        capture,
        config.capture_policy.backup_skip_reason(DataKind::Browsing, false),
        vault,
        |vault, receipt| {
            run_scheduled_backup_with_progress(
                vault,
                &paths,
                key,
                |event| {
                    progress.send(
                        serde_json::to_value(event).expect("backup progress is serializable"),
                    );
                },
                receipt,
            )
        },
    )
}

fn run_kinds(
    attempt: &mut AttemptRecorder,
    capture: Option<Result<crate::data_kinds::backups::SharedRun>>,
    skip: Option<&str>,
    open: impl FnOnce() -> Result<vault_core::Vault>,
    execute: impl FnOnce(
        &vault_core::Vault,
        &mut dyn FnMut(i64, &[vault_core::BackupProfileSummary]),
    ) -> Result<BackupReport>,
) -> Result<String> {
    let mut admitted = None;
    let browsing = (|| {
        if let Some(reason) = skip {
            return Ok((skipped_report(reason), None));
        }
        attempt.advance(ScheduledBackupAttemptPhase::Backup).map_err(|e| ("worker-error", e))?;
        let vault = open().map_err(|error| {
            let reason = if error.to_string().starts_with("keychain-unavailable:") {
                "keyring"
            } else {
                "archive-open"
            };
            (reason, error)
        })?;
        let origin = vault
            .store()
            .read(vault_store::Db::Archive, crate::data_kinds::backups::browsing_run_origin)
            .map_err(|e| ("archive-open", Error::new(e)))?;
        match execute(&vault, &mut |id, profiles| {
            admitted = Some((id, format!("browsing:{origin}/{id}"), saved_or_confirmed(profiles)))
        }) {
            Ok(report) => {
                let run_ref =
                    report.run.as_ref().map(|run| format!("browsing:{origin}/{}", run.id));
                Ok((report, run_ref))
            }
            Err(e) if e.is::<vault_core::BackupAlreadyRunning>() => {
                let mut report = skipped_report("write-lock");
                report.reason = Some("A backup is already running.".into());
                Ok((report, None))
            }
            Err(error) => Err((classify_backup_failure(&error), error)),
        }
    })();

    // All browsing locks are released. Only this request's own job has a join handle.
    let agent=capture.map(|started| {
        let mut run_ref=None;
        let outcome=started.and_then(|job| {
            if let crate::data_kinds::backups::SharedRun::Capturing{task,..}=&job {
                run_ref=Some(format!("agent-history:{task}"));
            }
            job.wait()
        });
        outcome.unwrap_or_else(|error| {
            log::warn!("Scheduled conversation capture failed: {error:#}");
            serde_json::json!({"kind":"agent-history","result":"failed","reason":"kind-unavailable","runRef":run_ref})
        })
    });
    let mut results = vec![match &browsing {
        Ok((report, run_ref)) => browsing_result(report, run_ref.clone()),
        Err((reason, error)) => {
            let saved = admitted.as_ref().is_some_and(|(_, _, saved)| *saved);
            let outcome = if error.chain().any(|e| {
                matches!(
                    e.downcast_ref::<vault_store::Error>(),
                    Some(vault_store::Error::Cancelled { .. })
                )
            }) {
                ScheduledBackupAttemptOutcome::Interrupted
            } else if saved {
                ScheduledBackupAttemptOutcome::Partial
            } else {
                ScheduledBackupAttemptOutcome::Failed
            };
            ScheduledKindResult {
                kind: DataKind::Browsing,
                outcome,
                saved_or_confirmed: saved,
                missed: true,
                reason_code: Some((*reason).into()),
                run_ref: admitted.as_ref().map(|(_, reference, _)| reference.clone()),
            }
        }
    }];
    if let Some(agent) = &agent {
        results.push(agent_result(agent));
    }

    match browsing {
        Ok((report, _)) => {
            attempt.finish_kinds(
                results,
                report.reason.as_deref(),
                report.run.as_ref().map(|r| r.id),
            )?;
            let mut reply = serde_json::to_value(report)?;
            if let Some(agent) = agent {
                reply["agentHistory"] = agent;
            }
            Ok(serde_json::to_string(&reply)?)
        }
        Err((_, error)) => {
            let detail = format!("{error:#}");
            match attempt.finish_kinds(results, Some(&detail), admitted.map(|(id, _, _)| id)) {
                Ok(()) => Err(error),
                Err(e) => Err(error.context(format!(
                    "additionally failed to persist scheduled-backup failure evidence: {e:#}"
                ))),
            }
        }
    }
}

fn skipped_report(reason: &str) -> BackupReport {
    BackupReport { due_skipped: true, reason_code: Some(reason.into()), ..Default::default() }
}

fn browsing_result(report: &BackupReport, run_ref: Option<String>) -> ScheduledKindResult {
    use ScheduledBackupAttemptOutcome::*;
    let (outcome, reason) = if report.run.as_ref().is_some_and(|r| r.status == "partial") {
        (Partial, "backup-incomplete")
    } else {
        classify_scheduled_report(report.due_skipped, report.reason_code.as_deref())
    };
    let saved_or_confirmed = saved_or_confirmed(&report.profiles);
    ScheduledKindResult {
        kind: DataKind::Browsing,
        outcome,
        reason_code: Some(reason.into()),
        missed: outcome == Partial,
        saved_or_confirmed,
        run_ref,
    }
}

fn saved_or_confirmed(profiles: &[vault_core::BackupProfileSummary]) -> bool {
    profiles.iter().any(|p| {
        p.outcome == vault_core::ProfileOutcome::Complete
            || p.checkpoint_created
            || p.new_urls > 0
            || p.new_visits > 0
            || p.new_downloads > 0
            || p.same_visits > 0
    })
}

fn agent_result(row: &serde_json::Value) -> ScheduledKindResult {
    use ScheduledBackupAttemptOutcome::*;
    let (outcome, reason) = match row["result"].as_str() {
        Some("success") => (Success, "backup-succeeded"),
        Some("partial") => (Partial, "backup-incomplete"),
        Some("failed") => (Failed, "worker-error"),
        Some("interrupted") => (Interrupted, "interrupted"),
        _ if row["kinds"][0]["decision"] == "already-running" => (Deferred, "already-running"),
        _ => (Skipped, "not-due"),
    };
    let saved_or_confirmed = ["filesCaptured", "filesUnchanged"]
        .iter()
        .any(|key| row["summary"][key].as_str().is_some_and(|count| count != "0"));
    ScheduledKindResult {
        kind: DataKind::AgentHistory,
        outcome,
        saved_or_confirmed,
        missed: matches!(outcome, Partial | Failed | Interrupted),
        reason_code: Some(row["reason"].as_str().unwrap_or(reason).into()),
        run_ref: row["runRef"].as_str().map(str::to_owned),
    }
}

fn classify_scheduled_report(
    due_skipped: bool,
    reason_code: Option<&str>,
) -> (ScheduledBackupAttemptOutcome, &'static str) {
    if !due_skipped {
        return (ScheduledBackupAttemptOutcome::Success, "backup-succeeded");
    }
    match reason_code {
        Some("write-lock") => (ScheduledBackupAttemptOutcome::Deferred, "write-lock"),
        Some("kind-off") => (ScheduledBackupAttemptOutcome::Skipped, "kind-off"),
        Some("kind-paused") => (ScheduledBackupAttemptOutcome::Skipped, "kind-paused"),
        Some("not-due") => (ScheduledBackupAttemptOutcome::Skipped, "not-due"),
        _ => (ScheduledBackupAttemptOutcome::Skipped, "worker-error"),
    }
}

fn classify_backup_failure(error: &anyhow::Error) -> &'static str {
    if error.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<vault_store::Error>(),
            Some(vault_store::Error::OwnedElsewhere { .. } | vault_store::Error::Busy { .. })
        )
    }) {
        return "write-lock";
    }
    if error.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|error| error.kind() == std::io::ErrorKind::StorageFull)
    }) {
        return "disk-full";
    }
    let detail = format!("{error:#}").to_ascii_lowercase();
    if detail.contains("disk full")
        || detail.contains("no space left")
        || detail.contains("database or disk is full")
    {
        return "disk-full";
    }
    if detail.contains("app lock") || detail.contains("pathkeep is locked") {
        return "app-lock";
    }
    if detail.contains("opening canonical archive")
        || detail.contains("opening source-evidence")
        || detail.contains("archive database")
        || detail.contains("sqlcipher")
        || detail.contains("not a database")
    {
        return "archive-open";
    }
    "worker-error"
}

fn finalize_attempt_failure(
    attempt: &mut AttemptRecorder,
    reason_code: &str,
    error: Error,
) -> Error {
    let detail = format!("{error:#}");
    match attempt.finish(
        ScheduledBackupAttemptOutcome::Failed,
        Some(reason_code),
        Some(&detail),
        None,
    ) {
        Ok(()) => error,
        Err(ledger_error) => error.context(format!(
            "additionally failed to persist scheduled-backup failure evidence: {ledger_error:#}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::finalize_attempt_failure;
    use crate::tests::{PROJECT_ROOT_OVERRIDE_ENV, lock_env, restore_env_var};
    use std::fs;
    use tempfile::tempdir;
    use vault_core::{ScheduleAttemptRecorder, project_paths};

    #[test]
    fn finalization_reports_when_failure_evidence_cannot_be_persisted() {
        let _guard = lock_env();
        let root = tempdir().expect("tempdir");
        let original_project_root = std::env::var_os(PROJECT_ROOT_OVERRIDE_ENV);
        unsafe {
            std::env::set_var(PROJECT_ROOT_OVERRIDE_ENV, root.path());
        }

        let paths = project_paths().expect("paths");
        let mut recorder = ScheduleAttemptRecorder::begin(&paths).expect("begin attempt");
        let attempts_path = paths.schedule_dir.join("attempts");
        fs::remove_dir_all(&attempts_path).expect("remove attempts directory");
        fs::write(&attempts_path, b"block attempt persistence").expect("block attempt directory");

        let error = finalize_attempt_failure(
            &mut recorder,
            "worker-error",
            anyhow::anyhow!("original scheduled worker failure"),
        );
        let rendered = format!("{error:#}");
        assert!(rendered.contains("original scheduled worker failure"));
        assert!(rendered.contains("additionally failed to persist"));

        restore_env_var(PROJECT_ROOT_OVERRIDE_ENV, original_project_root.as_deref());
    }
}

#[cfg(test)]
mod join_tests {
    use super::*;
    use crate::data_kinds::backups;
    use serde_json::json;
    use std::{
        fs,
        sync::{Arc, Mutex, mpsc},
        time::Duration,
    };

    #[test]
    fn early_browsing_errors_drain_the_scheduled_agent_job() {
        let _env = crate::tests::lock_env();
        for fault in ["phase", "open", "execution"] {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().join("archive");
            unsafe {
                std::env::set_var(crate::tests::PROJECT_ROOT_OVERRIDE_ENV, &root);
            }
            let paths = vault_core::project_paths().unwrap();
            let pi = temp.path().join("pi");
            fs::create_dir_all(pi.join("sessions")).unwrap();
            fs::write(
                pi.join("sessions/chat.jsonl"),
                b"{\"type\":\"session\",\"version\":3,\"id\":\"joined\",\"cwd\":\"/project\"}\n",
            )
            .unwrap();
            // A review binds the folder's normalized path. Windows can spell the
            // temp folder with a short 8.3 name, and macOS through `/var`.
            let pi = agent_history::capture::normalized_root(&pi).unwrap();
            let source =
                agent_history::SourceRoot { harness: agent_history::Harness::Pi, root: pi };
            let directory = agent_history::capture::directory_handle(&source.root).unwrap();
            let binding = json!([{"id":agent_history::capture::root_identity(&source).unwrap(),
                "tool":"pi","path":source.root,"directory":agent_history::capture::directory_identity(&directory).unwrap()}]);
            let mut cfg = crate::tests::initialized_config();
            cfg.capture_policy.agent_history = vault_core::KindState::On;
            cfg.capture_policy.selection_ref = Some("roots".into());
            cfg.capture_policy.enabled_tools.insert(vault_core::AgentTool::Pi);
            vault_core::save_config(&vault_core::ControlGate::acquire(&paths), &cfg).unwrap();
            let session = crate::VaultSession::default();
            let vault = session.background_vault().unwrap();
            vault.store().write(vault_store::Db::AgentHistoryEvidence, vault_store::Priority::Interactive, move |tx| {
                tx.execute("INSERT INTO ah_capture_selections(id,descriptor_json) VALUES('roots',?1)",[binding.to_string()])?;
                Ok(())
            }).unwrap();
            let (started, running) = mpsc::sync_channel(1);
            let (release, resume) = mpsc::channel();
            let mut_resume_once = Mutex::new(Some(resume));
            backups::register_recovery_events(
                &session,
                Arc::new(move |name, data| {
                    if name == "pathkeep://kind-backup-progress"
                        && data["phase"] == "discovery"
                        && let Some(resume) = mut_resume_once.lock().unwrap().take()
                    {
                        started.send(()).unwrap();
                        resume.recv_timeout(Duration::from_secs(10)).unwrap();
                    }
                }),
            );
            let mut attempt = AttemptRecorder::begin(&paths).unwrap();
            let capture = backups::start_shared(&session, true).unwrap();
            running.recv_timeout(Duration::from_secs(10)).unwrap();
            let record = fs::read_dir(paths.schedule_dir.join("attempts"))
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path();
            // A file where the attempts folder was, so saving the next phase fails
            // at once on every system. A folder in place of the record isn't enough:
            // Windows refuses that rename with "access denied", which is also what a
            // file another program holds gives, so the save waits and succeeds once
            // the folder below is put back.
            let attempts = record.parent().unwrap().to_owned();
            if fault == "phase" {
                fs::rename(&attempts, attempts.with_extension("held")).unwrap();
                fs::write(&attempts, b"").unwrap();
            }
            let (finished, reply) = mpsc::channel();
            std::thread::scope(|scope| {
                scope.spawn(move || {
                    let result = run_kinds(
                        &mut attempt,
                        Some(Ok(capture)),
                        None,
                        || {
                            anyhow::ensure!(fault != "open", "injected archive open");
                            Ok(vault)
                        },
                        |_, _| anyhow::bail!("injected browsing execution"),
                    );
                    finished.send(result).unwrap();
                });
                assert!(
                    matches!(
                        reply.recv_timeout(Duration::from_millis(100)),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    ),
                    "{fault} returned while Agent capture was blocked"
                );
                if fault == "phase" {
                    fs::remove_file(&attempts).unwrap();
                    fs::rename(attempts.with_extension("held"), &attempts).unwrap();
                }
                release.send(()).unwrap();
            });
            let error = format!("{:#}", reply.recv().unwrap().unwrap_err());
            assert!(
                error.contains(match fault {
                    "phase" => "persisting schedule attempt",
                    "open" => "injected archive open",
                    _ => "injected browsing execution",
                }),
                "{error}"
            );
            let attempt =
                &vault_core::load_schedule_attempt_ledger(&paths, 1.0, None).unwrap().attempts[0];
            assert_eq!(attempt.outcome, ScheduledBackupAttemptOutcome::Partial);
            assert_eq!(attempt.kind_results[0].outcome, ScheduledBackupAttemptOutcome::Failed);
            assert_eq!(attempt.kind_results[1].outcome, ScheduledBackupAttemptOutcome::Success);
            assert!(attempt.kind_results[1].run_ref.is_some());
        }
    }
}

#[cfg(test)]
mod failure_chain_tests {
    // The attempt ledger must not erase a typed machinery error after classification.
    #[derive(Debug)]
    struct ArchiveFailure;
    impl std::fmt::Display for ArchiveFailure {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("synthetic archive disk failure")
        }
    }
    impl std::error::Error for ArchiveFailure {}

    #[test]
    fn machinery_causes_are_classified_through_run_context() {
        // What the system reports when the disk is full: ENOSPC, or ERROR_DISK_FULL on Windows,
        // where 28 means the printer is out of paper.
        let full = if cfg!(windows) { 112 } else { libc::ENOSPC };
        let error = anyhow::Error::new(std::io::Error::from_raw_os_error(full))
            .context("backup run 1 failed");
        assert_eq!(super::classify_backup_failure(&error), "disk-full");
        let error = anyhow::Error::new(vault_store::Error::OwnedElsewhere {
            path: "synthetic archive".into(),
            source: std::fs::TryLockError::WouldBlock,
        })
        .context("backup run 1 failed");
        assert_eq!(super::classify_backup_failure(&error), "write-lock");
    }

    #[test]
    fn attempt_keeps_the_original_error_type() {
        let root = tempfile::tempdir().unwrap();
        let paths = vault_core::project_paths_with_root(root.path());
        let mut attempt = vault_core::ScheduleAttemptRecorder::begin(&paths).unwrap();
        let error = super::finalize_attempt_failure(
            &mut attempt,
            "archive-open",
            anyhow::Error::new(ArchiveFailure),
        );
        assert!(error.downcast_ref::<ArchiveFailure>().is_some());
    }
}
