//! Project one batch into both Tasks and the rail. No raw page details cross this boundary.
//! Host eligibility and the local day's outcomes belong to vault-core.
use super::{Group, Row, Vault};
use anyhow::Result;
use chrono::{DateTime, Local};
use serde_json::json;

pub(super) const SOURCE: usize = 3;

/// An idle queue contributes only the latest local day's completed work.
fn batch(v: &Vault) -> Result<Option<(Group, Row)>> {
    let (lo, hi) = super::super::tasks::local_day(Local::now().date_naive())?;
    let iso = |ms| DateTime::from_timestamp_millis(ms).unwrap().to_rfc3339();
    let progress = vault_core::page_summary_progress(v, iso(lo), iso(hi))?;
    let active = progress.left > 0;
    let (group, state, at) = if active {
        let created = progress.first_created.expect("queued pages have a creation time");
        if v.config().ai.job_queue_paused {
            (Group::Waiting, "paused", created)
        } else {
            (Group::Running, "running", created)
        }
    } else if let Some(last) = progress.last_finish {
        (Group::Today, "succeeded", last)
    } else {
        return Ok(None);
    };
    let time = DateTime::parse_from_rfc3339(&at)?.timestamp_millis();
    let value = json!({
        "taskId": "browsing:page-summaries",
        "kind": "browsing",
        "jobId": 0,
        "operation": "content-fetch",
        "state": state,
        "attention": false,
        "at": time,
        "endedAt": (!active).then_some(time),
        "commands": if active { vec!["cancel_page_summaries"] } else { vec![] },
        "pages": {
            "left": progress.left,
            "summarized": progress.summarized,
            "unavailable": progress.unavailable
        },
        "nextAttemptAt": progress.next_attempt_at,
        "waitingFor": progress.waiting_for,
        "progress": null,
        "runRef": null,
        "error": null,
        "missed": null
    });
    Ok(Some((group, Row { table: SOURCE, at, id: 0, value })))
}

pub(super) fn for_group(v: &Vault, group: Group) -> Result<Option<Row>> {
    if matches!(group, Group::Attention) {
        return Ok(None);
    }
    Ok(batch(v)?.and_then(|(which, row)| (which == group).then_some(row)))
}

pub(super) fn count(
    v: &Vault,
    running: &mut Vec<serde_json::Value>,
    waiting: &mut i64,
) -> Result<()> {
    match batch(v)? {
        Some((Group::Running, row)) => running.push(row.value),
        Some((Group::Waiting, _)) => *waiting += 1,
        _ => {}
    }
    Ok(())
}
