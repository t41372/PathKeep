//! Responsibilities: coordinate explicit source capture, interpretation and publication.
//! Not responsible for: scheduling, UI consent, cloud history, or modifying native sources.
//!
//! Capture can succeed while interpretation is partial. Destination failures abort
//! the operation; source limitations retain earlier evidence and produce diagnostics.
pub(crate) const WRITE_BYTES: usize = 8 << 20;
mod index_pause;
use crate::debug_delay;
pub use index_pause::IndexPause;
mod antigravity;
mod defaults;
#[cfg(test)]
mod deferred_tests;
mod devin;
pub(crate) use defaults::{ClaudeFolder, ToolsHome, claude_default_folder};
mod diagnostics;
mod report;
use diagnostics::RootOutcome;
pub use diagnostics::{CaptureOutcome, SaveWarning};
pub use report::{BackupReport, WarningSource};
use report::{append_diagnostics, issue, notify_phase, progress, record_diagnostics};
pub(crate) mod discovery;
pub use discovery::Discovery;
mod grant;
pub use grant::{DirectoryIdentity, directory_handle, directory_identity, directory_issue};
mod inventory;
pub use inventory::{
    InventoryCounts, InventoryObserver, RootInventory, inventory_root, inventory_root_bound,
    root_status,
};
pub use plan::{normalized_root, root_identity};
mod raw;
use raw::capture_raw;
#[cfg(test)]
mod git_io_tests;
#[cfg(test)]
mod page_reuse_tests;
#[cfg(test)]
mod publication_fault_tests;
#[cfg(test)]
mod publication_tests;
mod roots;
use roots::normalize_sources;
#[cfg(test)]
mod batch_media_tests;
mod batch_references;
mod batches;
pub mod files;
pub(crate) mod git;
pub(crate) mod lanes;
mod observations;
mod plan;
mod preparation;
mod projection;
mod publication;
mod publication_timer;
mod readiness;
#[cfg(test)]
mod readiness_tests;
mod rebuild;
mod reference_capture;
pub(crate) mod references;
mod reparse;
mod retained_heads;
mod retry;
mod timing;
mod unchanged;
pub use timing::BackupPhaseTimes;
pub(crate) use timing::PhaseTimer;
mod unreadable;
#[cfg(any(windows, test))]
mod windows_paths;
mod writer;

pub use defaults::{default_sources, known_sources};
pub use plan::{BackupPlan, PlannedArtifact, preview, source_identity};

use crate::archive::MembershipInput;
use crate::{
    Archive, Artifact, ArtifactKind, Diagnostic, Error, Result, SourceRoot,
    adapters::{SharedStore, adapter, common},
};
use serde::Serialize;
use std::sync::Arc;
use vault_store::CancelToken;

#[cfg(test)]
type InspectionObserver = Arc<dyn Fn(&std::path::Path) + Send + Sync>;

#[cfg(test)]
type SealObserver =
    Arc<dyn Fn(&Archive, &[crate::archive::RevisionInfo]) -> Result<()> + Send + Sync>;
#[cfg(test)]
type ReadbackObserver = Arc<dyn Fn(i64, u64) + Send + Sync>;
#[cfg(test)]
type GroupObserver = Arc<dyn Fn(i64) -> vault_store::Result<()> + Send + Sync>;

/// Explicit budgets and cancellation keep a single enormous transcript bounded.
#[derive(Clone)]
pub struct BackupOptions {
    #[cfg(test)]
    pub(crate) after_inspection: Option<InspectionObserver>,
    #[cfg(test)]
    pub(crate) before_model_group: Option<GroupObserver>,
    #[cfg(test)]
    pub(crate) before_group_install: Option<Arc<dyn Fn(usize) + Send + Sync>>,
    #[cfg(test)]
    pub(crate) after_group_save: Option<Arc<dyn Fn(usize) + Send + Sync>>,
    #[cfg(test)]
    pub(crate) after_private_seal: Option<SealObserver>,
    #[cfg(test)]
    pub(crate) readback_progress: Option<ReadbackObserver>,
    pub index_pause: Arc<IndexPause>,
    pub max_record_bytes: usize,
    pub read_git: bool,
    /// Desktop grants bind native directory identity across discovery and file opens.
    /// Standalone callers declare their source paths afresh on each invocation.
    pub approved_directories:
        Option<std::collections::BTreeMap<std::path::PathBuf, DirectoryIdentity>>,
    pub max_decoded_bytes: u64,
    pub cancel: CancelToken,
    pub progress: Option<Arc<dyn Fn(BackupProgress) + Send + Sync>>,
}

