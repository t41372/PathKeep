//! Responsibilities: preserve physical source identity while discovery improves its role.
//! Not responsible for: path discovery, source reads or deciding which adapters are enabled.
use super::{Archive, SourceInfo};
use crate::{
    Error, Result,
    model::{Artifact, ArtifactKind, SourceRoot},
};
use vault_store::{Db, OptionalRow, Priority, params};

/// Effective sighting of source alias s. Seek the selected source before reading
/// its root clock; the compatibility view can materialize every source.
macro_rules! effective_last_seen {
    () => { "CASE WHEN s.awaiting_local_sighting=0 AND s.missing_since IS NULL AND s.last_seen_at IS NOT NULL
         THEN max(s.last_seen_at,coalesce((SELECT listed_at FROM ah_root_state t
              WHERE t.harness=s.harness AND t.root=s.root),s.last_seen_at))
         ELSE s.last_seen_at END" };
}
pub(crate) use effective_last_seen;

pub(crate) fn descriptor(
    source_id: &str,
    source: &SourceRoot,
    artifact: &Artifact,
) -> Result<SourceInfo> {
    if source_id.is_empty() || source_id.len() > 256 {
        return Err(Error::InvalidInput("source identity must be 1..=256 bytes".into()));
    }
    let root = source
        .root
        .to_str()
        .ok_or_else(|| Error::InvalidInput("source root must be UTF-8".into()))?
        .to_owned();
    Ok(SourceInfo {
        id: source_id.into(),
        harness: source.harness.to_string(),
        root,
        relative_path: artifact.relative_path.clone(),
        kind: kind_name(artifact.kind).into(),
        retention: crate::adapters::adapter(source.harness).retention(artifact).into(),
        last_seen_at: None,
        missing_since: None,
        latest_revision_id: None,
        observed_at: chrono::Utc::now().timestamp_millis(),
    })
}

/// Capture uses this snapshot until the raw commit compares its expected head.
pub(crate) struct Admission {
    pub source: SourceInfo,
    pub previous: Option<super::RevisionInfo>,
    pub facts: Option<String>,
    pub has_membership: bool,
}

enum AdmissionResult {
    Recorded(Box<Admission>, bool),
    Collision,
    CheckSalvagedIdentity,
    FencePromotion,
}

impl Archive {
    /// Registers discovery facts even when the source bytes are unchanged. References
    /// can introduce a file as metadata before its adapter recognizes a transcript.
    /// Role promotion never changes the source key or downgrades an established role.
    pub fn register_source(
        &self,
        source_id: &str,
        source: &SourceRoot,
        artifact: &Artifact,
    ) -> Result<()> {
        self.register_observation(source_id, source, artifact, None).map(drop)
    }

    /// Reserve the foreign-key owner for unpublished chunks without changing a live
    /// source or taking the publication gate. Normal admission follows the source read.
    pub(crate) fn reserve_staging_source(
        &self,
        id: &str,
        root: &SourceRoot,
        artifact: &Artifact,
    ) -> Result<bool> {
        let s = descriptor(id, root, artifact)?;
        let inserted = self
            .store
            .write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| reserve_private(tx, &s))?;
        Ok(inserted != 0)
    }

    pub(crate) fn register_observation(
        &self,
        source_id: &str,
        source: &SourceRoot,
        artifact: &Artifact,
        run: Option<i64>,
    ) -> Result<Admission> {
        let desired = descriptor(source_id, source, artifact)?;
        let _publication = self
            .publication_gate
            .lock()
            .map_err(|_| Error::Integrity("archive publication lock was poisoned".into()))?;
        let mut salvaged = false;
        let mut fenced = false;
        loop {
            let descriptor = desired.clone();
            let files = self.run_files.clone();
            let result =
                self.store.write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
                    admit(
                        tx,
                        descriptor,
                        run,
                        false,
                        salvaged,
                        fenced,
                        &files,
                        &mut super::capture_facts::FileTotals::Immediate,
                    )
                })?;
            match result {
                AdmissionResult::Recorded(admission, reappeared) => {
                    if reappeared {
                        self.refresh_presence_locked(source_id.to_owned())?;
                    }
                    return Ok(*admission);
                }
                AdmissionResult::Collision => {
                    return Err(Error::Integrity(
                        "source identity was reused for a different source".into(),
                    ));
                }
                AdmissionResult::CheckSalvagedIdentity => {
                    if crate::capture::source_identity(source, artifact)? != source_id {
                        return Err(Error::Integrity("salvaged source identity mismatch".into()));
                    }
                    salvaged = true;
                }
                AdmissionResult::FencePromotion => {
                    self.set_coverage_locked(source_id, false)?;
                    fenced = true;
                }
            }
        }
    }

    /// Discovery emits the main transcripts before the audit. Only a saved main
    /// in this task can take over publication from the audit fallback.
    pub(crate) fn cowork_audit_role(
        &self,
        root: &SourceRoot,
        artifact: &Artifact,
        run: i64,
    ) -> Result<Option<ArtifactKind>> {
        if root.harness != crate::Harness::ClaudeCode || artifact.kind != ArtifactKind::Metadata {
            return Ok(None);
        }
        let root = root
            .root
            .to_str()
            .ok_or_else(|| Error::InvalidInput("source root must be UTF-8".into()))?;
        let Some(body) = cowork_body(root, &artifact.relative_path) else { return Ok(None) };
        let (root, body) = (root.to_owned(), body.to_owned());
        let files = self.run_files.clone();
        let main = self.store.read(Db::AgentHistoryEvidence, move |tx| {
            saved_main(tx, &root, &body, run, Some(&files))
        })?;
        Ok(Some(if main { ArtifactKind::Metadata } else { ArtifactKind::Transcript }))
    }

    pub(crate) fn retired_fallback(&self, source: &SourceInfo) -> Result<bool> {
        if !source.relative_path.ends_with("/audit.jsonl") {
            return Ok(false);
        }
        let source = source.clone();
        Ok(self.store.read(Db::AgentHistoryEvidence, move |tx| retired_audit(tx, &source, true))?)
    }

    /// Loads provenance for exact source association; native session IDs are not used here.
    pub fn source(&self, source_id: &str) -> Result<SourceInfo> {
        let id = source_id.to_owned();
        self.store
            .read(Db::AgentHistoryEvidence, move |tx| read_source(tx, &id, true))?
            .ok_or_else(|| Error::NotFound("source".into()))
    }

    /// Allows export policy to reject destinations inside source roots.
    pub fn source_roots(&self) -> Result<Vec<std::path::PathBuf>> {
        Ok(self.store.read(Db::AgentHistoryEvidence, |tx| {
            tx.query("SELECT DISTINCT root FROM ah_sources WHERE root<>'' ORDER BY root", (), |r| {
                Ok(std::path::PathBuf::from(r.get::<String>(0)?))
            })
        })?)
    }
}

