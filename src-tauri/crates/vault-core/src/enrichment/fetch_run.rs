//! Durable continuation for one archive owner. No page IDs or copies of the tail.
//! The queue and its count have to commit in the same Intelligence transaction.
use anyhow::Result;
use vault_store::{OptionalRow, Session, params_owned as params};

const KEY: &str = "page-summaries:run";

/// Which pages a pass takes: only those never tried, or also those due again.
#[derive(PartialEq, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(super) enum Pass {
    Untried,
    Due,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Run {
    /// None means all archive pages. Cancel restricts subsequent work to later visits.
    pub after: Option<i64>,
    pub through: i64,
    pub started: String,
    pub outside: i64,
    /// Count distinct sites only up to the point where they cannot all fit.
    pub sites: usize,
    pub pass: Pass,
    pub counted_at: i64,
}

impl Run {
    pub fn new(after: Option<i64>) -> Self {
        Self {
            after,
            through: after.unwrap_or_default(),
            started: crate::utils::now_rfc3339(),
            outside: 0,
            sites: 0,
            pass: Pass::Due,
            counted_at: chrono::Utc::now().timestamp_millis(),
        }
    }

    pub fn load(s: &Session<'_>) -> Result<Option<Self>> {
        let value = s
            .query_one(
                "SELECT artifact_json FROM intelligence_jobs WHERE dedupe_key=?1",
                [KEY],
                |r| Ok(r.get::<String>(0)?),
            )
            .optional()?;
        Ok(value.map(|json| serde_json::from_str(&json)).transpose()?)
    }

    pub fn save(&self, s: &Session<'_>) -> Result<()> {
        s.execute("INSERT INTO intelligence_jobs
            (job_type,state,dedupe_key,created_at,scheduled_at,updated_at,payload_json,artifact_json)
            VALUES('content-fetch','tracking',?1,?2,?2,?2,'{}',?3)
            ON CONFLICT(dedupe_key) DO UPDATE SET artifact_json=excluded.artifact_json,updated_at=excluded.updated_at",
            params![KEY,crate::utils::now_rfc3339(),serde_json::to_string(self)?])?;
        Ok(())
    }
}

pub(super) fn latest_visit(s: &Session<'_>) -> Result<i64> {
    Ok(s.query_one("SELECT COALESCE(MAX(id),0) FROM archive.visits", (), |r| Ok(r.get(0)?))?)
}
