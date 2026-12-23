//! Which backup of each kind needs a look, on the Tasks page and in the rail's count.
//!
//! Every backup of a kind covers what the person chose for that kind, so the newest one that
//! finished tells how things stand now. Only that one can need a look, and only while it didn't
//! save everything: a backup that saved everything settles every earlier one. Setting a backup
//! aside also settles the ones after it while they miss nothing it didn't miss, until a backup
//! saves everything again (user 2026-12-19: a schedule that hit the same denied permission every
//! hour left a row per hour, dozens of them, and they stayed after backups worked again).
//!
//! Responsibilities: finding that backup, and how many unfinished backups in a row end with it.
//! Not responsible for: imports, work on the whole archive and queue jobs (each of those rows
//! stands for itself), format notices, or how a row is drawn.
use anyhow::Result;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use vault_core::Vault;
use vault_store::{Db, OptionalRow, params};

/// The backup that needs a look, and the unfinished backups in a row that end with it.
pub(super) struct Look {
    pub run: i64,
    count: i64,
    since: Option<i64>,
}

impl Look {
    /// For its row: how many backups in a row didn't save everything, and since when.
    pub(super) fn streak(&self) -> Option<Value> {
        let since = self.since.filter(|_| self.count > 1)?;
        Some(json!({"count": self.count, "since": since}))
    }
}

/// The prefix of a set-aside browsing row's key in `archive_meta` (`browsing_tasks.rs`).
pub(super) const RUN_SET_ASIDE: &str = "taskDismissal/run/";

/// What a backup didn't save, one entry per thing: a browser it couldn't read and why, a tool's
/// files it couldn't keep and why, or the error it stopped on. One backup's entries contained in
/// another's mean it missed nothing new.
type Missed = BTreeSet<String>;

fn entry(parts: &[&str]) -> String {
    parts.join("\u{1f}")
}

#[derive(Deserialize, Default)]
struct Stats {
    #[serde(default)]
    profiles: Vec<Profile>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    profile_id: String,
    #[serde(default)]
    outcome: vault_core::ProfileOutcome,
}

fn browsing_missed(status: &str, stats: Option<&str>, error: Option<&str>) -> Missed {
    let stats: Stats = stats.and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
    let mut missed: Missed = stats
        .profiles
        .iter()
        .filter_map(|p| Some(entry(&[&p.profile_id, p.outcome.code()?])))
        .collect();
    // A failure, and a run recorded before outcomes were, are one entry each.
    if status == "failed" || missed.is_empty() {
        missed.insert(entry(&[status, error.unwrap_or_default()]));
    }
    missed
}

fn agent_missed(status: &str, report: Option<&str>, stop: Option<&str>) -> Missed {
    let report: Value = report.and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let mut missed: Missed = report["captureOutcome"]["warningGroups"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| entry(&[&text(&g["tool"]), &text(&g["code"]), &text(&g["detail"])]))
        .collect();
    if status == "failed" || missed.is_empty() {
        let reason = stop.or(report["reason"].as_str()).or(report["error_code"].as_str());
        missed.insert(entry(&[status, reason.unwrap_or_default()]));
    }
    missed
}

fn millis(rfc3339: Option<String>) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(&rfc3339?).ok().map(|t| t.timestamp_millis())
}

