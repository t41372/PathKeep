//! Responsibilities: frozen provider/model payloads and the index build progress jobs keep.
//! Not responsible for: SQL or provider execution.
//! Failure modes: provider selection drifts, or lease loss is hidden.
use super::*;

/// Every queue job remains reachable beyond the status preview.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiJobPage {
    pub items: Vec<AiQueueJob>,
    pub next_cursor: Option<i64>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// Payload stored for assistant-question jobs.
pub struct AssistantJobPayload {
    pub request: AiAssistantRequest,
    pub llm_provider_id: String,
    pub embedding_provider_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// Aggregate queued/running/failed counts for a subset of AI job types.
pub struct QueueJobCounts {
    pub queued: u32,
    pub running: u32,
    pub failed: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
/// Typed payload stored inside one persistent AI queue row.
pub enum AiJobPayload {
    Index {
        request: AiIndexRequest,
        /// Freeze model identity without changing the archive schema.
        #[serde(default)]
        model: Option<String>,
        /// Preserve the reason for an immediate service pause until replay.
        #[serde(default, rename = "modelError", skip_serializing_if = "Option::is_none")]
        model_error: Option<crate::EmbeddingModelError>,
        /// Where the build is, for the screens. A build started again goes on from what its index
        /// files hold, not from this. Jobs written before it start at `Planning`.
        #[serde(default)]
        progress: crate::IndexBuildProgress,
    },
    Assistant {
        payload: AssistantJobPayload,
    },
}

#[derive(Debug, Clone)]
/// Raw queue row loaded from SQLite before it becomes a public read model.
pub struct StoredAiJob {
    pub id: i64,
    pub job_type: AiQueueJobType,
    pub attempt: u32,
    pub max_attempts: u32,
    pub payload: AiJobPayload,
}

#[derive(Debug, Clone, Default)]
/// Failure bookkeeping for retry, service pause or a local failed outcome.
pub struct AiJobFailure {
    pub error_code: Option<String>,
    pub error_message: String,
    pub model_error: Option<crate::EmbeddingModelError>,
    pub retryable: bool,
    pub retry_after_seconds: u64,
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressPersistOutcome {
    /// The running index job's progress was updated (the `WHERE … state='running'` UPDATE matched).
    Persisted,
    /// The job's lease was reclaimed (it exists as an index job but is no longer `running` under
    /// this worker), so the UPDATE matched 0 rows. The build treats this as a lease loss.
    LeaseLost,
    /// The job vanished or is not an index payload — nothing to persist, and not a lease loss.
    NotIndexJob,
}
