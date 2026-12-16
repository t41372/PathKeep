//! Responsibilities: retain immutable raw revisions and atomically publish validated captures.
//! Not responsible for: reading live sources, parsing their contents or presenting revisions.
use super::{Archive, VerifiedRevision};
use crate::{
    Error, Result,
    model::{Artifact, SourceRoot},
};
use serde::Serialize;
use vault_store::{Db, OptionalRow, Priority, params};

/// A complete retained revision. IDs are serialized as strings for JavaScript safety.
#[derive(Clone, Debug, Serialize)]
pub struct RevisionInfo {
    #[serde(serialize_with = "serialize_id")]
    pub id: i64,
    pub source_id: String,
    pub digest: String,
    pub byte_len: u64,
    pub captured_at: i64,
    pub capture_format: String,
    pub bytes_retained: bool,
}

fn serialize_id<S: serde::Serializer>(
    value: &i64,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    serializer.serialize_str(&value.to_string())
}

fn serialize_optional_id<S: serde::Serializer>(
    value: &Option<i64>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    match value {
        Some(value) => serializer.serialize_some(&value.to_string()),
        None => serializer.serialize_none(),
    }
}

/// Source identity is independent of native session IDs, which can repeat across roots.
#[derive(Clone, Debug, Serialize)]
pub struct SourceInfo {
    pub id: String,
    pub harness: String,
    pub root: String,
    pub relative_path: String,
    pub kind: String,
    pub retention: String,
    pub last_seen_at: Option<i64>,
    pub missing_since: Option<i64>,
    #[serde(serialize_with = "serialize_optional_id")]
    pub latest_revision_id: Option<i64>,
    pub observed_at: i64,
}

/// A duplicate capture can reuse bytes while still changing a source's observed head.
#[derive(Clone, Debug, Serialize)]
pub struct RevisionOutcome {
    #[serde(serialize_with = "serialize_id")]
    pub revision_id: i64,
    pub unchanged: bool,
}

/// Optional evidence established by the same native read as the sealed revision.
#[derive(Default)]
pub(crate) struct NativeEvidence {
    pub prefix: Option<(i64, String)>,
    pub report: Option<super::EncodedReport>,
    pub facts: Option<String>,
}

impl Archive {
    /// Reserves an unpublished revision. Only `finish_revision` may make it readable.
    pub fn begin_revision(
        &self,
        source_id: &str,
        source: &SourceRoot,
        artifact: &Artifact,
    ) -> Result<i64> {
        self.begin_revision_with_format(source_id, source, artifact, "native")
    }

