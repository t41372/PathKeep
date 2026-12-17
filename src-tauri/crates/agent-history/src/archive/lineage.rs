//! Responsibilities: validate native byte/ordinal boundaries once against immutable evidence.
//! Not responsible for: choosing an ambiguous ancestor or doing hidden work during reads.
use crate::{
    Archive, Result,
    adapters::{common, identity::SourceRelation},
    archive::{ProjectionAttempt, RetainedInput},
};
use sha2::{Digest, Sha256};
use std::{cell::RefCell, io::BufRead, rc::Rc};
use vault_store::{Db, Priority, params};

mod group;
pub(crate) use group::RolloutBoundary;

struct Cut {
    key: [i64; 3],
    path: String,
    own: Option<u64>,
}
impl Cut {
    fn new(revision: i64, path: &str, relation: &SourceRelation, inherited: u64) -> Option<Self> {
        let end = relation.base_end_ordinal?;
        let key = [revision, end.try_into().ok()?, relation.base_end_byte?.try_into().ok()?];
        Some(Self { key, path: path.to_owned(), own: end.checked_sub(inherited) })
    }
    fn verify(self, archive: &Archive) -> Result<BoundaryProof> {
        let digest = match self.own {
            Some(own) => {
                archive.check_boundary(self.key[0], &self.path, own, self.key[2] as u64)?
            }
            None => None,
        };
        Ok(BoundaryProof { key: self.key, own: self.own, digest })
    }
}

pub(crate) struct BoundaryProof {
    key: [i64; 3],
    own: Option<u64>,
    digest: Option<String>,
}
impl BoundaryProof {
    pub(crate) fn install(self, tx: &vault_store::Session<'_>) -> vault_store::Result<()> {
        let [revision, end, bytes] = self.key;
        tx.execute(
            "INSERT OR IGNORE INTO ah_lineage_validation VALUES(?1,?2,?3,?4,?5,?6)",
            params![
                revision,
                end,
                bytes,
                i64::from(self.digest.is_some()),
                self.digest,
                self.own.map(|n| n as i64)
            ],
        )?;
        Ok(())
    }
}

impl Archive {
    pub(super) fn prepare_lineage_boundaries(
        &self,
        provenance: &super::SourceInfo,
        attempt: &ProjectionAttempt,
        relation: &SourceRelation,
        rollout: Option<&str>,
    ) -> Result<()> {
        if let Some(base) = &relation.base_native_id {
            if provenance.harness == "codex"
                && let Some(known) = &mut self.run_files.lock().expect("run files").codex_bases
            {
                known.insert(base.clone());
            }
            let base = base.clone();
            let harness = provenance.harness.clone();
            let sources = self.store.read(Db::AgentHistoryReadModel, move |tx| {
                tx.query(
                    "
                SELECT revision_id, relative_path, relation_json FROM ah_sessions
                WHERE harness=?1 AND rollout_native_id=?2",
                    params![harness, base],
                    |r| Ok((r.get::<i64>(0)?, r.get::<String>(1)?, r.get::<String>(2)?)),
                )
            })?;
            for (revision, path, own) in sources {
                let own: SourceRelation = serde_json::from_str(&own)?;
                self.record_boundary(revision, &path, relation, own.base_end_ordinal.unwrap_or(0))?;
            }
        }
        if let Some(rollout) = rollout {
            let rollout = rollout.to_owned();
            let harness = provenance.harness.clone();
            let pending = self.store.read(Db::AgentHistoryReadModel, move |tx| {
                tx.query(
                    "
                SELECT relation_json FROM ah_sessions WHERE harness=?1 AND
                lineage_base_native_id=?2",
                    params![harness, rollout],
                    |r| Ok(r.get::<String>(0)?),
                )
            })?;
            let relation_inherited = relation.base_end_ordinal.unwrap_or(0);
            for relation in pending {
                self.record_boundary(
                    attempt.revision_id,
                    &provenance.relative_path,
                    &serde_json::from_str(&relation)?,
                    relation_inherited,
                )?;
            }
        }
        Ok(())
    }

    fn record_boundary(
        &self,
        revision: i64,
        path: &str,
        relation: &SourceRelation,
        inherited: u64,
    ) -> Result<()> {
        let Some(cut) = Cut::new(revision, path, relation, inherited) else {
            return Ok(());
        };
        let [revision, end, length] = cut.key;
        let present = self.store.read(Db::AgentHistoryReadModel, move |tx| {
            tx.query_one(
                "
            SELECT EXISTS(SELECT 1 FROM ah_lineage_validation WHERE revision_id=?1 AND
            end_ordinal=?2 AND byte_len=?3)",
                params![revision, end, length],
                |r| Ok(r.get::<i64>(0)? != 0),
            )
        })?;
        if present {
            return Ok(());
        }
        let proof = cut.verify(self)?;
        self.store
            .write(Db::AgentHistoryReadModel, Priority::Batch, move |tx| proof.install(tx))?;
        Ok(())
    }

    fn check_boundary(
        &self,
        revision: i64,
        path: &str,
        end: u64,
        length: u64,
    ) -> Result<Option<String>> {
        let raw_error = Rc::new(RefCell::new(None));
        let raw = RetainedInput { reader: self.raw_reader(revision)?, error: raw_error.clone() };
        let result = common::decoded_reader(Box::new(raw), path)
            .and_then(|mut reader| boundary_digest(&mut reader, end, length));
        if let Some(error) = raw_error.take() {
            return Err(error.into());
        }
        match result {
            // The archive supplied authenticated bytes but the native stream could not decode.
            Err(crate::Error::Io(_)) => Ok(None),
            other => other,
        }
    }
}

fn boundary_digest(input: &mut dyn BufRead, end: u64, length: u64) -> Result<Option<String>> {
    let mut digest = Sha256::new();
    let mut ordinal = 0;
    let mut bytes = 0;
    while ordinal < end {
        let available = input.fill_buf()?;
        if available.is_empty() {
            return Ok(None);
        }
        let n = available.iter().position(|b| *b == b'\n').map_or(available.len(), |i| i + 1);
        if available[n - 1] == b'\n' {
            ordinal += 1;
        }
        digest.update(&available[..n]);
        bytes += n as u64;
        input.consume(n);
        if bytes > length {
            return Ok(None);
        }
    }
    Ok((bytes == length).then(|| hex::encode(digest.finalize())))
}