/// The browsing backup that needs a look, if one does.
pub(super) fn browsing(vault: &Vault) -> Result<Option<Look>> {
    Ok(vault.store().read(Db::Archive, |s| {
        // A wake with nothing due, and a backup cancelled, cut short or still running, say
        // nothing about what is missing now.
        let newest = s
            .query_one(
                "SELECT id,status,stats_json,error_message FROM runs WHERE run_type='backup'
                 AND status IN ('success','complete','partial','failed') ORDER BY id DESC LIMIT 1",
                (),
                |r| {
                    let text = |i| r.get::<Option<String>>(i);
                    Ok((r.get::<i64>(0)?, r.get::<String>(1)?, text(2)?, text(3)?))
                },
            )
            .optional()?;
        let Some((run, status, stats, error)) = newest else { return Ok(None) };
        if !matches!(status.as_str(), "partial" | "failed") {
            return Ok(None);
        }
        let missed = browsing_missed(&status, stats.as_deref(), error.as_deref());
        // Rows set aside are few; each key ends in the run's stamp, which starts with its id.
        let mut set_aside: Vec<(i64, String)> = s
            .query(
                "SELECT substr(name,?1) FROM archive_meta WHERE name GLOB ?2",
                params![RUN_SET_ASIDE.len() as i64 + 1, format!("{RUN_SET_ASIDE}*")],
                |r| Ok(r.get::<String>(0)?),
            )?
            .into_iter()
            .filter_map(|stamp| {
                let id = serde_json::from_str::<Value>(&stamp).ok()?[0].as_i64()?;
                (id <= run).then_some((id, stamp))
            })
            .collect();
        set_aside.sort_unstable_by_key(|(id, _)| std::cmp::Reverse(*id));
        let mut upper = run;
        for (id, stamp) in set_aside {
            let earlier = s
                .query_one(
                    "SELECT status,stats_json,error_message,EXISTS(SELECT 1 FROM runs WHERE
                       run_type='backup' AND id>?1 AND id<?3 AND status IN ('success','complete'))
                     FROM runs WHERE id=?1 AND run_type='backup' AND status IN ('partial','failed')
                       AND json_array(id,started_at,coalesce(finished_at,started_at))=?2",
                    params![id, stamp, upper],
                    |r| {
                        let text = |i| r.get::<Option<String>>(i);
                        Ok((r.get::<String>(0)?, text(1)?, text(2)?, r.get::<i64>(3)? != 0))
                    },
                )
                .optional()?;
            let Some((status, stats, error, saved_since)) = earlier else { continue };
            if saved_since {
                break;
            }
            let theirs = browsing_missed(&status, stats.as_deref(), error.as_deref());
            if missed.is_subset(&theirs) {
                return Ok(None);
            }
            upper = id;
        }
        let (count, since) = s.query_one(
            "SELECT count(*),min(started_at) FROM runs WHERE run_type='backup' AND id<=?1
               AND status IN ('partial','failed') AND id>coalesce((SELECT max(id) FROM runs
               WHERE run_type='backup' AND status IN ('success','complete') AND id<?1),0)",
            [run],
            |r| Ok((r.get::<i64>(0)?, r.get::<Option<String>>(1)?)),
        )?;
        Ok(Some(Look { run, count, since: millis(since) }))
    })?)
}

/// The conversation backup that needs a look, if one does. Setting one aside is its
/// `acknowledged` mark, as before.
pub(super) fn agent(vault: &Vault) -> Result<Option<Look>> {
    Ok(vault.store().read(Db::AgentHistoryEvidence, |s| {
        let newest = s
            .query_one(
                "SELECT r.id,r.status,d.acknowledged,r.report_json,d.stop_reason FROM ah_backup_runs r
                 JOIN ah_desktop_backups d ON d.run_id=r.id WHERE r.status IN ('complete','partial','failed')
                 ORDER BY r.id DESC LIMIT 1",
                (),
                |r| {
                    Ok((
                        r.get::<i64>(0)?,
                        r.get::<String>(1)?,
                        r.get::<i64>(2)? != 0,
                        r.get::<Option<String>>(3)?,
                        r.get::<Option<String>>(4)?,
                    ))
                },
            )
            .optional()?;
        let Some((run, status, acknowledged, report, stop)) = newest else { return Ok(None) };
        if status == "complete" || acknowledged {
            return Ok(None);
        }
        let missed = agent_missed(&status, report.as_deref(), stop.as_deref());
        let saved = s.query_one(
            "SELECT coalesce(max(id),0) FROM ah_backup_runs WHERE status='complete' AND id<?1",
            [run],
            |r| Ok(r.get::<i64>(0)?),
        )?;
        let set_aside = s.query(
            "SELECT d.run_id FROM ah_desktop_backups d JOIN ah_backup_runs r ON r.id=d.run_id
             WHERE d.acknowledged=1 AND d.run_id>?1 AND d.run_id<?2 AND r.status IN ('partial','failed')
             ORDER BY d.run_id DESC",
            params![saved, run],
            |r| Ok(r.get::<i64>(0)?),
        )?;
        for id in set_aside {
            let (status, report, stop) = s.query_one(
                "SELECT r.status,r.report_json,d.stop_reason FROM ah_backup_runs r
                 JOIN ah_desktop_backups d ON d.run_id=r.id WHERE r.id=?1",
                [id],
                |r| Ok((r.get::<String>(0)?, r.get::<Option<String>>(1)?, r.get::<Option<String>>(2)?)),
            )?;
            if missed.is_subset(&agent_missed(&status, report.as_deref(), stop.as_deref())) {
                return Ok(None);
            }
        }
        let (count, since) = s.query_one(
            "SELECT count(*),min(r.started_at) FROM ah_backup_runs r JOIN ah_desktop_backups d
             ON d.run_id=r.id WHERE r.id>?1 AND r.id<=?2 AND r.status IN ('partial','failed')",
            params![saved, run],
            |r| Ok((r.get::<i64>(0)?, r.get::<Option<i64>>(1)?)),
        )?;
        Ok(Some(Look { run, count, since }))
    })?)
}