impl Default for BackupOptions {
    fn default() -> Self {
        Self {
            #[cfg(test)]
            after_inspection: None,
            #[cfg(test)]
            before_model_group: None,
            #[cfg(test)]
            before_group_install: None,
            #[cfg(test)]
            after_group_save: None,
            #[cfg(test)]
            after_private_seal: None,
            #[cfg(test)]
            readback_progress: None,
            index_pause: Default::default(),
            read_git: true,
            approved_directories: None,
            max_record_bytes: 16 * 1024 * 1024,
            max_decoded_bytes: 8 * 1024 * 1024 * 1024,
            cancel: CancelToken::new(),
            progress: None,
        }
    }
}

/// A durable boundary can drive a responsive UI without exposing conversation text.
#[derive(Clone, Debug, Serialize)]
pub struct BackupProgress {
    pub phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub units: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness: Option<crate::Harness>,
    pub source_id: String,
    pub revision_id: Option<i64>,
    pub bytes: u64,
}

impl Archive {
    /// Executes an explicitly selected set of roots. The caller owns consent;
    /// `preview` provides the matching read-only inventory before this write.
    pub fn backup(&self, sources: &[SourceRoot], options: &BackupOptions) -> Result<BackupReport> {
        options.validate()?;
        let _job = self.jobs.enter(Some(&options.cancel))?;
        let start = normalize_sources(self, sources).and_then(|selected| {
            check_cancel(options)?;
            Ok((self.start_backup_run()?, selected))
        });
        match start {
            Ok((run_id, selected)) => {
                self.execute_run(run_id, &selected, sources, options, Vec::new())
            }
            Err(e) => self.finish_reader_work(Err(e), options),
        }
    }

    /// Keep the owner's generation and producer slot alive from consent publication
    /// until the terminal report. Maintenance can signal and drain this lease.
    pub fn reserve_backup(self: &Arc<Self>, options: BackupOptions) -> Result<ReservedBackup> {
        options.validate()?;
        let job = self.jobs.enter(Some(&options.cancel))?;
        Ok(ReservedBackup {
            archive: self.clone(),
            options,
            phases_at_start: BackupPhaseTimes {
                membership: self.membership_time.elapsed(),
                reader_publication: self.reader_publication_time.elapsed(),
            },
            source_bytes_at_start: self.source_files.bytes_read(),
            _job: job,
        })
    }

    fn finish_reader_work<T>(&self, outcome: Result<T>, options: &BackupOptions) -> Result<T> {
        let flushed = self.reader_publication_time.measure(|| self.finalize_reader_work());
        if matches!(flushed, Err(Error::Cancelled)) {
            // The owner revoked the finalizer. Dirty tickets survive shutdown. On resume
            // they are finalized by idle maintenance or before the next reader header.
            self.reader_finalization_pending.store(true, std::sync::atomic::Ordering::Release);
        }
        self.jobs.request_collection();
        let collected = self.collect_reader_garbage_with_progress(&options.cancel, |count| {
            if let Some(report) = &options.progress {
                report(BackupProgress {
                    phase: "reader_cleanup".into(),
                    units: Some(count),
                    harness: None,
                    source_id: String::new(),
                    revision_id: None,
                    bytes: 0,
                });
            }
        });
        match flushed.and(outcome).and_then(|result| collected.map(|()| result)) {
            Err(Error::Store(vault_store::Error::Cancelled { .. }))
                if options.cancel.check().is_err() =>
            {
                Err(Error::Cancelled)
            }
            result => result,
        }
    }