    /// Records whether evidence is exact native bytes or a documented logical snapshot.
    pub fn begin_revision_with_format(
        &self,
        source_id: &str,
        source: &SourceRoot,
        artifact: &Artifact,
        capture_format: &str,
    ) -> Result<i64> {
        if source_id.is_empty()
            || source_id.len() > 256
            || !["native", "pathkeep-sqlite-evidence-v2"].contains(&capture_format)
        {
            return Err(Error::InvalidInput("invalid source identity or capture format".into()));
        }
        self.register_source(source_id, source, artifact)?;
        let id = source_id.to_owned();
        let format = capture_format.to_owned();
        let codec = if capture_format == "native" {
            super::SliceCodec::for_path(&artifact.relative_path)
        } else {
            super::SliceCodec::Zstd
        };
        Ok(self.store.write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
            allocate(tx, &id, &format, codec)
        })?)
    }

    /// Freezes and verifies the complete manifest before publishing it. A caller-supplied
    /// digest is checked against stored bytes, not trusted as proof of a complete write.
    /// Low-level publishers supply no state-format proof and keep earlier bytes.
    pub fn finish_revision(
        &self,
        revision: i64,
        digest: &str,
        byte_len: u64,
    ) -> Result<RevisionOutcome> {
        self.commit_revision(revision, digest, byte_len, None, true, None)
    }

    pub(crate) fn commit_revision(
        &self,
        revision: i64,
        digest: &str,
        byte_len: u64,
        proof: Option<crate::adapters::state::StateFormat>,
        complete: bool,
        attempt: Option<(i64, &vault_store::CancelToken)>,
    ) -> Result<RevisionOutcome> {
        if byte_len > i64::MAX as u64
            || digest.len() != 64
            || !digest.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(Error::InvalidInput("invalid revision size or SHA-256 digest".into()));
        }
        let digest = digest.to_ascii_lowercase();
        let info = self.store.write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
            seal(tx, revision, digest, byte_len)
        })?;
        self.commit_admitted(None, NativeEvidence::default(), info, proof, complete, attempt)
    }

    /// Ordered capture and low-level producers publish only a committed, read-back manifest.
    pub(crate) fn commit_admitted(
        &self,
        admission: Option<&super::Admission>,
        evidence: NativeEvidence,
        info: RevisionInfo,
        proof: Option<crate::adapters::state::StateFormat>,
        complete: bool,
        attempt: Option<(i64, &vault_store::CancelToken)>,
    ) -> Result<RevisionOutcome> {
        let revision = info.id;
        let result = self.verify_and_publish(admission, evidence, info, proof, complete, attempt);
        if result.is_err() {
            let _ = self.abandon_revision(revision);
        }
        result
    }

    fn verify_and_publish(
        &self,
        admission: Option<&super::Admission>,
        evidence: NativeEvidence,
        info: RevisionInfo,
        proof: Option<crate::adapters::state::StateFormat>,
        complete: bool,
        attempt: Option<(i64, &vault_store::CancelToken)>,
    ) -> Result<RevisionOutcome> {
        let revision = info.id;
        let byte_len = info.byte_len;
        let cancel = attempt.map(|(_, token)| token.clone()).unwrap_or_default();
        let run = attempt.map(|(id, _)| id);
        let verified = self.verify_seal(info.clone(), &cancel)?;
        let source_id = &info.source_id;
        let (source, previous) = match admission {
            Some(admission) => (admission.source.clone(), admission.previous.clone()),
            None => (self.source(source_id)?, self.latest_revision(source_id)?),
        };
        let prefix = match prefix_check(&source.retention, previous.as_ref(), &info, &evidence) {
            Prefix::Witness(old, matches) => {
                let expected = old.clone();
                self.store
                    .read(Db::AgentHistoryEvidence, move |tx| require_manifest(tx, &expected))?;
                matches
            }
            Prefix::Compare(old) => {
                super::retention::is_prefix(self, old, revision, byte_len, &cancel)?
            }
            Prefix::None => false,
        };
        let expected = previous.as_ref().map(|r| r.id);
        let state_format = proof.filter(|_| complete).map(|p| p.key());
        let candidate = info.clone();
        let duplicate = self.store.read(Db::AgentHistoryEvidence, move |tx| {
            matching_head(tx, &candidate, expected, state_format)
        })?;
        let verified_duplicate = if let Some(id) = duplicate {
            let _one = self.readback_gate.lock().expect("archive verifier");
            let mut reader = super::RawReader::new(self, RevisionInfo { id, ..info.clone() });
            reader.verifies_duplicate(&cancel)?.then_some(id)
        } else {
            None
        };
        let _publication = self
            .publication_gate
            .lock()
            .map_err(|_| Error::Integrity("archive publication lock was poisoned".into()))?;
        cancel.check().map_err(|_| Error::Cancelled)?;
        // Public selections and retention changes share this gate. A different
        // winner has no duplicate proof; the new manifest already has one.
        let duplicate = if let Some(id) = verified_duplicate {
            let candidate = info.clone();
            self.store.read(Db::AgentHistoryEvidence, move |tx| {
                Ok(matching_head(tx, &candidate, expected, state_format)?
                    .filter(|found| *found == id))
            })?
        } else {
            None
        };
        if duplicate.is_none() || duplicate != expected {
            // Hot coverage commits first. A crash before the cold head changes is
            // conservative; the reverse order could falsely claim complete search
            // for bytes no parser has seen. Projection publication shares this lock.
            self.invalidate_source_locked(source_id, source.kind == "transcript")?;
        }
        let reader_source = source_id.clone();
        let files = self.run_files.clone();
        let (outcome, expired) = self
            .store
            .write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
                let mut totals = super::capture_facts::FileTotals::Immediate;
                install_verified(
                    tx,
                    &verified,
                    &evidence,
                    HeadSelection { previous: expected, duplicate },
                    prefix,
                    state_format,
                    run.map(|id| (id, &mut totals)),
                    &files,
                )
            })?
            .ok_or_else(|| {
                Error::SourceChanged(
                    "source head changed while its prefix was being verified".into(),
                )
            })?;
        let retires_slices = prefix || !expired.is_empty();
        if !expired.is_empty() {
            let changed =
                self.store.write(Db::AgentHistoryReadModel, Priority::Batch, move |tx| {
                    crate::read_model::publication::expire_versions(tx, &reader_source, &expired)
                })?;
            if changed > 0 {
                self.flush_reader_heads()?;
                self.prune_reader_pages(256)?;
            }
        }
        drop(_publication);
        if retires_slices {
            // Limit garbage during large imports. Backup checks the durable queue again at
            // completion so a collection failure cannot undo or misreport this publication.
            let _ = self.reclaim_slices_with_cancel(&cancel);
        }
        Ok(outcome)
    }

    /// Discards only an unfinished attempt; successful evidence cannot be erased by this call.
    pub fn abandon_revision(&self, revision: i64) -> Result<()> {
        self.store.write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
            tx.execute(
                "
                UPDATE ah_revisions SET state='abandoned' WHERE id=?1 AND state IN ('staged',
                'sealing' )",
                [revision],
            )?;
            Ok(())
        })?;
        Ok(())
    }

    /// Retrieves a complete revision without exposing unfinished staging state.
    pub fn revision(&self, revision: i64) -> Result<RevisionInfo> {
        self.store
            .read(Db::AgentHistoryEvidence, move |tx| {
                tx.query_one(
                    "SELECT id, source_id, digest, byte_len, captured_at, capture_format,
                bytes_retained FROM ah_revisions WHERE id=?1 AND state='complete'",
                    [revision],
                    map_revision,
                )
                .optional()
            })?
            .ok_or_else(|| Error::NotFound("complete revision".into()))
    }

    /// Returns the last observed content, including a deliberate return to an older revision.
    pub fn latest_revision(&self, source_id: &str) -> Result<Option<RevisionInfo>> {
        let source_id = source_id.to_owned();
        Ok(self.store.read(Db::AgentHistoryEvidence, move |tx| {
            tx.query_one(
                "
                SELECT r.id, r.source_id, r.digest, r.byte_len, r.captured_at, r.capture_format,
                r.bytes_retained FROM ah_sources s JOIN ah_revisions r ON
                r.id=s.latest_revision_id WHERE s.id=?1 AND r.state='complete'",
                [source_id],
                map_revision,
            )
            .optional()
        })?)
    }

    pub(super) fn recover_unfinished_revisions(&self) -> Result<()> {
        loop {
            let changed = self.store.write(
                Db::AgentHistoryEvidence,
                Priority::Batch,
                abandon_unfinished_batch,
            )?;
            if changed == 0 {
                break;
            }
        }
        loop {
            let done = self.store.write(Db::AgentHistoryEvidence, Priority::Batch, |tx| {
                let abandoned = tx.query(
                    &format!(
                        "SELECT r.id FROM ah_revisions r JOIN ah_sources
                    ON ah_sources.id=r.source_id WHERE r.state='abandoned' AND {} LIMIT 32",
                        super::capture_batch::NEVER_OBSERVED
                    ),
                    (),
                    |r| Ok(r.get::<i64>(0)?),
                )?;
                if abandoned.is_empty() {
                    super::capture_batch::discard_unobserved_sources(tx, None)?;
                    return Ok(true);
                }
                for revision in abandoned {
                    super::retention::retire_manifest(tx, revision)?;
                    tx.execute("DELETE FROM ah_revisions WHERE id=?1", [revision])?;
                }
                Ok(false)
            })?;
            if done {
                return Ok(());
            }
        }
    }
}

