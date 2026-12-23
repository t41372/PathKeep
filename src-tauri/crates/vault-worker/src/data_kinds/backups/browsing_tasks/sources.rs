//! Keep list, dismissal and rail on the same native task sources.
//! The summary batch has its own projection and never contributes individual jobs.
use vault_core::intelligence_runtime::INSIGHTS_JOBS;
use vault_store::Db;

// These projections serve list, summary and dismissal with one ownership rule. Archive
// maintenance remains visible when this installation has switched browsing off.
pub(super) fn sources(with_browsing: bool) -> Vec<(&'static str, Db, String)> {
    use super::super::browsing_runs::{PRIVATE, WIDE};
    let filter = if with_browsing {
        format!("run_type NOT IN ({PRIVATE})")
    } else {
        format!("run_type IN ({WIDE})")
    };
    let mut sources = vec![(
        "run",
        Db::Archive,
        format!(
            "SELECT id,run_type AS operation,status AS state,started_at AS created,
        finished_at AS ended,NULL AS artifact,0 AS stopped,run_type IN ({WIDE}) AS wide,
        json_array(id,started_at,coalesce(finished_at,started_at)) AS stamp,
        CASE WHEN status IN ('partial','failed') THEN warnings_json END AS missed,
        CASE WHEN status='failed' THEN error_message END AS error FROM runs WHERE {filter}"
        ),
    )];
    if with_browsing {
        sources.push((
            "intelligence",
            Db::Intelligence,
            format!(
                "SELECT id,job_type AS operation,state,created_at AS created,
                finished_at AS ended,artifact_json AS artifact,stop_requested AS stopped,0 AS wide,
                json_array(id,created_at,attempt,coalesce(finished_at,updated_at)) AS stamp,
                NULL AS missed,NULL AS error
             FROM {INSIGHTS_JOBS}"
            ),
        ));
        sources.push((
            "index",
            Db::Intelligence,
            "SELECT id,job_type AS operation,state,created_at AS created,finished_at AS ended,
                NULL AS artifact,0 AS stopped,0 AS wide,
                json_array(id,created_at,attempt,coalesce(finished_at,updated_at)) AS stamp,
                NULL AS missed,NULL AS error
             FROM ai_jobs WHERE job_type IN ('index-build','index-clear')"
                .into(),
        ));
    }
    sources
}