    fn execute_run(
        &self,
        run_id: i64,
        selected: &[SourceRoot],
        declared: &[SourceRoot],
        options: &BackupOptions,
        unavailable: Vec<SaveWarning>,
    ) -> Result<BackupReport> {
        self.set_project_git(options.read_git);
        let mut capture_outcome = CaptureOutcome::default();
        // The owner rejected these selected directories before discovery could start.
        let mut issues = Vec::new();
        for warning in unavailable {
            capture_outcome
                .warning(&warning.diagnostic, warning.root_id.as_deref().zip(warning.tool));
            common::push_diagnostic(&mut issues, warning.diagnostic);
        }
        let mut report = BackupReport {
            status: "complete".into(),
            captured: 0,
            batch_files: 0,
            batch_bytes: 0,
            batch_transcript_bytes: 0,
            grouped_unchanged_files: 0,
            grouped_unchanged_bytes: 0,
            unchanged_bytes: 0,
            writer_windows: 0,
            writer_groups: 0,
            unchanged: 0,
            bytes: 0,
            run_id,
            capture_outcome: Some(capture_outcome),
            warning_sources: Default::default(),
            issues,
        };
        let captured = execute(self, selected, declared, options, &mut report);
        let captured = captured.and(self.finish_sightings());
        let published = self.finish_reader_work(captured, options);
        // Deferred heads can use the per-run summaries through the final switch.
        {
            let mut files = self.run_files.lock().expect("run files");
            report.writer_windows = files.windows;
            report.writer_groups = files.groups;
            *files = Default::default();
        }
        let outcome = published.and_then(|()| {
            if report.capture_outcome.as_ref().is_some_and(|o| o.warning_count > 0) {
                report.status = "partial".into();
            }
            self.end_backup_run(run_id, &report.status, &serde_json::to_value(&report)?)
        });
        if let Err(error) = outcome {
            report.status = if matches!(error, Error::Cancelled) {
                "interrupted"
            } else {
                let issue = Diagnostic {
                    omitted_warnings: Vec::new(),
                    code: "archive-publication-failed".into(),
                    path: None,
                    ordinal: None,
                    detail: Some(error.code().into()),
                };
                report.capture_outcome.as_mut().expect("backup outcome").warning(&issue, None);
                common::push_diagnostic(&mut report.issues, issue);
                if report.captured > 0 || report.unchanged > 0 { "partial" } else { "failed" }
            }
            .into();
            // Preserve the original error if the archive cannot even publish the
            // terminal receipt. Open will then recover the attempt as interrupted.
            if let Ok(mut saved) = serde_json::to_value(&report) {
                saved["error_code"] = serde_json::json!(error.code());
                let _ = self.end_backup_run(run_id, &report.status, &saved);
            }
            return Err(error);
        }
        Ok(report)
    }
}

/// The owner has reserved this slot before publishing an authorized request.
pub struct ReservedBackup {
    archive: Arc<Archive>,
    options: BackupOptions,
    source_bytes_at_start: u64,
    phases_at_start: BackupPhaseTimes,
    _job: crate::archive::lifetime::Job,
}

impl ReservedBackup {
    /// Native work performed while this producer owns the slot, including finalization on failure.
    pub fn phase_times(&self) -> BackupPhaseTimes {
        BackupPhaseTimes {
            membership: self.archive.membership_time.elapsed() - self.phases_at_start.membership,
            reader_publication: self.archive.reader_publication_time.elapsed()
                - self.phases_at_start.reader_publication,
        }
    }

    /// Bytes returned by native source file handles while this producer owns the slot.
    pub fn source_bytes_read(&self) -> u64 {
        self.archive.source_files.bytes_read() - self.source_bytes_at_start
    }

    /// The owner inserted this native run and its public receipt in one transaction.
    pub fn execute(
        &self,
        run_id: i64,
        sources: &[SourceRoot],
        unavailable: Vec<SaveWarning>,
    ) -> Result<BackupReport> {
        match normalize_sources(&self.archive, sources) {
            Ok(selected) => {
                self.archive.execute_run(run_id, &selected, sources, &self.options, unavailable)
            }
            Err(e) => self.archive.finish_reader_work(Err(e), &self.options),
        }
    }
}