pub(super) fn admit_batch(
    tx: &vault_store::Session<'_>,
    source: SourceInfo,
    run: i64,
    new_reservation: bool,
    files: &std::sync::Mutex<super::run_files::RunFiles>,
    totals: &mut super::capture_facts::FileTotals,
) -> vault_store::Result<Admission> {
    match admit(tx, source, Some(run), new_reservation, false, false, files, totals)? {
        AdmissionResult::Recorded(owner, false) => Ok(*owner),
        _ => Err(super::revisions::integrity("source changed during first capture")),
    }
}

fn admit(
    tx: &vault_store::Session<'_>,
    mut desired: SourceInfo,
    run: Option<i64>,
    new_reservation: bool,
    salvaged: bool,
    fenced: bool,
    files: &std::sync::Mutex<super::run_files::RunFiles>,
    totals: &mut super::capture_facts::FileTotals,
) -> vault_store::Result<AdmissionResult> {
    // Only the transaction that inserted this private owner supplies the proof.
    // A sighting, promotion or changed descriptor falls back to ordinary admission.
    let claimed = new_reservation
        && tx.execute(
            "UPDATE ah_sources SET last_seen_at=?7 WHERE id=?1 AND harness=?2 AND root=?3
         AND relative_path=?4 AND kind=?5 AND retention=?6 AND latest_revision_id IS NULL
         AND last_seen_at IS NULL AND missing_since IS NULL AND awaiting_local_sighting=0",
            params![
                desired.id.as_str(),
                desired.harness.as_str(),
                desired.root.as_str(),
                desired.relative_path.as_str(),
                desired.kind.as_str(),
                desired.retention.as_str(),
                desired.observed_at
            ],
        )? == 1;
    let created = claimed || tx.execute(
        "INSERT INTO ah_sources(id,harness,root,relative_path,kind,observed_at,retention,last_seen_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO NOTHING",
        params![desired.id.as_str(), desired.harness.as_str(), desired.root.as_str(), desired.relative_path.as_str(), desired.kind.as_str(),
            desired.observed_at, desired.retention.as_str(), run.map(|_| desired.observed_at)]
    )? == 1;
    if !created {
        let known = read_source(tx, &desired.id, false)?
            .ok_or_else(|| super::revisions::integrity("source disappeared during admission"))?;
        let missing =
            known.root.is_empty() && known.harness.is_empty() && known.relative_path.is_empty();
        if missing && !salvaged {
            return Ok(AdmissionResult::CheckSalvagedIdentity);
        }
        if !missing
            && (known.root != desired.root
                || known.harness != desired.harness
                || known.relative_path != desired.relative_path)
        {
            return Ok(AdmissionResult::Collision);
        }
        if !fenced
            && desired.kind == "transcript"
            && known.kind != "transcript"
            && known.latest_revision_id.is_some()
        {
            return Ok(AdmissionResult::FencePromotion);
        }
        if kind_rank(&known.kind) >= kind_rank(&desired.kind) {
            if known.latest_revision_id.is_some() {
                desired.retention.clone_from(&known.retention);
            }
            desired.kind.clone_from(&known.kind);
        }
        desired.latest_revision_id = known.latest_revision_id;
        if missing || known.kind != desired.kind || known.retention != desired.retention {
            tx.execute("UPDATE ah_sources SET kind=?2,retention=?3,harness=?4,root=?5,relative_path=?6 WHERE id=?1",
                params![desired.id.as_str(), desired.kind.as_str(),desired.retention.as_str(),desired.harness.as_str(),desired.root.as_str(),desired.relative_path.as_str()])?;
        }
    }
    let changed = if let Some(run) = run {
        let mut files = files.lock().expect("run files");
        let file = files.file(run, &desired.id);
        let changed = if created {
            file.seen = true;
            super::observations::record_sighting(tx, run, &desired.id, true, desired.observed_at)?;
            false
        } else {
            super::observations::observation(tx, run, &desired.id, true, desired.observed_at, file)?
        };
        super::capture_facts::visit_file(tx, run, &desired.id, file, totals)?;
        files.sighting(&desired.harness, &desired.root, &desired.id, desired.observed_at);
        changed
    } else {
        false
    };
    if created {
        return Ok(AdmissionResult::Recorded(
            Box::new(Admission {
                source: desired,
                previous: None,
                has_membership: false,
                facts: None,
            }),
            changed,
        ));
    }
    let previous = desired
        .latest_revision_id
        .map(|id| {
            tx.query_one(
                "SELECT id,source_id,digest,byte_len,captured_at,capture_format,bytes_retained
         FROM ah_revisions WHERE id=?1 AND state='complete'",
                [id],
                super::revisions::map_revision,
            )
        })
        .transpose()?;
    let facts = tx
        .query_one(
            "SELECT facts FROM ah_file_facts WHERE source_id=?1 AND revision_id=?2",
            params![desired.id.as_str(), desired.latest_revision_id],
            |r| Ok(r.get::<String>(0)?),
        )
        .optional()?;
    let has_membership = tx.query_one(
        "SELECT EXISTS(SELECT 1 FROM ah_source_conversations WHERE source_id=?1)",
        [desired.id.as_str()],
        |r| Ok(r.get::<i64>(0)? != 0),
    )?;
    Ok(AdmissionResult::Recorded(
        Box::new(Admission { source: desired, previous, has_membership, facts }),
        changed,
    ))
}

