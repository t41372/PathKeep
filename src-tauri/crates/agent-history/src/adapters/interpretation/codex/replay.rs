//! Look ahead in the same evidence when a rollout exhausts the pending budget before a UI copy.
//! A proven negative can release a legacy model input. A possible match still needs pairing.
use super::super::{Outcome, RecordInterpretation};
use super::{Producer, UserInputs, classify};
use crate::{Result, read_model::RecordVisitor};

pub(crate) type Replay<'a> = dyn FnMut(&mut RecordVisitor<'_>) -> Result<bool> + 'a;

pub(crate) fn unavailable(_: &mut RecordVisitor<'_>) -> Result<bool> {
    Err(crate::Error::Unsupported(
        "Codex input exceeds the streaming pairing budget; use CodexAdapter::parse_replayable"
            .into(),
    ))
}

#[derive(Default)]
pub(super) struct Survey {
    pub complete: bool,
    pub has_ui: bool,
    // Saturation only disables this shortcut. Pairing still checks the actual messages.
    keys: Option<std::collections::BTreeSet<[u8; 32]>>,
}

impl Survey {
    pub fn known_ui() -> Self {
        Self { has_ui: true, ..Default::default() }
    }

    pub fn read(replay: &mut Replay<'_>) -> Result<Self> {
        let mut survey = Self { keys: Some(Default::default()), ..Default::default() };
        let mut header = None;
        survey.complete = replay(&mut |loc, ctx, value| {
            let Some(v) = value else { return Ok(()) };
            let p = &v["payload"];
            if v["type"] == "session_meta" && header.is_none() {
                header = Some(supports_inputs(p));
            }
            if header == Some(false) || v["type"] != "event_msg" {
                return Ok(());
            }
            let mut row = RecordInterpretation::new(loc, ctx, Outcome::Understood);
            if let Some(Producer::Ui(_)) = classify(&mut row, v, false) {
                survey.has_ui = true;
                if let Some(keys) = &mut survey.keys
                    && let Some(key) = super::pairing::fingerprint(&row)
                {
                    keys.insert(key);
                    if keys.len() > UserInputs::MAX_PENDING {
                        survey.keys = None;
                    }
                }
            }
            Ok(())
        })?;
        Ok(survey)
    }

    pub fn can_pair(&self, key: Option<[u8; 32]>) -> bool {
        self.keys.as_ref().is_none_or(|keys| key.is_none_or(|k| keys.contains(&k)))
    }
}

fn supports_inputs(p: &serde_json::Value) -> bool {
    let header = super::RolloutHeader::read(p);
    header.supported && !header.child
}