/// Verify contiguous manifest coverage without opening the encoded payloads.
pub(super) fn require_manifest(
    tx: &vault_store::Session<'_>,
    old: &RevisionInfo,
) -> vault_store::Result<()> {
    let mut next = 0;
    tx.for_each("SELECT m.byte_offset,m.byte_len FROM ah_revisions r CROSS JOIN ah_revision_chunks m INDEXED BY ah_revision_chunks_offset ON m.revision_id=coalesce(r.manifest_revision_id,r.id)
        CROSS JOIN ah_chunks c ON c.hash=m.chunk_hash WHERE r.id=?1 AND m.byte_offset<?2 ORDER BY m.byte_offset",params![old.id,old.byte_len as i64],|r| {
        let offset:i64=r.get(0)?; let size:i64=r.get(1)?;
        if offset != next || size <= 0 { return Err(integrity("invalid prefix manifest offset")); }
        next=offset.checked_add(size).ok_or_else(||integrity("invalid prefix manifest length"))?;
        Ok(())
    })?;
    if next < old.byte_len as i64 {
        return Err(integrity(&format!(
            "source {} revision {} has an incomplete manifest",
            old.source_id, old.id
        )));
    }
    Ok(())
}

fn matching_head(
    tx: &vault_store::Session<'_>,
    info: &RevisionInfo,
    previous: Option<i64>,
    state_format: Option<&str>,
) -> vault_store::Result<Option<i64>> {
    tx.query_one("SELECT id FROM ah_revisions WHERE source_id=?1 AND digest=?2 AND capture_format=?3
        AND byte_len=?6 AND state='complete' AND bytes_retained=1 AND (id=?4 OR (?5 IS NULL AND state_format IS NULL)) ORDER BY id LIMIT 1",
        params![info.source_id.as_str(),info.digest.as_str(),info.capture_format.as_str(),previous,state_format,info.byte_len as i64],|r|Ok(r.get(0)?)).optional()
}

