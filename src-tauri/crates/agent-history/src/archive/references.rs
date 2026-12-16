//! Responsibilities: retain proven native-reference resolutions for offline reparsing.
//! Not responsible for: trusting a native path, following symlinks or capturing target files.
use super::{Archive, RevisionInfo};
use crate::{Error, Result, model::Reference};
use sha2::{Digest, Sha256};
use vault_store::{Db, OptionalRow, Priority, params};

impl Archive {
    /// Records a resolution only after both artifacts were retained successfully.
    /// Changed attachment targets append observations; prior evidence is never replaced.
    pub fn bind_reference(
        &self,
        parent_revision: i64,
        reference: &Reference,
        target_revision: i64,
    ) -> Result<()> {
        self.revision(parent_revision)?;
        self.revision(target_revision)?;
        let key = reference_key(reference)?;
        self.store.write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
            bind(tx, parent_revision, &key, target_revision)
        })?;
        Ok(())
    }

    /// Resolves from retained provenance without guessing a live filesystem alias.
    /// A missing binding is a coverage gap; a missing bound revision is an error.
    pub fn bound_reference(
        &self,
        parent_revision: i64,
        reference: &Reference,
    ) -> Result<Option<RevisionInfo>> {
        self.revision(parent_revision)?;
        let key = reference_key(reference)?;
        let target = self.store.read(Db::AgentHistoryEvidence, move |tx| {
            tx.query_one(
                "SELECT target_revision FROM ah_reference_bindings WHERE parent_revision=?1 AND
                    reference_key=?2 ORDER BY id DESC LIMIT 1",
                params![parent_revision, key],
                |row| Ok(row.get::<i64>(0)?),
            )
            .optional()
        })?;
        target.map(|revision| self.revision(revision)).transpose()
    }
}

pub(super) fn bind(
    tx: &vault_store::Session<'_>,
    parent: i64,
    key: &str,
    target: i64,
) -> vault_store::Result<()> {
    tx.execute("INSERT INTO ah_reference_bindings(parent_revision,reference_key,target_revision,observed_at)
        SELECT ?1,?2,?3,?4 WHERE (SELECT target_revision FROM ah_reference_bindings WHERE parent_revision=?1
        AND reference_key=?2 ORDER BY id DESC LIMIT 1) IS NOT ?3",
        params![parent,key,target,chrono::Utc::now().timestamp_millis()])?;
    Ok(())
}

pub(crate) fn reference_key(reference: &Reference) -> Result<String> {
    if reference.kind.len() > 256 || reference.target.len() > 64 * 1024 {
        return Err(Error::LimitExceeded(
            "native reference exceeds its 256-byte kind or 64 KiB target limit".into(),
        ));
    }
    // Serde preserves this struct's field order. Include byte/ordinal bounds so
    // two inherited prefixes of one rollout never share an accidental binding.
    // The input limits also bound JSON's worst-case escaping to less than 400 KiB.
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(reference)?)))
}

/// Stage only the occurrence metadata used by reader chips and coverage. An
/// ordinary record without a reference has no write and consumes no batch slot.
pub(crate) struct ReferenceBatch<'a> {
    archive: &'a Archive,
    attempt: Option<&'a super::ProjectionAttempt>,
    rows: Vec<Occurrence>,
}
pub(crate) struct Occurrence {
    ordinal: i64,
    key: String,
    kind: String,
    name: Option<String>,
    count: i64,
}
impl<'a> ReferenceBatch<'a> {
    pub(crate) fn new(archive: &'a Archive, attempt: Option<&'a super::ProjectionAttempt>) -> Self {
        Self { archive, attempt, rows: Vec::new() }
    }

    pub(crate) fn observe(&mut self, ordinal: u64, references: Vec<Reference>) -> Result<()> {
        if self.attempt.is_none() || references.is_empty() {
            return Ok(());
        }
        for row in Occurrence::at(ordinal, references)? {
            self.rows.push(row);
            if self.rows.len() >= 128 {
                self.flush()?;
            }
        }
        Ok(())
    }

    pub(crate) fn flush(&mut self) -> Result<()> {
        if self.rows.is_empty() {
            return Ok(());
        }
        let attempt = self.attempt.expect("only staged attempts buffer references").clone();
        let rows = std::mem::take(&mut self.rows);
        self.archive.store.write(Db::AgentHistoryReadModel, Priority::Batch, move |tx| {
            super::projection::require_work(tx, &attempt)?;
            Occurrence::install(tx, attempt.id, rows)
        })?;
        Ok(())
    }
}

impl Occurrence {
    pub(crate) fn for_display(
        &self,
        reason: Option<String>,
    ) -> (String, Option<String>, Option<String>, Option<String>) {
        (self.key.clone(), self.name.clone(), Some(self.kind.clone()), reason)
    }
    pub(crate) fn key(&self) -> &str {
        &self.key
    }
    pub(crate) fn at(ordinal: u64, references: Vec<Reference>) -> Result<Vec<Self>> {
        let mut rows = Vec::new();
        let ordinal = i64::try_from(ordinal)
            .map_err(|_| Error::InvalidInput("reference ordinal exceeds supported range".into()))?;
        let mut occurrences = std::collections::BTreeMap::new();
        for reference in references {
            if reference.kind == "lineage" {
                continue;
            }
            let Ok(key) = reference_key(&reference) else { continue };
            let name = (!reference.target.starts_with("data:")).then(|| {
                reference
                    .target
                    .split(['?', '#'])
                    .next()
                    .unwrap_or("")
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or("")
                    .to_owned()
            });
            *occurrences.entry((key, reference.kind, name)).or_insert(0) += 1;
        }
        for ((key, kind, name), count) in occurrences {
            rows.push(Occurrence { ordinal, key, kind, name, count });
        }
        Ok(rows)
    }

