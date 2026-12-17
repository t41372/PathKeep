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
        self.save_prepared_gaps(attempt, PreparedGaps::new(report, vec![]))
    }

    pub(crate) fn save_prepared_gaps(
        &self,
        attempt: &ProjectionAttempt,
        gaps: PreparedGaps,
    ) -> Result<()> {
        let attempt = attempt.clone();
        Ok(self.store.write(Db::AgentHistoryReadModel, Priority::Batch, move |tx| {
            gaps.install(tx, &attempt)
        })?)
    }
}

pub(crate) struct PreparedGaps {
    objects: Vec<(i64, &'static str)>,
    samples: Vec<(Option<u64>, String)>,
    suffix: Option<u64>,
}
impl PreparedGaps {
    pub fn new(report: &ParseReport, objects: Vec<(i64, &'static str)>) -> Self {
        Self {
            objects,
            samples: report
                .diagnostics
                .iter()
                .filter(|d| d.detail.as_deref() != Some("remote"))
                .map(|d| (d.ordinal, d.code.clone()))
                .collect(),
            suffix: report.unknown_suffix.map(|s| s.next_ordinal),
        }
    }
    pub fn unread_objects(&self) -> usize {
        self.objects.len()
    }
    pub fn bytes(&self) -> usize {
        self.objects.len() * 32
            + self.samples.iter().map(|(_, code)| 32 + code.len()).sum::<usize>()
    }
    pub fn install(
        self,
        tx: &vault_store::Session<'_>,
        attempt: &ProjectionAttempt,
    ) -> vault_store::Result<()> {
        require_work(tx, attempt)?;
        let mut insert = tx.prepare(
            "INSERT INTO ah_projection_gaps(projection_id,ordinal,code) VALUES(?1,?2,?3)",
        )?;
        for (n, code) in self.objects {
            insert.execute(params![attempt.id, n, code])?;
        }
        if let Some(n) = self.suffix {
            insert.execute(params![attempt.id, n as i64, "unknown_suffix"])?;
        }
        if self.suffix.is_none() && self.samples.is_empty() {
            insert.execute(params![attempt.id, None::<i64>, "unknown"])?;
        }
        for (n, code) in self.samples {
            insert.execute(params![attempt.id, n.map(|n| n as i64), code])?;
        }
        Ok(())
    }
}
pub(crate) fn unread(
    row: &crate::adapters::interpretation::RecordInterpretation,
) -> Option<(i64, &'static str)> {
    use crate::adapters::interpretation::Outcome;
    if row.locator.coverage != crate::read_model::RecordCoverage::Object {
        return None;
    }
    let code = match row.outcome {
        Outcome::Opaque => "opaque_object",
        Outcome::ResourceLimited => "limited_object",
        Outcome::Malformed => "invalid_object",
        _ => return None,
    };
    Some((row.locator.ordinal.0 as i64, code))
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
            && let Some(gap) = unread(row)
        {
            self.ordinals.push(gap);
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
