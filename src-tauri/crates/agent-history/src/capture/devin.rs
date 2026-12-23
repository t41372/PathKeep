//! Responsibilities: capture a shared Devin store through one pinned census and record member sightings.
//! Not responsible for interpreting messages or granting reads beyond the reviewed directory.
use super::{
    files::{self, FileMark},
    writer::{self, CaptureFailure, Captured},
    *,
};
use crate::{
    adapters::devin::{member_path, unsupported},
    sqlite,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vault_store::{Db, OptionalRow, Priority, params};

mod store;
use store::{Store, TABLES};
pub(super) use store::{StorePreview, preview};

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct StoreMarks {
    main: FileMark,
    wal: Option<FileMark>,
}
impl StoreMarks {
    fn matches_saved(&self, saved: &Self) -> bool {
        self.main.matches_saved(&saved.main)
            && match (&self.wal, &saved.wal) {
                (Some(now), Some(old)) => now.matches_saved(old),
                (None, None) => true,
                _ => false,
            }
    }

    fn matches_after_read(&self, after: &Self) -> bool {
        self.main == after.main
            && (self.wal == after.wal
                || self.wal.is_none() && after.wal.as_ref().is_some_and(FileMark::is_empty))
    }
}

fn marks(file: &Artifact, root: &SourceRoot) -> Result<StoreMarks> {
    let main = files::file_mark(&file.path, &root.root)?;
    let wal = match files::file_mark(&file.path.with_file_name("sessions.db-wal"), &root.root) {
        Ok(mark) => Some(mark),
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    Ok(StoreMarks { main, wal })
}

#[derive(Serialize, Deserialize)]
struct Census {
    marks: StoreMarks,
    run: String,
    members_digest: String,
}

fn cached(archive: &Archive, key: &str) -> Result<Option<Census>> {
    let key = key.to_owned();
    let raw: Option<String> = archive.store.read(Db::AgentHistoryReadModel, move |s| {
        s.query_one("SELECT value FROM ah_meta WHERE key=?1", [key], |r| Ok(r.get::<String>(0)?))
            .optional()
    })?;
    Ok(raw.and_then(|v| serde_json::from_str(&v).ok()))
}
fn remember(archive: &Archive, key: String, value: &Census) -> Result<()> {
    let value = serde_json::to_string(value)?;
    archive.store.write(Db::AgentHistoryReadModel, Priority::Batch, move |s| {
        s.execute("INSERT OR REPLACE INTO ah_meta(key,value) VALUES(?1,?2)", params![key, value])
    })?;
    Ok(())
}

/// The evidence fingerprint covers every member identity and the exact retained
/// revision observed in the named run, including the empty census. Source IDs and
/// revision digests are fixed-width SHA-256 hex strings.
fn census_digest(mut members: Vec<(String, i64, String)>) -> String {
    members.sort_unstable();
    let mut hash = Sha256::new();
    for (source, revision, digest) in members {
        hash.update(source.as_bytes());
        hash.update(revision.to_be_bytes());
        hash.update(digest.as_bytes());
    }
    hex::encode(hash.finalize())
}

fn member(file: &Artifact, path: String) -> Artifact {
    Artifact { relative_path: path, kind: ArtifactKind::Transcript, ..file.clone() }
}

struct MemberCapture<T> {
    artifact: Artifact,
    id: String,
    raw: T,
}

impl<'a> RootCapture<'a> {
    fn replay_devin(
        &self,
        file: &Artifact,
        receipt: &Census,
    ) -> Result<Option<Vec<MemberCapture<Captured>>>> {
        let root = self.declaring.root.to_string_lossy().into_owned();
        let root_id = self.root_id.clone();
        let public_id = receipt.run.clone();
        let prior = self.archive.store.read(Db::AgentHistoryEvidence, move |tx| {
            let run = tx.query_one(
                "SELECT b.id FROM ah_backup_runs b JOIN ah_run_roots rr ON rr.run_id=b.id
                 WHERE b.public_id=?1 AND rr.root_id=?2 AND rr.tool='devin'
                   AND b.finished_at IS NOT NULL AND b.status IN ('complete','partial')",
                params![public_id, root_id],
                |row| Ok(row.get::<i64>(0)?),
            ).optional()?;
            let Some(run) = run else { return Ok(None) };
            let present = tx.query_one(
                "SELECT count(*) FROM ah_sources WHERE root=?1 AND harness='devin'
                 AND kind='transcript' AND missing_since IS NULL",
                [root.as_str()],
                |row| Ok(row.get::<i64>(0)?),
            )?;
            let rows = tx.query(
                "SELECT s.id,s.relative_path,r.id,r.digest,r.byte_len
                 FROM ah_sources s JOIN ah_revisions r ON r.source_id=s.id AND r.id=s.latest_revision_id
                 WHERE EXISTS(SELECT 1 FROM ah_source_observations o WHERE o.source_id=s.id
                       AND o.seen=1 AND o.run_id<=?1)
                    AND s.root=?2 AND s.harness='devin' AND s.kind='transcript'
                    AND s.missing_since IS NULL AND r.state='complete' AND r.bytes_retained=1",
                params![run, root],
                |row| Ok((row.get::<String>(0)?,row.get::<String>(1)?,row.get::<i64>(2)?,
                          row.get::<String>(3)?,row.get::<i64>(4)?)),
            )?;
            Ok((rows.len() as i64 == present).then_some(rows))
        })?;
        let Some(prior) = prior else { return Ok(None) };
        if receipt.members_digest
            != census_digest(
                prior
                    .iter()
                    .map(|(id, _, rev, digest, _)| (id.clone(), *rev, digest.clone()))
                    .collect(),
            )
        {
            return Ok(None);
        }
        let mut members = Vec::with_capacity(prior.len());
        for (id, path, rev, _, bytes) in prior {
            check_cancel(self.options)?;
            let artifact = member(file, path);
            self.archive.register_observation(
                &id,
                self.declaring,
                &artifact,
                Some(self.report.run_id),
            )?;
            self.archive.unchanged_file(self.report.run_id, &id, rev, bytes as u64)?;
            members.push(MemberCapture {
                artifact,
                id,
                raw: Captured::unchanged(rev, bytes as u64),
            });
        }
        Ok(Some(members))
    }

    /// A member that cannot supply its evidence stays observed. Its sibling exports continue.
    fn stage_devin_members(
        &self,
        file: &Artifact,
        db: &rusqlite::Connection,
        deadline: std::time::Instant,
        repair: Option<(&str, &[String])>,
        members: &mut Vec<MemberCapture<Option<writer::StagedDatabase<'a>>>>,
        issues: &mut Vec<Diagnostic>,
    ) -> std::result::Result<bool, CaptureFailure> {
        use CaptureFailure::{Destination, Source};
        if let Some(reason) = store::schema_reason(db).map_err(Source)? {
            issues.push(unsupported(reason, &file.relative_path));
            return Ok(false);
        }
        let source_error = |e| Source(sqlite::source_error(e));
        let mut stmt = db.prepare(store::MEMBER_IDS).map_err(source_error)?;
        let mut rows = stmt.query([]).map_err(source_error)?;
        let mut complete = true;
        while let Some(row) = rows.next().map_err(source_error)? {
            notify_phase(self.options, "member_found", Some(self.declaring.harness));
            check_cancel(self.options).map_err(Source)?;
            let Ok(native) = row.get::<_, String>(0) else {
                issue(issues, "invalid_session_id", Some(&file.relative_path));
                complete = false;
                continue;
            };
            let artifact = member(file, member_path(&native));
            let id = source_identity(self.declaring, &artifact).map_err(Source)?;
            if repair.is_some_and(|(target, _)| target != id) {
                continue;
            }
            self.archive
                .reserve_staging_source(&id, self.declaring, &artifact)
                .map_err(Destination)?;
            let capture = writer::stage_database(
                self.archive,
                &id,
                self.options,
                repair.map_or(&[], |(_, chunks)| chunks),
                |out| {
                    let report = sqlite::export_member(
                        db,
                        out,
                        &|| self.options.cancel.check().is_err(),
                        deadline,
                        &native,
                        TABLES,
                    )?;
                    Ok((report, None))
                },
            );
            match capture {
                Ok(raw) => members.push(MemberCapture { artifact, id, raw: Some(raw) }),
                Err(Destination(e)) => return Err(Destination(e)),
                Err(Source(_)) => {
                    check_cancel(self.options).map_err(Source)?;
                    members.push(MemberCapture { artifact, id, raw: None });
                }
            }
        }
        Ok(complete)
    }

    fn missing_devin_members<T>(&self, members: &[MemberCapture<T>]) -> Result<Vec<String>> {
        let root = self.declaring.root.to_string_lossy().into_owned();
        let seen = serde_json::to_string(&members.iter().map(|m| &m.id).collect::<Vec<_>>())?;
        Ok(self.archive.store.read(Db::AgentHistoryEvidence, move |s| {
            s.query(
                "SELECT id FROM ah_sources WHERE root=?1 AND harness='devin' AND kind='transcript'
             AND id NOT IN (SELECT value FROM json_each(?2))",
                params![root, seen],
                |r| Ok(r.get::<String>(0)?),
            )
        })?)
    }

    fn publish_devin_member(&mut self, member: MemberCapture<Captured>) -> Result<()> {
        let MemberCapture { artifact, id, raw } = member;
        check_cancel(self.options)?;
        let receipt = self.with_file_issues(&artifact.relative_path, |root| {
            root.report.record_saved(root.options, root.declaring.harness, &id, &raw);
            root.publish_artifact(root.declaring, &artifact, &id, None, raw)
        })?;
        if let Some(event) = receipt {
            notify_phase(self.options, event, Some(self.declaring.harness));
        }
        Ok(())
    }

    pub(super) fn capture_devin(
        &mut self,
        file: &Artifact,
        issues: &mut Vec<Diagnostic>,
        repair: Option<(&str, &[String])>,
    ) -> Result<StoreAttempt> {
        let root = self.declaring;
        let options = self.options;
        let archive = self.archive;
        let run = self.report.run_id;
        let path = &file.path;
        let subject = Some(file.relative_path.as_str());
        notify_phase(options, "store_census_started", Some(root.harness));
        if options.validate_root(&root.root).is_err() {
            issue(issues, "root_changed", subject);
            return Ok(StoreAttempt::Finished);
        }
        let Ok(before) = marks(file, root) else {
            issue(issues, "source_capture_unavailable", subject);
            return Ok(StoreAttempt::Finished);
        };
        let key = format!("devin-census/{}", self.root_id);
        if repair.is_none()
            && let Some(receipt) = cached(archive, &key)?.filter(|r| before.matches_saved(&r.marks))
            && let Some(members) = self.replay_devin(file, &receipt)?
        {
            notify_phase(options, "store_census_finished", Some(root.harness));
            for member in members {
                self.publish_devin_member(member)?;
            }
            return Ok(StoreAttempt::Finished);
        }

        let input = match Store::open(path, &root.root, &options.cancel) {
            Ok(input) => input,
            Err(_) => {
                check_cancel(options)?;
                issue(issues, "source_capture_unavailable", subject);
                return Ok(StoreAttempt::Finished);
            }
        };
        match input.header_reason() {
            Ok(None) => {}
            Ok(Some(reason)) => {
                issues.push(unsupported(reason, &file.relative_path));
                return Ok(StoreAttempt::Finished);
            }
            Err(_) => {
                issue(issues, "source_capture_unavailable", subject);
                return Ok(StoreAttempt::Finished);
            }
        }
        let mut members = Vec::new();
        let mut witness_changed = false;
        notify_phase(options, "store_opened", Some(root.harness));
        let read = input.read(
            &options.cancel,
            || notify_phase(options, "store_transaction_started", Some(root.harness)),
            |db, deadline| {
                witness_changed = !input.still_current();
                if witness_changed || options.validate_root(&root.root).is_err() {
                    return Ok(Ok(false));
                }
                Ok(self.stage_devin_members(file, db, deadline, repair, &mut members, issues))
            },
        );
        let (census, current) = input.finish(|| -> Result<_> {
            notify_phase(options, "store_transaction_released", Some(root.harness));
            notify_phase(options, "store_census_finished", Some(root.harness));
            check_cancel(options)?;
            let census_complete = match read {
                Ok(Ok(valid)) => valid,
                Ok(Err(CaptureFailure::Destination(e))) => return Err(e),
                Err(_) | Ok(Err(CaptureFailure::Source(_))) => {
                    issue(issues, "source_capture_unavailable", subject);
                    false
                }
            };
            // Determine absence from the pinned census, then validate the grant and
            // inode before admitting any sightings, missing members or sealed revisions.
            let complete = repair.is_none()
                && census_complete
                && members.iter().all(|member| member.raw.is_some());
            let absent = if complete { self.missing_devin_members(&members)? } else { Vec::new() };
            Ok((census_complete, complete, absent))
        });
        let (census_complete, mut complete, absent) = census?;
        check_cancel(options)?;
        if options.validate_root(&root.root).is_err() {
            issue(issues, "root_changed", subject);
            return Ok(StoreAttempt::Finished);
        }
        if witness_changed || !current {
            let mut kept = census_complete && !members.is_empty();
            for member in &members {
                check_cancel(options)?;
                if !archive.latest_revision(&member.id)?.is_some_and(|r| r.bytes_retained) {
                    kept = false;
                    break;
                }
            }
            issues.clear();
            return Ok(StoreAttempt::Changing { earlier_copy_kept: kept });
        }
        if repair.is_some() && members.is_empty() {
            issue(issues, "source_capture_unavailable", subject);
        }
        for id in absent {
            check_cancel(options)?;
            archive.observe_source(run, &id, false)?;
        }
        let mut stamps = Vec::with_capacity(members.len());
        for MemberCapture { artifact, id, raw } in members {
            check_cancel(options)?;
            archive.register_observation(&id, root, &artifact, Some(run))?;
            let Some(staged) = raw else {
                archive.set_coverage(&id, false)?;
                archive.file_problem(run, &id, "unavailable")?;
                let mut member_issues = Vec::new();
                issue(
                    &mut member_issues,
                    "source_capture_unavailable",
                    Some(&artifact.relative_path),
                );
                self.record_issues(Some(&artifact.relative_path), member_issues)?;
                continue;
            };
            let digest = staged.digest().to_owned();
            let raw = match staged.verify(options, run) {
                Ok(captured) => captured,
                Err(Error::DamagedManifest { chunks, .. }) => {
                    complete = false;
                    let result = self.with_file_issues(&artifact.relative_path, |root| {
                        raw::reject(
                            archive,
                            root.report,
                            &id,
                            &artifact,
                            chunks,
                            repair.is_some(),
                            false,
                        )
                    })?;
                    if let raw::Raw::Repair(chunks) = result {
                        let task = self.retries.queue(id, root, &artifact);
                        task.kind = retry::RetryKind::DevinMember;
                        task.chunks = chunks;
                    }
                    continue;
                }
                Err(error) => return Err(error),
            };
            stamps.push((id.clone(), raw.revision_id, digest));
            self.publish_devin_member(MemberCapture { artifact, id, raw })?;
        }
        // A commit to the WAL during a valid census only invalidates the idle shortcut.
        if complete
            && let Ok(after) = marks(file, root)
            && before.matches_after_read(&after)
        {
            let public_id = archive.store.read(Db::AgentHistoryEvidence, move |s| {
                s.query_one("SELECT public_id FROM ah_backup_runs WHERE id=?1", [run], |r| {
                    Ok(r.get::<String>(0)?)
                })
            })?;
            remember(
                archive,
                key,
                &Census { marks: after, run: public_id, members_digest: census_digest(stamps) },
            )?;
        }
        Ok(StoreAttempt::Finished)
    }
}