fn execute(
    archive: &Archive,
    sources: &[SourceRoot],
    declared_roots: &[SourceRoot],
    options: &BackupOptions,
    report: &mut BackupReport,
) -> Result<()> {
    if !archive.search_path.try_exists()? {
        archive.synchronize_search_with_cancel(&|| options.cancel.check().is_err())?;
    }
    let root_ids = capture_sources(archive, sources, declared_roots, options, report)?;
    {
        let _gate = archive
            .publication_gate
            .lock()
            .map_err(|_| Error::Integrity("publication lock".into()))?;
        archive
            .reader_publication_time
            .measure(|| archive.flush_reader_heads_controlled(&options.cancel))?;
    }
    check_cancel(options)?;
    for (source, root) in sources.iter().zip(&root_ids) {
        let earlier = std::mem::take(&mut report.issues);
        if crate::Harness::DESKTOP.contains(&source.harness)
            && options.validate_root(&source.root).is_ok()
        {
            observations::folders(archive, source, options, report)?;
        }
        archive.lineage_issues_for(&mut report.issues, Some(source), &options.cancel)?;
        let issues = std::mem::replace(&mut report.issues, earlier);
        record_diagnostics(archive, source, root, None, report, issues)?;
    }
    archive.ensure_projects()?;
    archive.refresh_project_rollups()?;
    archive.refresh_insight_hours(&options.cancel)?;
    options.index_pause.synchronize(archive, options)?;
    maintenance(archive, options)?;
    // Unreferenced slices stay queued until a collection transaction succeeds.
    check_cancel(options)?;
    if archive.reclaim_slices_with_cancel(&options.cancel).is_err() {
        check_cancel(options)?;
        let mut cleanup = Vec::new();
        issue(&mut cleanup, "slice_reclamation_deferred", None);
        if let Some((source, root)) = sources.first().zip(root_ids.first()) {
            record_diagnostics(archive, source, root, None, report, cleanup)?;
        } else {
            report.issues.extend(cleanup);
        }
    }
    check_cancel(options)?;
    notify_phase(options, "finishing", None);
    check_cancel(options)
}

/// Publish source projections in bounded groups. A reader head waits for its
/// members and dependencies, including children discovered before their parents.
fn capture_sources(
    archive: &Archive,
    sources: &[SourceRoot],
    declared_roots: &[SourceRoot],
    options: &BackupOptions,
    report: &mut BackupReport,
) -> Result<Vec<String>> {
    let _batch = archive
        .reader_capture_batch
        .lock()
        .map_err(|_| Error::Integrity("capture batch lock".into()))?;
    archive.begin_identity_batch()?;
    let mut planned = Vec::new();
    for source in sources {
        check_cancel(options)?;
        planned.push(publication::inventory(source, options)?);
    }
    let pending = publication::Pending::plan(archive, sources, &mut planned, options)?;
    antigravity::capture_metadata(archive, sources, &mut planned, options, report)?;
    let root_ids = planned.iter().map(|p| p.root_id.clone()).collect();
    publication_timer::Publisher::run(archive, options, pending, |publisher| {
        for (source, plan) in sources.iter().zip(planned) {
            check_cancel(options)?;
            capture_root(archive, source, plan, declared_roots, options, report, publisher)?;
        }
        Ok(())
    })?;
    let events = archive.membership_time.measure(|| {
        archive.finish_identity_batch(
            crate::archive::MembershipRun::Capture(report.run_id),
            &options.cancel,
        )
    })?;
    for ((event, tool), count) in events {
        let harness = tool.parse()?;
        for _ in 0..count {
            notify_phase(options, event, Some(harness));
        }
    }
    Ok(root_ids)
}

enum StoreAttempt {
    Finished,
    Changing { earlier_copy_kept: bool },
}

/// The declaring root owns the retry queue and its diagnostics. A reference can
/// use another approved root to read its target while still reporting here.
struct RootCapture<'a> {
    archive: &'a Archive,
    declaring: &'a SourceRoot,
    root_id: String,
    declared_roots: &'a [SourceRoot],
    options: &'a BackupOptions,
    report: &'a mut BackupReport,
    retries: retry::Retries,
    outcome: RootOutcome,
    unchanged: unchanged::RootFiles<'a>,
}