/// The predecessor and duplicate were inspected before the coverage fence.
pub(super) struct HeadSelection {
    pub previous: Option<i64>,
    pub duplicate: Option<i64>,
}

pub(super) fn install_verified(
    tx: &vault_store::Session<'_>,
    proof: &VerifiedRevision,
    evidence: &NativeEvidence,
    selection: HeadSelection,
    prefix: bool,
    state_format: Option<&'static str>,
    run: Option<(i64, &mut super::capture_facts::FileTotals)>,
    files: &std::sync::Mutex<super::run_files::RunFiles>,
) -> vault_store::Result<Option<(RevisionOutcome, Vec<i64>)>> {
    let info = proof.info();
    let revision = info.id;
    let byte_len = info.byte_len;
    let source_id = &info.source_id;
    let now = chrono::Utc::now().timestamp_millis();
    let previous = tx.query_one(
        "SELECT latest_revision_id FROM ah_sources WHERE id=?1",
        [source_id.as_str()],
        |r| Ok(r.get::<Option<i64>>(0)?),
    )?;
    if previous != selection.previous {
        return Ok(None);
    }
    let existing = selection.duplicate;
    let state = if existing.is_some() { "duplicate" } else { "complete" };
    if tx.execute("UPDATE ah_revisions SET state=?1,state_format=?2 WHERE id=?3 AND source_id=?4 AND digest=?5 AND byte_len=?6 AND state='sealing' AND bytes_retained=1",
        params![state,state_format,revision,source_id.as_str(),info.digest.as_str(),byte_len as i64])? != 1 {
        return Err(integrity("sealed revision changed before completion"));
    }
    let selected = existing.unwrap_or(revision);
    tx.execute(
        "UPDATE ah_sources SET latest_revision_id=?1, observed_at=?2,
                    retention=CASE WHEN kind IN ('metadata','sqlite') THEN
                        CASE WHEN (SELECT state_format FROM ah_revisions WHERE id=?1) IS NULL
                            THEN 'document' ELSE 'state' END ELSE retention END WHERE id=?3",
        params![selected, now, source_id.as_str()],
    )?;
    // A database is exported again at every backup, so an unchanged one is a duplicate each
    // time. Its copy is dropped here: left for the cleanup, which takes four revisions a
    // backup, someone with more unchanged databases than that kept the rest for good.
    if existing.is_some() {
        super::maintenance::discard_unpublished(tx, revision, i64::MAX)?;
    }
    if prefix
        && let Some(previous) = previous
        && previous != selected
    {
        super::retention::share_prefix(tx, previous, selected)?;
        if existing.is_none() {
            tx.execute(
                        "INSERT INTO ah_reference_bindings(parent_revision,reference_key,target_revision,observed_at)
                         SELECT ?2,b.reference_key,b.target_revision,b.observed_at
                         FROM ah_reference_bindings b
                         JOIN (SELECT max(id) AS id FROM ah_reference_bindings
                               WHERE parent_revision=?1 GROUP BY reference_key) latest ON latest.id=b.id
                         WHERE NOT EXISTS (SELECT 1 FROM ah_reference_bindings direct
                               WHERE direct.parent_revision=?2 AND direct.reference_key=b.reference_key)",
                        params![previous,selected],
                    )?;
        }
    }
    // The proof belongs to this manifest. Selecting an existing revision
    // preserves its original proof and retention decisions.
    let expired = if existing.is_none() && state_format.is_some() {
        super::retention::retain_latest_state(tx, source_id, selected)?
    } else {
        Vec::new()
    };
    if selected == revision
        && let Some(report) = &evidence.report
    {
        report.write(tx, revision)?;
    }
    super::capture_facts::remember_facts(tx, source_id, selected, evidence.facts.as_deref())?;
    if let Some((run, totals)) = run {
        super::capture_facts::file_commit(
            tx,
            run,
            source_id,
            selected,
            byte_len,
            previous == Some(selected),
            files.lock().expect("run files").file(run, source_id),
            totals,
        )?;
    }
    Ok(Some((
        RevisionOutcome { revision_id: selected, unchanged: previous == Some(selected) },
        expired,
    )))
}