    pub(crate) fn install(
        tx: &vault_store::Session<'_>,
        attempt: i64,
        rows: Vec<Self>,
    ) -> vault_store::Result<()> {
        let mut insert=tx.prepare("INSERT INTO ah_event_references(projection_id,ordinal,reference_key,occurrences,display_kind,display_name)
                VALUES(?1,?2,?3,?4,?5,?6)")?;
        for row in rows {
            insert.execute(params![
                attempt,
                row.ordinal,
                row.key,
                row.count,
                row.kind,
                row.name
            ])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Harness, SourceRoot};

    #[test]
    fn reference_batches_roll_back_duplicates_and_refuse_superseded_attempts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("pi");
        std::fs::create_dir_all(root.join("sessions")).unwrap();
        std::fs::write(
            root.join("sessions/r.jsonl"),
            b"{\"type\":\"session\",\"id\":\"r\",\"version\":3}\n",
        )
        .unwrap();
        let archive = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
        archive.backup(&[SourceRoot { harness: Harness::Pi, root }], &Default::default()).unwrap();
        let session = archive.list_sessions(&Default::default()).unwrap().items.remove(0);
        let prepare = || {
            archive
                .prepare_projection(&session.source_id, session.revision_id, "references", true)
                .unwrap()
                .unwrap()
        };
        let old = prepare();
        let mut batch = ReferenceBatch::new(&archive, Some(&old));
        let reference = Reference {
            kind: "attachment".into(),
            target: "folder/example.txt".into(),
            end_byte_offset: None,
            end_ordinal_exclusive: None,
        };
        for _ in 0..2 {
            batch.observe(1, vec![reference.clone()]).unwrap();
        }
        assert!(batch.flush().is_err());
        // The failed transaction must leave the ordinal/key free to retry.
        batch.observe(1, vec![reference.clone(), reference.clone()]).unwrap();
        batch.flush().unwrap();
        let id = old.id;
        let count = archive.store.read(Db::AgentHistoryReadModel,move|s|s.query_one(
            "SELECT occurrences FROM ah_event_references WHERE projection_id=?1 AND ordinal=1 AND display_name='example.txt'",
            [id],|r|Ok(r.get::<i64>(0)?))).unwrap();
        assert_eq!(count, 2);
        batch.observe(2, vec![reference]).unwrap();
        let _new = prepare();
        assert!(batch.flush().is_err());
    }
}

#[test]
fn bindings_follow_only_new_proven_appends() {
    use super::*;
    use crate::{Harness, SourceRoot, capture::BackupOptions};
    use serde_json::json;
    use std::{fs, io::Read};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("pi");
    fs::create_dir_all(root.join("sessions")).unwrap();
    let source = SourceRoot { harness: Harness::Pi, root: root.clone() };
    let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let file = root.join("sessions/chat.jsonl");
    let target = root.join("out.txt");
    let head = json!({"type":"session","version":3,"id":"chat"});
    let output = json!({"type":"message","id":"out","message":{"role":"bashExecution","command":"cmd",
        "output":"short","truncated":true,"fullOutputPath":target}});
    let original = format!("{head}\n{output}\n");
    fs::write(&file, &original).unwrap();
    fs::write(&target, b"first").unwrap();
    let backup = || {
        archive.backup(std::slice::from_ref(&source), &BackupOptions::default()).unwrap();
        archive.list_sessions(&Default::default()).unwrap().items.remove(0).revision_id
    };
    let bindings = |r: i64| {
        archive.store.read(Db::AgentHistoryEvidence,move|s|s.query(
      "SELECT target_revision,observed_at FROM ah_reference_bindings WHERE parent_revision=?1 ORDER BY id DESC",[r],
      |r|Ok((r.get::<i64>(0)?,r.get::<i64>(1)?)))).unwrap()
    };
    let read = |id| {
        let mut bytes = Vec::new();
        archive.raw_reader(id).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let first = backup();
    let initial = bindings(first);
    assert_eq!(initial.len(), 1);
    fs::remove_file(&target).unwrap();
    let mut text = original.clone();
    let mut heads = vec![first];
    for id in ["a", "b"] {
        let turn = json!({"type":"message","id":id,"message":{"role":"user","content":id}});
        text.push_str(&format!("{turn}\n"));
        fs::write(&file, &text).unwrap();
        let rev = backup();
        assert_eq!(bindings(rev), initial, "append must keep the original observation");
        assert_eq!(read(bindings(rev)[0].0), b"first");
        heads.push(rev);
    }
    fs::write(&target, b"later").unwrap();
    let last = backup();
    let direct = bindings(last);
    assert_eq!(direct.len(), 2);
    assert_eq!(read(direct[0].0), b"later");
    fs::remove_file(&target).unwrap();
    fs::write(&file, original).unwrap();
    assert_eq!(backup(), first);
    fs::write(&file, &text).unwrap();
    assert_eq!(backup(), last);
    assert_eq!(bindings(last), direct);
}