fn capture_root(
    archive: &Archive,
    source: &SourceRoot,
    plan: publication::Inventory,
    declared_roots: &[SourceRoot],
    options: &BackupOptions,
    report: &mut BackupReport,
    pending: &publication_timer::Publisher<'_>,
) -> Result<()> {
    let publication::Inventory { root_id, discovery, files, mut issues, complete, tickets, state } =
        plan;
    let mut capture = RootCapture {
        archive,
        declaring: source,
        root_id: root_id.clone(),
        declared_roots,
        options,
        report,
        retries: retry::Retries::default(),
        outcome: state,
        unchanged: unchanged::RootFiles::load(
            archive,
            source,
            &root_id,
            options,
            discovery.as_ref(),
        )?,
    };
    if let Some(discovery) = discovery.as_ref() {
        let (result, cleanup) =
            preparation::with_lanes(archive, source, declared_roots, &files, options, |lanes| {
                batches::Files::run(
                    batches::Destination {
                        archive,
                        root: source,
                        root_id: &root_id,
                        run: capture.report.run_id,
                    },
                    options,
                    &files,
                    lanes,
                    pending,
                    |prepared_files| {
                        for file in &files {
                            let artifact = &file.artifact;
                            check_cancel(options)?;
                            let mut prepared = prepared_files.next()?;
                            if !discovery.still_selected() {
                                issue(&mut issues, "root_changed", source.root.to_str());
                                break;
                            }
                            if let Some(
                                preparation::Prepared::Published(c, _)
                                | preparation::Prepared::Committed(c),
                            ) = &mut prepared
                            {
                                for target in std::mem::take(&mut c.damaged_targets) {
                                    capture.with_file_issues(&artifact.relative_path, |root| {
                                        let changed = root.capture_reference(
                                            source,
                                            c.revision_id,
                                            &target.reference,
                                            (
                                                file.id.as_deref().expect("batch owner"),
                                                &artifact.relative_path,
                                            ),
                                            Some((target.id, target.chunks)),
                                        )?;
                                        let owner = file.id.as_deref().expect("batch owner");
                                        if changed
                                            && let Some(projection) =
                                                root.archive.current_projection_id(owner)?
                                        {
                                            root.archive
                                                .refresh_attachment_counter(owner, projection)?;
                                        }
                                        Ok(())
                                    })?;
                                }
                            }
                            let receipt = if let Some(store) =
                                adapter(source.harness).shared_store(artifact)
                            {
                                capture.capture_store(store, artifact, None)?;
                                None
                            } else if let Some(preparation::Prepared::Published(
                                captured,
                                receipt,
                            )) = prepared
                            {
                                capture.account_batch_file(file, *captured, receipt);
                                receipt.unit
                            } else {
                                capture.with_file_issues(&artifact.relative_path, |root| {
                                    root.process_artifact(
                                        &mut artifact.clone(),
                                        file.id.as_deref(),
                                        prepared,
                                    )
                                })?
                            };
                            append_diagnostics(
                                source,
                                &capture.root_id,
                                capture.report,
                                std::mem::take(&mut capture.unchanged.last_notes),
                            );
                            if !discovery.still_selected() {
                                issue(&mut issues, "root_changed", source.root.to_str());
                                break;
                            }
                            if let Some(id) = file.id.as_deref()
                                && !capture.retries.waiting.contains_key(id)
                            {
                                pending.finish(source.harness, id);
                            }
                            pending.schedule()?;
                            if let Some(unit) = receipt {
                                notify_phase(options, unit, Some(source.harness));
                            }
                        }
                        Ok(())
                    },
                )
            });
        if let Err(error) = cleanup {
            let mut diagnostics = Vec::new();
            issue(&mut diagnostics, "private_source_cleanup_deferred", None);
            diagnostics[0].detail = Some(error.code().into());
            // Include the issue in the terminal receipt even when Stop ends the run here.
            append_diagnostics(source, &root_id, capture.report, diagnostics);
        }
        capture.unchanged.flush(archive, source, capture.report.run_id)?;
        let outcome = capture.report.capture_outcome.as_mut().expect("backup outcome");
        outcome.note_count += capture.unchanged.note_counts.0;
        outcome.new_note_count += capture.unchanged.note_counts.1;
        result?;
        check_cancel(options)?;
        capture.drain_retries(discovery, pending)?;
        if !complete {
            issue(&mut issues, "source_discovery_failed", source.root.to_str());
        }
        check_cancel(options)?;
        let same_root = discovery.still_selected() && options.validate_root(&source.root).is_ok();
        if !same_root
            || (complete && !archive.observe_missing(capture.report.run_id, source, discovery)?)
        {
            issue(&mut issues, "root_changed", source.root.to_str());
        }
    }
    archive.set_coverage(&capture.root_id, issues.is_empty())?;
    capture.record_issues(None, issues)?;
    archive.root_outcome(
        capture.report.run_id,
        &capture.root_id,
        source,
        capture.outcome.state(),
    )?;
    for id in tickets {
        pending.finish(source.harness, &id);
    }
    pending.flush()
}

