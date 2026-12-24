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

// SourceMember.origin holds an identity mark. The elected session owns
// the literal origin, even when no Cowork folder descriptor was captured.
pub(crate) const TOOL: &str = "CASE WHEN s.harness='claude-code' AND
    (SELECT session.origin FROM ah_reader_head head JOIN ah_sessions session
        ON session.id=head.current_source WHERE head.conversation=s.id)
    ='cowork' THEN 'cowork' ELSE s.harness END";

/// Buttons reflect the whole space, including put-away conversations. Keep
/// this read in the counts transaction so all badges describe one snapshot.
pub(super) fn available(tx: &vault_store::Session<'_>) -> vault_store::Result<Vec<&'static str>> {
    let ids = tx.query(
        &format!(
            "SELECT DISTINCT {TOOL} FROM ah_chat_summary s
        LEFT JOIN ah_user_state u ON u.conversation_id=s.id
        WHERE s.live=1 AND s.root=1 AND u.trashed_at IS NULL"
        ),
        (),
        |row| Ok(row.get::<String>(0)?),
    )?;
    Ok(["claude-code", "cowork", "codex", "pi", "deepseek", "antigravity", "devin"]
        .into_iter()
        .filter(|id| ids.iter().any(|v| v == id))
        .collect())
}
