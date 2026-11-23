//! Responsibilities: retain exact unread-object positions and sampled parser diagnostics for prefix coverage.
//! Not responsible for: turning missing attachments or unresolved lineage into parser errors.
use super::{Archive, ProjectionAttempt, projection::require_work};
use crate::{ParseReport, Result};
use vault_store::{Db, Priority, params};

impl Archive {
    pub(crate) fn save_projection_gaps(
        &self,
        attempt: &ProjectionAttempt,
        report: &ParseReport,
    ) -> Result<()> {
        if report.complete {
            return Ok(());
        }
        let gaps = report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.detail.as_deref() != Some("remote"))
            .map(|diagnostic| (diagnostic.ordinal, diagnostic.code.clone()))
            .collect::<Vec<_>>();
        let suffix = report.unknown_suffix;
        let attempt = attempt.clone();
        self.store.write(Db::AgentHistoryReadModel, Priority::Batch, move |tx| {
            require_work(tx, &attempt)?;
            if let Some(suffix)=suffix {
                tx.execute("INSERT INTO ah_projection_gaps(projection_id,ordinal,code) VALUES(?1,?2,'unknown_suffix')",params![attempt.id,suffix.next_ordinal as i64])?;
            }
            if gaps.is_empty() && suffix.is_none() {
                tx.execute(
                    "INSERT INTO ah_projection_gaps VALUES(?1,NULL,'unknown')",
                    [attempt.id],
                )?;
            }
            for (ordinal, code) in gaps {
                tx.execute(
                    "INSERT INTO ah_projection_gaps VALUES(?1,?2,?3)",
                    params![attempt.id, ordinal.map(|ordinal| ordinal as i64), code],
                )?;
            }
            Ok(())
        })?;
        Ok(())
    }
}

/// Stream exact unread object positions into the existing projection gap index.
/// Framing failures already have an outline entry. No cold text enters this batch.
pub(crate) struct UnreadBatch<'a> {
    archive: &'a Archive,
    attempt: Option<&'a ProjectionAttempt>,
    ordinals: Vec<(i64, &'static str)>,
}
impl<'a> UnreadBatch<'a> {
    pub(crate) fn new(archive: &'a Archive, attempt: Option<&'a ProjectionAttempt>) -> Self {
        Self { archive, attempt, ordinals: Vec::new() }
    }
    pub(crate) fn observe(
        &mut self,
        row: &crate::adapters::interpretation::RecordInterpretation,
    ) -> Result<()> {
        if self.attempt.is_some()
            && row.outcome.unread()
            && row.locator.coverage == crate::read_model::RecordCoverage::Object
        {
            use crate::adapters::interpretation::Outcome;
            let code = match row.outcome {
                Outcome::Opaque => "opaque_object",
                Outcome::ResourceLimited => "limited_object",
                Outcome::Malformed => "invalid_object",
                _ => return Ok(()),
            };
            self.ordinals.push((row.locator.ordinal.0 as i64, code));
            if self.ordinals.len() >= 256 {
                self.flush()?;
            }
        }
        Ok(())
    }
    pub(crate) fn flush(&mut self) -> Result<()> {
        if self.ordinals.is_empty() {
            return Ok(());
        }
        let attempt = self.attempt.expect("only a staged projection buffers gaps").clone();
        let ordinals = std::mem::take(&mut self.ordinals);
        self.archive.store.write(Db::AgentHistoryReadModel, Priority::Batch, move |s| {
            require_work(s, &attempt)?;
            let mut insert = s.prepare(
                "INSERT INTO ah_projection_gaps(projection_id,ordinal,code) VALUES(?1,?2,?3)",
            )?;
            for (n, code) in ordinals {
                insert.execute(params![attempt.id, n, code])?;
            }
            Ok(())
        })?;
        Ok(())
    }
}