impl RootCapture<'_> {
    fn record_issues(&mut self, file: Option<&str>, issues: Vec<Diagnostic>) -> Result<()> {
        self.outcome.include(&issues);
        record_diagnostics(self.archive, self.declaring, &self.root_id, file, self.report, issues)
    }

    fn with_file_issues<T>(
        &mut self,
        path: &str,
        capture: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let previous = std::mem::take(&mut self.report.issues);
        let result = capture(self);
        let issues = std::mem::replace(&mut self.report.issues, previous);
        let value = result?;
        self.record_issues(Some(path), issues)?;
        Ok(value)
    }

    fn capture_store(
        &mut self,
        store: SharedStore,
        file: &Artifact,
        previous_kept: Option<bool>,
    ) -> Result<()> {
        let mut issues = Vec::new();
        let attempt = match store {
            SharedStore::DevinLocal => self.capture_devin(file, &mut issues, None)?,
        };
        self.record_issues(Some(&file.relative_path), issues)?;
        if let StoreAttempt::Changing { earlier_copy_kept } = attempt {
            let id = source_identity(self.declaring, file)?;
            if let Some(kept) = previous_kept {
                self.outcome.changing = true;
                retry::defer(
                    self.archive,
                    self.report,
                    self.declaring,
                    &self.root_id,
                    &id,
                    "file",
                    Some(file.relative_path.clone()),
                    kept && earlier_copy_kept,
                )?;
            } else {
                self.retries.queue(id, self.declaring, file).kind =
                    retry::RetryKind::Store { store, earlier_copy_kept };
            }
        }
        Ok(())
    }

    fn capture_raw(
        &mut self,
        id: &str,
        source: &SourceRoot,
        artifact: &Artifact,
        input: writer::Input,
        retry: bool,
    ) -> Result<raw::Raw> {
        self.unchanged.invalidate(id);
        capture_raw(self.archive, id, source, artifact, self.options, self.report, input, retry)
    }

    fn process_artifact(
        &mut self,
        artifact: &mut Artifact,
        source_id: Option<&str>,
        mut prepared: Option<preparation::Prepared>,
    ) -> Result<Option<&'static str>> {
        let source = self.declaring;
        check_cancel(self.options)?;
        let source_id = match source_id {
            Some(identity) => identity,
            None => {
                issue(
                    &mut self.report.issues,
                    "source_path_unrepresentable",
                    artifact.path.to_str(),
                );
                return Ok(None);
            }
        };
        let audit_role = self.archive.cowork_audit_role(source, artifact, self.report.run_id)?;
        if let Some(role) = audit_role {
            artifact.kind = role;
        }
        if let Some(task) = self.retries.waiting.get_mut(source_id) {
            task.kind = retry::RetryKind::File;
            task.artifact = artifact.clone();
            return Ok(None);
        }
        if let Some(preparation::Prepared::Damaged(chunks)) = prepared {
            self.archive.register_observation(
                source_id,
                source,
                artifact,
                Some(self.report.run_id),
            )?;
            if let raw::Raw::Repair(chunks) =
                raw::reject(self.archive, self.report, source_id, artifact, chunks, false, false)?
            {
                let task = self.retries.queue(source_id.to_owned(), source, artifact);
                task.kind = retry::RetryKind::File;
                task.chunks = chunks;
            }
            return Ok(None);
        }
        if let Some(preparation::Prepared::Committed(captured)) = prepared {
            let captured = raw::finish(
                self.archive,
                source_id,
                source,
                artifact,
                self.options,
                self.report,
                *captured,
                raw::Origin::RawOnly,
            )?;
            return self.publish_artifact(source, artifact, source_id, audit_role, captured);
        }
        if let Some(bytes) = self.unchanged.matches(
            self.archive,
            self.report.run_id,
            source_id,
            source,
            artifact,
            self.options,
            &mut prepared,
        )? {
            self.report.unchanged += 1;
            self.report.unchanged_bytes += bytes;
            self.report.record_group(bytes, true, false);
            return Ok(None);
        }
        match self.capture_raw(
            source_id,
            source,
            artifact,
            writer::Input::Discovered(prepared.map(Box::new)),
            false,
        )? {
            raw::Raw::Saved(captured) => {
                self.publish_artifact(source, artifact, source_id, audit_role, captured)
            }
            raw::Raw::Repair(chunks) => {
                let task = self.retries.queue(source_id.to_owned(), source, artifact);
                task.kind = retry::RetryKind::File;
                task.chunks = chunks;
                Ok(None)
            }
            raw::Raw::Changing => {
                self.retries.queue(source_id.to_owned(), source, artifact).kind =
                    retry::RetryKind::File;
                Ok(None)
            }
            raw::Raw::Unavailable(_) => Ok(None),
        }
    }

    fn publish_artifact(
        &mut self,
        source: &SourceRoot,
        artifact: &Artifact,
        source_id: &str,
        audit_role: Option<ArtifactKind>,
        mut captured: writer::Captured,
    ) -> Result<Option<&'static str>> {
        let archive = self.archive;
        let options = self.options;
        if captured.raw_view_finished && audit_role.is_none() {
            return Ok(None);
        }
        if artifact.relative_path.ends_with("/audit.jsonl")
            && source.harness == crate::Harness::ClaudeCode
        {
            let retired = audit_role == Some(ArtifactKind::Metadata);
            let id = source_id.to_owned();
            archive.store.write(
                vault_store::Db::AgentHistoryEvidence,
                vault_store::Priority::Batch,
                move |s| {
                    s.execute(
                        "UPDATE ah_sources SET kind=CASE WHEN ?2 THEN 'metadata' ELSE kind END,
                        audit_retired=?2 WHERE id=?1 AND audit_retired IS NOT ?2",
                        vault_store::params![id, i64::from(retired)],
                    )?;
                    Ok(())
                },
            )?;
        }
        if artifact.kind != ArtifactKind::Transcript
            || !adapter(source.harness).publishes_transcript(&artifact.relative_path)
            || (!artifact.current && !adapter(source.harness).current_source_only())
        {
            archive.retire_source_view(source_id, false)?;
            archive.set_coverage(source_id, captured.complete)?;
            return Ok(None);
        }
        if captured.byte_len == 0 && adapter(source.harness).needs_first_line_end() {
            issue(&mut self.report.issues, "empty_transcript", Some(&artifact.relative_path));
            archive.set_coverage(source_id, false)?;
            return Ok(None);
        }
        let parsed = captured.parsed.take();
        let prepared = match projection::prepare(
            archive,
            source,
            artifact,
            source_id,
            captured.input(),
            options,
            &mut self.report.issues,
            projection::Mode::Capture(parsed),
        )? {
            projection::Preparation::Ready(prepared) => prepared,
            projection::Preparation::Writing => {
                archive.file_problem(self.report.run_id, source_id, "unstable")?;
                return Ok(None);
            }
            projection::Preparation::Unreadable(parsed) => {
                let identified = unreadable::publish(
                    archive,
                    source_id,
                    captured.revision_id,
                    captured.revision_id,
                    options,
                    parsed.as_deref(),
                )?;
                if unreadable::record_notes(
                    &mut self.report.issues,
                    parsed,
                    &artifact.relative_path,
                    identified,
                ) {
                    archive.file_problem(self.report.run_id, source_id, "unknownFormat")?;
                }
                if identified && source.harness == crate::Harness::Antigravity
                    || !identified
                        && archive.retire_unidentified_revision(source_id, captured.revision_id)?
                {
                    archive.membership_time.measure(|| {
                        archive.observe_membership(
                            Some(self.report.run_id),
                            source_id,
                            captured.revision_id,
                            false,
                            MembershipInput::Lookup(None),
                            &options.cancel,
                        )
                    })?;
                }
                archive.unreadable_coverage(source_id, captured.revision_id)?;
                return Ok(None);
            }
        };
        for diagnostic in &prepared.report.diagnostics {
            if diagnostic.detail.as_deref() != Some("remote") {
                common::push_diagnostic(&mut self.report.issues, diagnostic.clone());
            }
        }
        if prepared.report.session.as_ref().is_some_and(|session| session.native_id.is_empty())
            && unreadable::publish(
                archive,
                source_id,
                captured.revision_id,
                captured.revision_id,
                options,
                None,
            )?
        {
            archive.unreadable_coverage(source_id, captured.revision_id)?;
            return Ok(None);
        }
        if prepared.report.diagnostics.iter().any(|d| {
            d.code.contains("unsupported")
                || matches!(
                    d.code.as_str(),
                    "session_metadata_unavailable" | "deepseek-format-limited"
                )
        }) {
            archive.file_problem(self.report.run_id, source_id, "unknownFormat")?;
        }
        let mut published = None;
        let prior =
            if prepared.attempt.is_none() { archive.published_identity(source_id)? } else { None };
        let complete = prepared.report.complete;
        let mut reference_changes = false;
        if !complete && prepared.report.diagnostics.is_empty() {
            issue(
                &mut self.report.issues,
                "source_interpretation_partial",
                Some(&artifact.relative_path),
            );
        }
        if let Some(media) = &captured.references {
            batch_references::account(self.report, options, media);
            batch_references::issues(media, &mut self.report.issues);
            reference_changes = true;
        }
        for reference in prepared.report.references.iter().filter(|_| captured.references.is_none())
        {
            check_cancel(options)?;
            reference_changes |= self.capture_reference(
                source,
                captured.revision_id,
                reference,
                (source_id, &artifact.relative_path),
                None,
            )?;
        }
        {
            let metadata = prepared.report.session.as_ref().expect("prepared metadata");
            if let Some((attempt, reader)) = &prepared.attempt {
                progress(options, source.harness, "projection_staged", source_id, &captured);
                check_cancel(options)?;
                published = Some(archive.publish_staged(
                    attempt,
                    metadata,
                    prepared.report.complete,
                    complete,
                    *reader,
                    &crate::read_model::JobControl {
                        cancel: options.cancel.clone(),
                        max_decoded_bytes: options.max_decoded_bytes,
                        ..Default::default()
                    },
                    captured.input(),
                )?);
                progress(options, source.harness, "projection_published", source_id, &captured);
            } else if let Some(projection_id) = archive.current_projection_id(source_id)? {
                archive.update_projection_coverage(
                    source_id,
                    projection_id,
                    prepared.report.complete,
                    complete,
                )?;
                if reference_changes {
                    archive.refresh_attachment_counter(source_id, projection_id)?;
                }
            }
        }
        if prepared.report.session.is_some_and(|m| !m.native_id.is_empty()) {
            let input = match published {
                Some(identity) => {
                    MembershipInput::Published { prior: identity.prior, current: identity.current }
                }
                None => MembershipInput::Lookup(prior),
            };
            return archive.membership_time.measure(|| {
                archive.observe_membership(
                    Some(self.report.run_id),
                    source_id,
                    captured.revision_id,
                    !captured.unchanged,
                    input,
                    &options.cancel,
                )
            });
        }
        Ok(None)
    }
}