pub(super) fn read_source(
    tx: &vault_store::Session<'_>,
    id: &str,
    root_sightings: bool,
) -> vault_store::Result<Option<SourceInfo>> {
    // Older evidence predates the root clock. Prepare its lookup without referencing
    // the newer columns. Both layouts seek the physical source by primary key.
    let clock = if root_sightings { effective_last_seen!() } else { "s.last_seen_at" };
    tx.query_one(
        &format!(
            "SELECT id, harness, root, relative_path, kind, latest_revision_id, observed_at,
            retention, {clock}, missing_since FROM ah_sources s WHERE s.id=?1"
        ),
        [id],
        |row| {
            Ok(SourceInfo {
                id: row.get(0)?,
                harness: row.get(1)?,
                root: row.get(2)?,
                relative_path: row.get(3)?,
                kind: row.get(4)?,
                latest_revision_id: row.get(5)?,
                observed_at: row.get(6)?,
                retention: row.get(7)?,
                last_seen_at: row.get(8)?,
                missing_since: row.get(9)?,
            })
        },
    )
    .optional()
}

pub(crate) fn kind_name(kind: ArtifactKind) -> &'static str {
    match kind {
        ArtifactKind::Attachment => "attachment",
        ArtifactKind::Metadata => "metadata",
        ArtifactKind::Sqlite => "sqlite",
        ArtifactKind::Transcript => "transcript",
    }
}

