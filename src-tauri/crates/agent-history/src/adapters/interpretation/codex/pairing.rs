//! The same occurrence, provenance and attachment rules serve buffered turns and evidence replay.
use super::super::{
    AuthoredClass::{Cold, User},
    Outcome, RecordInterpretation,
};
use super::Producer;
use sha2::{Digest, Sha256};

pub(super) struct Input {
    pub turn: u64,
    pub producer: Producer,
    pub row: RecordInterpretation,
    pub key: Option<[u8; 32]>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pass {
    Exact,
    PreparedImage,
    ExplicitText,
}
pub(super) const PASSES: [Pass; 3] = [Pass::Exact, Pass::PreparedImage, Pass::ExplicitText];

impl Input {
    pub fn new(turn: u64, producer: Producer, row: RecordInterpretation) -> Self {
        let key = fingerprint(&row);
        Self { turn, producer, row, key }
    }
    pub fn bytes(&self) -> usize {
        use crate::adapters::codex::input_files::InputFile;
        let row = &self.row;
        row.codex_input_files.capacity() * size_of::<InputFile>()
            + row.codex_input_files.iter().map(|f| f.path.capacity()).sum::<usize>()
            + self.producer.image_bytes()
            + row.parts.capacity() * size_of::<super::AuthoredPart>()
            + row.parts.iter().filter_map(|p| p.text.as_ref()).map(String::capacity).sum::<usize>()
    }
    pub fn prepare(&mut self, pass: Pass) -> bool {
        match (&self.producer, pass) {
            (Producer::Ui(_), _) => false,
            (_, Pass::Exact) => true,
            (Producer::Labeled { images, .. }, Pass::PreparedImage) => {
                images.prepared_text.is_some()
            }
            (Producer::Labeled { fallback, media, .. }, Pass::ExplicitText)
                if !fallback.is_empty() =>
            {
                for part in &mut self.row.parts {
                    if fallback.binary_search(&part.number).is_ok() {
                        part.class = Cold;
                        part.text = None;
                    }
                }
                if self.row.outcome == Outcome::Understood {
                    self.row.outcome = Outcome::Opaque;
                }
                self.row.media_only_prompt = *media
                    && !self
                        .row
                        .parts
                        .iter()
                        .any(|p| p.text.as_ref().is_some_and(|s| !s.is_empty()));
                self.key = fingerprint(&self.row);
                true
            }
            _ => false,
        }
    }
    /// Try this UI copy in native order. Only a confirmed pair changes either record.
    pub fn pair(&mut self, ui: &mut Self, pass: Pass) -> bool {
        let Producer::Ui(shown) = &ui.producer else { return false };
        if self.turn != ui.turn {
            return false;
        }
        let images = match &self.producer {
            Producer::Model(i) | Producer::Labeled { images: i, .. } => i,
            Producer::Ui(_) => return false,
        };
        if pass == Pass::PreparedImage {
            if self.row.locator.ordinal.0 >= ui.row.locator.ordinal.0
                || images.prepared_text != ui.key
            {
                return false;
            }
            let Some(local) = images.pair(shown) else { return false };
            ui.row.codex_input_files.retain(|f| {
                f.image_slot
                    .is_none_or(|slot| local.binary_search_by_key(&slot, |(pos, _)| *pos).is_err())
            });
            self.row.user_mirror =
                Some((ui.row.locator.ordinal.0, local.into_iter().map(|(_, idx)| idx).collect()));
            withhold(&mut self.row, false);
        } else {
            if self.key != ui.key {
                return false;
            }
            if self.key.is_none()
                && !(pass == Pass::Exact
                    && self.row.media_only_prompt
                    && ui.row.media_only_prompt
                    && matches!(self.producer, Producer::Labeled { .. })
                    && images.pair(shown).is_some())
            {
                return false;
            }
            let local = ui.row.codex_input_files.iter().any(|f| f.image_slot.is_some());
            images.answer_input_files(&mut ui.row.codex_input_files);
            if matches!(self.producer, Producer::Labeled { .. }) || local {
                ui.row.user_mirror = Some((self.row.locator.ordinal.0, Vec::new()));
            }
            withhold(&mut ui.row, false);
        }
        true
    }
    pub fn unpaired(&mut self, has_ui: bool, unmatched_ui: bool, complete: bool) {
        let uncertain = match self.producer {
            Producer::Model(_) => has_ui,
            Producer::Labeled { .. } => unmatched_ui,
            Producer::Ui(_) => return,
        };
        if uncertain || !complete {
            withhold(&mut self.row, true);
        }
    }
}
pub(super) fn withhold(row: &mut RecordInterpretation, uncertain: bool) {
    if uncertain && row.media_only_prompt && row.outcome == Outcome::Understood {
        row.outcome = Outcome::Opaque;
    }
    row.media_only_prompt = false;
    for p in &mut row.parts {
        if p.class == User {
            p.class = Cold;
            p.text = None;
            if uncertain {
                row.outcome = Outcome::Opaque;
            }
        }
    }
}

/// Legacy user_message flattens text inputs with no separator. IDs on the
/// UI and model representations are independently generated.
pub(super) fn fingerprint(row: &RecordInterpretation) -> Option<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut texts = row.parts.iter().filter(|p| p.class == User).filter_map(|p| p.text.as_deref());
    hash.update(texts.next()?.as_bytes());
    for text in texts {
        hash.update(text.as_bytes());
    }
    Some(hash.finalize().into())
}
