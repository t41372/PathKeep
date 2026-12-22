//! Retire old queue entries without blocking open, cancellation or new offers.
//! The marker owns deletion only. Selection and progress belong to the current run.
use super::fetch_queue::LIMIT;
use crate::Vault;
use anyhow::Result;
use vault_store::{Db, OptionalRow, Priority, Session, params_owned as params};

const CHECKPOINT: &str = "page-summaries:cleanup";

/// An offer is live only above the marker. Keep it until the last deletion.
pub(crate) fn boundary(s: &Session<'_>) -> Result<i64> {
    Ok(s.query_one("SELECT id FROM intelligence_jobs WHERE dedupe_key=?1", [CHECKPOINT], |r| {
        Ok(r.get::<i64>(0)?)
    })
    .optional()?
    .unwrap_or_default())
}

pub(super) fn oversized(s: &Session<'_>, after: i64) -> Result<bool> {
    Ok(s.query_one(
        "SELECT id FROM intelligence_jobs INDEXED BY idx_intelligence_jobs_awaiting
         WHERE job_type='content-fetch' AND state='queued' AND id>?1 ORDER BY id LIMIT 1 OFFSET ?2",
        params![after, LIMIT as i64],
        |r| Ok(r.get::<i64>(0)?),
    )
    .optional()?
    .is_some())
}

pub(super) fn clear(s: &Session<'_>) -> Result<()> {
    s.execute("DELETE FROM intelligence_jobs WHERE dedupe_key=?1", [CHECKPOINT])?;
    s.execute(
        "INSERT INTO intelligence_jobs
         (dedupe_key,job_type,state,created_at,scheduled_at,updated_at,payload_json)
         VALUES(?1,'content-fetch','pruning',?2,?2,?2,'{}')",
        params![CHECKPOINT, crate::utils::now_rfc3339()],
    )?;
    Ok(())
}

/// Reopening after an interruption needs only the marker and the remaining rows.
pub fn finish_page_summary_backlog(vault: &Vault) -> Result<()> {
    if vault.read(Db::Intelligence, boundary)? == 0 {
        return Ok(());
    }
    while !vault.is_closing() && vault.store().is_open() {
        let more = vault.write(Db::Intelligence, Priority::Batch, |s| {
            let stop = boundary(s)?;
            if stop == 0 {
                return Ok(false);
            }
            for state in ["queued", "awaiting_archive"] {
                let ids = s.query(
                    "SELECT id FROM intelligence_jobs INDEXED BY idx_intelligence_jobs_awaiting
                     WHERE job_type='content-fetch' AND state=?1 AND id<?2 ORDER BY id LIMIT 256",
                    params![state, stop],
                    |r| Ok(r.get::<i64>(0)?),
                )?;
                if !ids.is_empty() {
                    delete_ids(s, &ids)?;
                    return Ok(true);
                }
            }
            s.execute("DELETE FROM intelligence_jobs WHERE id=?1", [stop])?;
            Ok(false)
        })?;
        if !more {
            break;
        }
    }
    Ok(())
}

pub(super) fn delete_ids(s: &Session<'_>, ids: &[i64]) -> Result<()> {
    if !ids.is_empty() {
        // A rowid IN subquery can scan the whole table in Turso.
        let mut delete = s.prepare("DELETE FROM intelligence_jobs WHERE id=?1")?;
        for &id in ids {
            delete.execute([id])?;
        }
    }
    Ok(())
}

/// Bound even the first read racing the background migration.
pub(super) fn queued(s: &Session<'_>, after: i64) -> Result<(i64, Option<String>)> {
    Ok(s.query_one(
        "SELECT COUNT(*),MIN(created_at) FROM (
           SELECT created_at FROM intelligence_jobs INDEXED BY idx_intelligence_jobs_awaiting
           WHERE job_type='content-fetch' AND state='queued' AND id>?1 LIMIT ?2)",
        params![after, LIMIT as i64],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}