fn kind_rank(kind: &str) -> u8 {
    match kind {
        "attachment" => 0,
        "metadata" => 1,
        "sqlite" => 2,
        "transcript" => 3,
        _ => 0,
    }
}

/// Discovery accepts the tool root or local-agent-mode-sessions itself as a grant.
fn cowork_body<'a>(root: &str, path: &'a str) -> Option<&'a str> {
    let body = path.strip_suffix("/audit.jsonl")?;
    let task = if let Some(task) = body.strip_prefix("local-agent-mode-sessions/") {
        task
    } else if root.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next()
        == Some("local-agent-mode-sessions")
    {
        body
    } else {
        return None;
    };
    let (_, task) = task.split_once('/')?;
    let (_, session) = task.split_once('/')?;
    (session.starts_with("local_") && !session.contains('/')).then_some(body)
}

/// Older archives kept the highest observed kind. Reconstruct the role at the
/// last successful audit capture. A later failed run cannot change that decision.
pub(crate) fn retired_audit(
    tx: &vault_store::Session<'_>,
    source: &SourceInfo,
    has_recorded_role: bool,
) -> vault_store::Result<bool> {
    if source.harness != "claude-code" {
        return Ok(false);
    }
    let Some(body) = cowork_body(&source.root, &source.relative_path) else { return Ok(false) };
    if has_recorded_role
        && let Some(role) = tx.query_one(
            "SELECT audit_retired FROM ah_sources WHERE id=?1",
            [source.id.as_str()],
            |r| Ok(r.get::<Option<i64>>(0)?),
        )?
    {
        return Ok(role != 0);
    }
    let run = tx
        .query_one(
            "SELECT o.run_id FROM ah_source_observations o
         JOIN ah_run_files f ON f.run_id=o.run_id AND f.source_id=o.source_id
         WHERE o.source_id=?1 AND o.seen=1 AND f.revision_id IS NOT NULL
         ORDER BY o.run_id DESC LIMIT 1",
            [source.id.as_str()],
            |r| Ok(r.get::<i64>(0)?),
        )
        .optional()?;
    match run {
        Some(run) => saved_main(tx, &source.root, body, run, None),
        None => Ok(false),
    }
}

