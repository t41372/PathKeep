//! Select the displayed tool for a published root. Cowork uses Claude's storage
//! format, so it must never become a new capture harness or project category.
use crate::Harness;
use serde::{Deserialize, Serialize};

/// List and Records filters distinguish Cowork from the other Claude origins.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Cowork,
    #[serde(untagged)]
    Native(Harness),
}

impl Tool {
    pub(super) fn id(&self) -> &'static str {
        match self {
            Self::Cowork => "cowork",
            Self::Native(h) => h.as_str(),
        }
    }
}

// An elected member's descriptor has an origin *mark*, not the tool origin.
// Older summaries have no cached origin. Read it from the elected session.
pub(crate) const TOOL: &str = "CASE WHEN s.harness='claude-code' AND coalesce(
    json_extract(s.detail,'$.origin'),
    (SELECT session.origin FROM ah_reader_head head JOIN ah_sessions session
        ON session.id=head.current_source WHERE head.conversation=s.id)
    )='cowork' THEN 'cowork' ELSE s.harness END";
