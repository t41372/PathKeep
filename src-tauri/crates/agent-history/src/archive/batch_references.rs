//! Install media bindings and observations alongside their owning raw revision.
//! Filesystem authorization and model counters belong to the capture and model workers.
use super::{BatchFile, RevisionInfo, capture_facts::FileTotals, run_files::RunFiles};
use std::{collections::BTreeMap, sync::Mutex};
use vault_store::{OptionalRow, Session, params};

pub(crate) struct BatchReference<B = super::NativeBytes> {
    pub key: String,
    pub reason: Option<String>,
    pub target: Option<BatchFile<B>>,
}

#[derive(Clone, Default)]
pub(crate) struct ReferenceReceipt {
    pub different_from_inspection: bool,
    pub outcomes: Vec<(String, Option<String>)>,
    pub targets: Vec<(RevisionInfo, bool, crate::Harness)>,
}

impl BatchReference<super::VerifiedRevision> {
    pub(super) fn install(
        &self,
        tx: &Session<'_>,
        run: i64,
        parent: i64,
        files: &Mutex<RunFiles>,
        totals: &mut BTreeMap<(String, String), FileTotals>,
        receipt: &mut ReferenceReceipt,
    ) -> vault_store::Result<()> {
        let mut reason = self.reason.clone();
        if let Some(file) = &self.target {
            let scope = (file.source.harness.clone(), file.source.root.clone());
            let tool = file.source.harness.parse().map_err(crate::query::operation)?;
            let unchanged = file.bytes.is_none();
            let delta =
                totals.entry(scope).or_insert_with(|| FileTotals::Group(Default::default()));
            let target = file.install(tx, run, files, delta)?;
            super::references::bind(tx, parent, &self.key, target.id)?;
            receipt.targets.push((target, unchanged, tool));
        } else if reason.is_some() {
            let kept = tx.query_one("SELECT r.bytes_retained FROM ah_reference_bindings b JOIN ah_revisions r
                ON r.id=b.target_revision WHERE b.parent_revision=?1 AND b.reference_key=?2 ORDER BY b.id DESC LIMIT 1",
                params![parent,self.key.as_str()], |r| Ok(r.get::<i64>(0)? != 0)).optional()?.unwrap_or(false);
            if kept {
                receipt.different_from_inspection = true;
                reason = None;
            }
        }
        super::attachment_outcomes::observe(tx, parent, &self.key, reason.as_deref())?;
        receipt.outcomes.push((self.key.clone(), reason));
        Ok(())
    }
}

impl ReferenceReceipt {
    pub(crate) fn install_model(&self, tx: &Session<'_>, revision: i64) -> vault_store::Result<()> {
        for (target, _, _) in &self.targets {
            super::projection::finish_raw_only(tx, &target.source_id, true, None)?;
        }
        let mut changed = false;
        for (key, reason) in &self.outcomes {
            changed |= super::attachment_outcomes::cache(tx, revision, key, reason.as_deref())?;
        }
        if changed && let Some((source, projection, previous)) = tx.query_one(
            "SELECT id,projection_id,attachment_generation FROM ah_sessions WHERE revision_id=?1 AND raw_head_current=1", [revision],
            |r| Ok((r.get::<String>(0)?,r.get::<i64>(1)?,r.get::<i64>(2)?))).optional()? {
            let counter = super::attachment_counts::AttachmentCounter::from_group(tx,projection,revision)?;
            tx.execute("UPDATE ah_sessions SET attachment_generation=?2,attachments_not_kept=?3 WHERE id=?1",
                params![source.as_str(),counter.id,counter.total as i64])?;
            counter.publish(tx,previous)?;
            crate::read_model::publication::refresh(tx,&source,None)?;
        }
        Ok(())
    }
}
