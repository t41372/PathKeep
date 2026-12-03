//! Responsibilities: retain immutable raw revisions and atomically publish validated captures.
//! Not responsible for: reading live sources, parsing their contents or presenting revisions.
use super::{Archive, RawReader};
use crate::{
    Error, Result,
    model::{Artifact, SourceRoot},
};
use serde::Serialize;
use std::io;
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
        self.verify_and_commit(info, proof, complete, attempt, None)
    }

    pub(crate) fn verify_and_commit(
        &self,
        info: RevisionInfo,
        proof: Option<crate::adapters::state::StateFormat>,
        complete: bool,
        attempt: Option<(i64, &vault_store::CancelToken)>,
        verified: Option<&mut Vec<u8>>,
    ) -> Result<RevisionOutcome> {
        self.commit_admitted(
            None,
            NativeEvidence::default(),
            info,
            proof,
            complete,
            attempt,
            verified,
        )
    }

    pub(crate) fn commit_admitted(
        &self,
        admission: Option<&super::Admission>,
        evidence: NativeEvidence,
        info: RevisionInfo,
        proof: Option<crate::adapters::state::StateFormat>,
        complete: bool,
        attempt: Option<(i64, &vault_store::CancelToken)>,
        mut verified: Option<&mut Vec<u8>>,
    ) -> Result<RevisionOutcome> {
        let revision = info.id;
        let byte_len = info.byte_len;
        let mut reader = RawReader::sealing(self, info.clone())?;
        let digest = info.digest;
        let cancel = attempt.map(|(_, token)| token.clone()).unwrap_or_default();
        let run = attempt.map(|(id, _)| id);
        let mut buffer = [0; 64 * 1024];
        loop {
            cancel.check().map_err(|_| Error::Cancelled)?;
            let n = io::Read::read(&mut reader, &mut buffer)?;
            if n == 0 {
                break;
            }
            if let Some(bytes) = verified.as_deref_mut() {
                bytes.extend_from_slice(&buffer[..n]);
            }
        }
        let source_id = info.source_id;
        let format = info.capture_format;
        let (source, previous) = match admission {
            Some(admission) => (admission.source.clone(), admission.previous.clone()),
            None => (self.source(&source_id)?, self.latest_revision(&source_id)?),
        };
        let unchanged = previous
            .as_ref()
            .is_some_and(|previous| previous.digest == digest && previous.capture_format == format);
        let prefix = if source.retention == "appended" {
            match &previous {
                Some(old) if old.byte_len < byte_len => {
                    super::retention::is_prefix(self, old, revision, byte_len, &cancel)?
                }
                _ => false,
            }
        } else {
            false
        };
        let _publication = self
            .publication_gate
            .lock()
            .map_err(|_| Error::Integrity("archive publication lock was poisoned".into()))?;
        let expected = previous.as_ref().map(|r| r.id);
        if source.kind == "transcript" && !unchanged {
            // Hot coverage commits first. A crash before the cold head changes is
            // conservative; the reverse order could falsely claim complete search
            // for bytes no parser has seen. Projection publication shares this lock.
            self.invalidate_source_locked(&source_id, true)?;
        }
        let state_format = proof.filter(|_| complete).map(|p| p.key());
        let reader_source = source_id.clone();
        let now = chrono::Utc::now().timestamp_millis();
        let files = self.run_files.clone();
        let (outcome, expired) = self.store.write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
            let state: String =
                tx.query_one("SELECT state FROM ah_revisions WHERE id=?1", [revision], |row| {
                    Ok(row.get(0)?)
                })?;
            if state != "sealing" {
                return Err(integrity("revision changed while its manifest was being verified"));
            }
            let previous: Option<i64> = tx.query_one(
                "
                SELECT latest_revision_id FROM ah_sources WHERE id=?1",
                [source_id.as_str()],
                |row| Ok(row.get(0)?),
            )?;
            if previous != expected {
                return Ok(None);
            }
            // A changed proven snapshot needs its own verified manifest, even on a
            // return to legacy bytes. The legacy revision must keep its NULL proof.
            let existing: Option<i64> = tx
                .query_one(
                    "
                SELECT id FROM ah_revisions WHERE source_id=?1 AND digest=?2 AND capture_format=?3
                AND state='complete' AND bytes_retained=1
                AND (id=?4 OR (?5 IS NULL AND state_format IS NULL)) ORDER BY id LIMIT 1",
                    params![source_id.clone(), digest.clone(), format, previous, state_format],
                    |row| Ok(row.get(0)?),
                )
                .optional()?;
            let selected = existing.unwrap_or(revision);
            if existing.is_some() {
                tx.execute("UPDATE ah_revisions SET state='duplicate' WHERE id=?1", [revision])?;
            } else {
                tx.execute(
                    "
                    UPDATE ah_revisions SET state='complete', digest=?1, byte_len=?2, state_format=?4 WHERE id=?3",
                    params![digest, byte_len as i64, revision, state_format],
                )?;
            }
            tx.execute(
                "UPDATE ah_sources SET latest_revision_id=?1, observed_at=?2,
                    retention=CASE WHEN kind IN ('metadata','sqlite') THEN
                        CASE WHEN (SELECT state_format FROM ah_revisions WHERE id=?1) IS NULL
                            THEN 'document' ELSE 'state' END ELSE retention END WHERE id=?3",
                params![selected, now, source_id.clone()],
            )?;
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
            // Only this newly sealed manifest was read through EOF above. Reusing an
            // existing revision never promotes its proof or expires another manifest.
            let expired = if existing.is_none() && state_format.is_some() {
                super::retention::retain_latest_state(tx, &source_id, selected)?
            } else {
                Vec::new()
            };
            if selected==revision && let Some(report)=evidence.report {
                report.write(tx,revision)?;
            }
            super::capture_facts::remember_facts(tx, &source_id, selected, evidence.facts.as_deref())?;
            if let Some(run) = run {
                super::capture_facts::file_commit(
                    tx,
                    run,
                    &source_id,
                    selected,
                    byte_len,
                    previous == Some(selected),
                    files.lock().expect("run files").file(run,&source_id),
                )?;
            }
            Ok(Some((RevisionOutcome { revision_id: selected, unchanged: previous == Some(selected) }, expired)))
        })?.ok_or_else(|| Error::SourceChanged("source head changed while its prefix was being verified".into()))?;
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
                return Ok(());
            }
        }
    }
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
        "UPDATE ah_revisions SET state='sealing'
         WHERE id=?1 AND state='staged' AND staged_byte_len=?2",
        params![revision, byte_len as i64],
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