pub(super) fn allocate(
    tx: &vault_store::Session<'_>,
    source: &str,
    format: &str,
    codec: super::SliceCodec,
) -> vault_store::Result<i64> {
    let sql = "INSERT INTO ah_revisions(source_id,captured_at,state,capture_format,codec)
               VALUES(?1,?2,'staged',?3,?4)";
    let now = chrono::Utc::now().timestamp_millis();
    tx.insert(sql, params![source, now, format, codec.name()])?
        .ok_or_else(|| integrity("missing staged revision identity"))
}

pub(super) fn seal(
    tx: &vault_store::Session<'_>,
    revision: i64,
    digest: String,
    byte_len: u64,
) -> vault_store::Result<RevisionInfo> {
    let updated = tx.execute(
        "UPDATE ah_revisions SET state='sealing',digest=?3,byte_len=?2
         WHERE id=?1 AND state='staged' AND staged_byte_len=?2",
        params![revision, byte_len as i64, digest.as_str()],
    )?;
    if updated != 1 {
        return Err(integrity("revision size or state does not match its staged bytes"));
    }
    tx.query_one(
        "SELECT source_id,captured_at,capture_format FROM ah_revisions WHERE id=?1",
        [revision],
        |r| {
            Ok(RevisionInfo {
                id: revision,
                source_id: r.get(0)?,
                captured_at: r.get(1)?,
                capture_format: r.get(2)?,
                digest: digest.clone(),
                byte_len,
                bytes_retained: true,
            })
        },
    )
}

pub(super) fn abandon_unfinished_batch(tx: &vault_store::Session<'_>) -> vault_store::Result<u64> {
    tx.execute(
        "UPDATE ah_revisions SET state='abandoned' WHERE id IN (SELECT id FROM
                    ah_revisions WHERE state IN ('staged', 'sealing' ) LIMIT 128)",
        (),
    )
}

pub(super) fn map_revision(row: &vault_store::Row) -> vault_store::Result<RevisionInfo> {
    let length: i64 = row.get(3)?;
    if length < 0 {
        return Err(integrity("revision byte length is negative"));
    }
    let digest: String = row.get(2)?;
    let retained: i64 = row.get(6)?;
    if digest.len() != 64
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
        || !(0..=1).contains(&retained)
    {
        return Err(integrity("invalid digest or retention flag on complete revision"));
    }
    Ok(RevisionInfo {
        id: row.get(0)?,
        source_id: row.get(1)?,
        digest,
        byte_len: length as u64,
        captured_at: row.get(4)?,
        capture_format: row.get(5)?,
        bytes_retained: retained == 1,
    })
}

pub(super) fn integrity(message: &str) -> vault_store::Error {
    vault_store::Error::Operation(Box::new(Error::Integrity(message.into())))
}

pub(super) enum Prefix<'a> {
    None,
    Compare(&'a RevisionInfo),
    Witness(&'a RevisionInfo, bool),
}

pub(super) fn prefix_check<'a>(
    retention: &str,
    previous: Option<&'a RevisionInfo>,
    next: &RevisionInfo,
    evidence: &NativeEvidence,
) -> Prefix<'a> {
    let Some(old) = previous.filter(|old| retention == "appended" && old.byte_len < next.byte_len)
    else {
        return Prefix::None;
    };
    match &evidence.prefix {
        Some((id, hash)) if *id == old.id => Prefix::Witness(old, *hash == old.digest),
        _ => Prefix::Compare(old),
    }
}
