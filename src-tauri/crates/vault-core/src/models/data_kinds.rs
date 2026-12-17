//! Device capture policy in the guarded settings document. Approved root bindings
//! and captured evidence belong to the conversation store.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum DataKind {
    Browsing,
    AgentHistory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum KindState {
    On,
    Paused,
    Off,
}

/// Only these tools participate in desktop consent.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum AgentTool {
    ClaudeCode,
    Codex,
    Pi,
    Deepseek,
    Antigravity,
    Devin,
}

/// Device-local setup draft. Only a reviewed source selection can authorize a capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OnboardingChoices {
    pub kinds: BTreeSet<DataKind>,
    pub agent_tools: BTreeSet<AgentTool>,
    pub read_git: bool,
}
impl OnboardingChoices {
    pub fn capture_policy(self) -> Result<CapturePolicy, LastActiveKind> {
        let agent = self.kinds.contains(&DataKind::AgentHistory);
        if self.kinds.is_empty() {
            return Err(LastActiveKind);
        }
        // Browsing is the initial active kind. Agent-only setup turns browsing off after
        // the reviewed first save starts. Until then it has no selected browser profiles.
        Ok(CapturePolicy {
            // Leaving Agent conversations unticked at setup is not turning them off: the
            // card is unticked by default when no tool is found, and the home page offers
            // them later. So this device has made no Agent choice, and conversations a move
            // file brings in are paused (readable, not backed up), not hidden
            // (data-spaces.md, the move-file check). Only an explicit turn-off sets it.
            explicitly_off: false,
            // The tools are a choice only when Agent conversations are chosen. The draft keeps
            // them for a resumed setup either way, but a setup without Agent leaves no tool choice
            // behind, so turning Agent on later starts from the enable dialog's defaults.
            empty_tools_chosen: agent && self.agent_tools.is_empty(),
            enabled_tools: if agent { self.agent_tools } else { BTreeSet::new() },
            read_git: self.read_git,
            ..Default::default()
        })
    }
}

impl AgentTool {
    pub const ALL: [Self; 6] =
        [Self::ClaudeCode, Self::Codex, Self::Pi, Self::Deepseek, Self::Antigravity, Self::Devin];
    /// Desktop grants cover the supported native formats.
    pub fn harness(self) -> agent_history::Harness {
        match self {
            Self::ClaudeCode => agent_history::Harness::ClaudeCode,
            Self::Codex => agent_history::Harness::Codex,
            Self::Pi => agent_history::Harness::Pi,
            Self::Devin => agent_history::Harness::Devin,
            Self::Antigravity => agent_history::Harness::Antigravity,
            Self::Deepseek => agent_history::Harness::Deepseek,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapturePolicy {
    pub browsing: KindState,
    pub agent_history: KindState,
    pub enabled_tools: BTreeSet<AgentTool>,
    pub read_git: bool,
    /// Off can also be the default on a device that has never managed this kind.
    #[serde(default, skip_serializing_if = "is_false")]
    pub explicitly_off: bool,
    /// An empty checklist can be an intentional preference.
    #[serde(default, skip_serializing_if = "is_false")]
    pub empty_tools_chosen: bool,
    /// Only this device control grants access to the immutable evidence descriptor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection_ref: Option<String>,
    /// Consumed after the matching evidence run has been committed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_first_save: Option<String>,
}

impl Default for CapturePolicy {
    fn default() -> Self {
        Self {
            browsing: KindState::On,
            agent_history: KindState::Off,
            enabled_tools: BTreeSet::new(),
            read_git: true,
            explicitly_off: false,
            empty_tools_chosen: false,
            selection_ref: None,
            pending_first_save: None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("last-active-kind")]
pub struct LastActiveKind;

impl CapturePolicy {
    /// Compare the actual choices across windows and restarts.
    pub fn token(&self) -> String {
        hex::encode(Sha256::digest(
            serde_json::to_vec(&Self { pending_first_save: None, ..self.clone() })
                .expect("capture policy is JSON"),
        ))
    }

    /// Shared invariant for interactive changes, decoding a live control, and publishing any copy.
    pub fn validate(&self) -> Result<(), LastActiveKind> {
        if self.browsing == KindState::On || self.agent_history == KindState::On {
            Ok(())
        } else {
            Err(LastActiveKind)
        }
    }

    /// Only an explicitly scoped manual request can use a paused kind.
    pub fn backup_skip_reason(&self, kind: DataKind, manual_kind: bool) -> Option<&'static str> {
        match self.state(kind) {
            KindState::Off => Some("kind-off"),
            KindState::Paused if !manual_kind => Some("kind-paused"),
            _ => None,
        }
    }

    pub fn state(&self, kind: DataKind) -> KindState {
        match kind {
            DataKind::Browsing => self.browsing,
            DataKind::AgentHistory => self.agent_history,
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl CapturePolicy {
    /// Older off controls with a selection retain the privacy of an earlier disable.
    pub fn agent_state_if_present(&self, has_transcripts: bool) -> KindState {
        if self.agent_history == KindState::Off
            && !self.explicitly_off
            && self.selection_ref.is_none()
            && has_transcripts
        {
            KindState::Paused
        } else {
            self.agent_history
        }
    }

    pub fn tools_chosen(&self) -> bool {
        self.empty_tools_chosen || !self.enabled_tools.is_empty() || self.selection_ref.is_some()
    }
}

/// Dismissal belongs to the device that displayed the hint.
#[derive(
    Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, PartialOrd, Ord,
)]
#[serde(rename_all = "kebab-case")]
pub enum AgentHint {
    Intro,
    AutoDelete,
}

#[cfg(test)]
mod tests {
    use super::AgentTool;

    /// A tool the settings can switch on must be one the library previews and checks,
    /// and the other way round; otherwise turning it on fails or skips its folders.
    #[test]
    fn settings_tools_are_the_desktop_formats() {
        let tools: Vec<_> = AgentTool::ALL.iter().map(|tool| tool.harness()).collect();
        assert_eq!(tools, agent_history::Harness::DESKTOP);
    }
}