fn saved_main(
    tx: &vault_store::Session<'_>,
    root: &str,
    body: &str,
    run: i64,
    current: Option<&std::sync::Mutex<super::run_files::RunFiles>>,
) -> vault_store::Result<bool> {
    let prefix = format!("{body}/.claude/projects/");
    let mut retired = false;
    let seen = if current.is_some() {
        "AND s.latest_revision_id IS NOT NULL"
    } else {
        "AND EXISTS(SELECT 1 FROM ah_source_observations o
        WHERE o.source_id=s.id AND o.seen=1 AND o.run_id=?4)
        AND EXISTS(SELECT 1 FROM ah_source_observations prior
            JOIN ah_run_files f ON f.run_id=prior.run_id AND f.source_id=prior.source_id
            JOIN ah_revisions r ON r.id=f.revision_id AND r.source_id=s.id AND r.state='complete'
            WHERE prior.source_id=s.id AND prior.run_id<=?4)"
    };
    tx.for_each(
        &format!(
            "SELECT s.relative_path,s.id FROM ah_sources s
        WHERE s.harness='claude-code' AND s.root=?1 AND s.relative_path>=?2 AND s.relative_path<?3
        AND s.kind='transcript' AND ?4 IS NOT NULL {seen}"
        ),
        params![root, prefix.clone(), format!("{prefix}\u{10ffff}"), run],
        |r| {
            let id = r.get::<String>(1)?;
            if current.is_some_and(|files| !files.lock().expect("run files").seen(run, &id)) {
                return Ok(());
            }
            let path = r.get::<String>(0)?;
            if let Some((_, name)) = path.strip_prefix(&prefix).and_then(|p| p.split_once('/')) {
                retired |= !name.contains('/')
                    && !name.starts_with("agent-")
                    && name.ends_with(".jsonl")
                    && crate::adapters::adapter(crate::Harness::ClaudeCode)
                        .publishes_transcript(&path);
            }
            Ok(())
        },
    )?;
    Ok(retired)
}

pub(super) fn reserve_private(
    tx: &vault_store::Session<'_>,
    s: &SourceInfo,
) -> vault_store::Result<u64> {
    tx.execute(
        "INSERT INTO ah_sources(id,harness,root,relative_path,kind,observed_at,retention)
             VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO NOTHING",
        params![
            s.id.as_str(),
            s.harness.as_str(),
            s.root.as_str(),
            s.relative_path.as_str(),
            s.kind.as_str(),
            s.observed_at,
            s.retention.as_str()
        ],
    )
}

#[cfg(test)]
mod plan_tests {
    use super::*;

    #[test]
    fn salvage_reads_observed_source_by_primary_key() {
        let temp = tempfile::tempdir().unwrap();
        let archive = crate::Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
        let db = Db::AgentHistoryEvidence;
        archive.store.write(db, Priority::Interactive, |s| {
            s.execute("INSERT INTO ah_root_state(harness,root,state,run_id,listed_at) VALUES('pi','fixture','available',1,90)", ())?;
            s.execute("INSERT INTO ah_sources(id,harness,root,relative_path,kind,retention,last_seen_at,observed_at) VALUES('sid','pi','fixture','a','transcript','appended',10,10)", ())?;
            Ok(())
        }).unwrap();
        archive.store.capture_query_plans(db, true).unwrap();
        let observed = archive.store.read(db, |s| read_source(s, "sid", true)).unwrap().unwrap();
        assert_eq!(observed.last_seen_at, Some(90));
        let plans = archive.store.take_query_plans(Db::AgentHistoryEvidence).unwrap();
        let p = plans.iter().find(|p| p.sql.contains("relative_path")).unwrap();
        assert!(p.steps.iter().any(|s| s.contains("SEARCH s ") && s.contains("id=?")), "{p:?}");
        assert!(
            !p.steps
                .iter()
                .any(|s| s.contains("CO-ROUTINE ah_observed_sources") || s.starts_with("SCAN s")),
            "{p:?}"
        );
    }
}