pub(super) fn check_cancel(options: &BackupOptions) -> Result<()> {
    options.cancel.check().map_err(|_| Error::Cancelled)
}

/// Spend a fixed amount of foreground work on disposable staging/projections.
/// Embedders can continue the same bounded archive APIs during idle time; this
/// cannot delete a completed raw revision or a chunk still referenced by one.
pub(super) fn maintenance(archive: &Archive, options: &BackupOptions) -> Result<()> {
    for _ in 0..4 {
        check_cancel(options)?;
        let projections = archive.prune_obsolete_projection_batch(256)?;
        let captures = archive.prune_abandoned_capture_batch(256)?;
        let counters = archive.prune_attachment_counts()?;
        if archive.prune_reader_pages(256)? == 0
            && projections == 0
            && captures == 0
            && counters == 0
        {
            break;
        }
    }
    Ok(())
}

impl BackupOptions {
    fn validate(&self) -> Result<()> {
        if !(1..=64 * 1024 * 1024).contains(&self.max_record_bytes) || self.max_decoded_bytes == 0 {
            return Err(Error::InvalidInput(
                "capture byte budgets are outside supported bounds".into(),
            ));
        }
        Ok(())
    }
    fn directory(&self, root: &std::path::Path) -> Result<Option<&DirectoryIdentity>> {
        self.approved_directories
            .as_ref()
            .map(|grants| {
                grants
                    .get(root)
                    .ok_or_else(|| Error::InvalidInput("source has no reviewed directory".into()))
            })
            .transpose()
    }
    fn validate_root(&self, path: &std::path::Path) -> Result<()> {
        if let Some(expected) = self.directory(path)?
            && directory_identity(&directory_handle(path)?)? != *expected
        {
            return Err(Error::SourceChanged("approved directory was replaced".into()));
        }
        Ok(())
    }
}
