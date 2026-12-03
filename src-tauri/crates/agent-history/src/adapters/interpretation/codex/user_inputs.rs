//! Pair the two rollout representations of submitted input within the bounded turn queue.
use super::*;
use crate::adapters::codex::input_files::InputFile;
use sha2::{Digest, Sha256};

pub(in super::super) enum Producer {
    Model(Images),
    Labeled { images: Images, fallback: Vec<usize>, media: bool },
    Ui(Images),
}

impl Producer {
    fn is_ui(&self) -> bool {
        matches!(self, Self::Ui(_))
    }
    fn image_bytes(&self) -> usize {
        match self {
            Self::Labeled { images, fallback, .. } => {
                images.heap_bytes() + fallback.capacity() * size_of::<usize>()
            }
            Self::Model(images) | Self::Ui(images) => images.heap_bytes(),
        }
    }
}

#[derive(Default)]
pub(in super::super) struct UserInputs {
    pending: Vec<(u64, Producer, RecordInterpretation)>,
    turn: u64,
    bytes: usize,
    limited: bool,
    has_ui: bool,
}

impl UserInputs {
    pub fn push(
        &mut self,
        producer: Producer,
        mut row: RecordInterpretation,
        emit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        self.has_ui |= producer.is_ui();
        // The pending queue owns classified spans, not the rollout's base64 images.
        self.bytes += row.codex_input_files.capacity() * size_of::<InputFile>()
            + row.codex_input_files.iter().map(|f| f.path.capacity()).sum::<usize>()
            + producer.image_bytes()
            + row.parts.capacity() * std::mem::size_of::<AuthoredPart>()
            + row.parts.iter().filter_map(|p| p.text.as_ref()).map(String::capacity).sum::<usize>();
        if self.bytes > 16 * 1024 * 1024 || self.pending.len() >= 256 {
            self.limited = true;
        }
        if self.limited {
            for (_, p, mut r) in self.pending.drain(..) {
                if !p.is_ui() {
                    withhold(&mut r, true);
                    r.outcome = Outcome::ResourceLimited;
                }
                emit(r)?;
            }
            if !producer.is_ui() {
                withhold(&mut row, true);
                row.outcome = Outcome::ResourceLimited;
            }
            return emit(row);
        }
        self.pending.push((self.turn, producer, row));
        Ok(())
    }
    pub fn next_turn(
        &mut self,
        emit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        self.turn += 1;
        // Until a UI producer is observed, response-only rollouts and a preamble
        // of injected model input are indistinguishable. EOF settles that case.
        if self.has_ui || self.limited {
            let has_ui = self.has_ui;
            self.finish(true, emit)?;
            self.has_ui = has_ui;
        }
        Ok(())
    }

    pub fn finish(
        &mut self,
        complete: bool,
        emit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        let mut turn = std::mem::take(self);
        // Match each native message at most once. The queue has a fixed upper bound.
        let fingerprints: Vec<_> =
            turn.pending.iter().map(|(_, _, row)| fingerprint(row)).collect();
        let mut matched = vec![false; turn.pending.len()];
        for i in 0..turn.pending.len() {
            let (turn_id, producer, model) = &turn.pending[i];
            if producer.is_ui() {
                continue;
            }
            let counterpart = turn.pending.iter().enumerate().position(|(j, (other_turn, p, ui))| {
                p.is_ui() && turn_id == other_turn && !matched[j]
                    && fingerprints[i] == fingerprints[j]
                    && (fingerprints[i].is_some() || model.media_only_prompt && ui.media_only_prompt
                        && matches!((producer, p),(Producer::Labeled {images,..}, Producer::Ui(other)) if images.pair(other).is_some()))
            });
            if let Some(j) = counterpart {
                matched[i] = true;
                matched[j] = true;
                turn.keep_model_copy(i, j);
            }
        }
        for i in 0..turn.pending.len() {
            let (turn_id, Producer::Labeled { images, .. }, _) = &turn.pending[i] else { continue };
            let Some(prepared_text) = images.prepared_text else { continue };
            if matched[i] {
                continue;
            }
            // A local read error occupies a text slot only on the model side.
            // Verify the surviving words and the ordered images. Other events
            // can be written between the two copies while the turn is active.
            let counterpart = turn.pending.iter().enumerate().skip(i + 1).find_map(
                |(j, (other, producer, _))| {
                    let Producer::Ui(ui) = producer else { return None };
                    if turn_id != other || matched[j] || Some(prepared_text) != fingerprints[j] {
                        return None;
                    }
                    images.pair(ui).map(|local_images| (j, local_images))
                },
            );
            if let Some((j, local_images)) = counterpart {
                matched[i] = true;
                matched[j] = true;
                let ((_, _, model), (_, _, ui)) = paired_rows(&mut turn.pending, i, j);
                ui.codex_input_files.retain(|file| {
                    file.image_slot.is_none_or(|slot| {
                        local_images.binary_search_by_key(&slot, |(position, _)| *position).is_err()
                    })
                });
                model.user_mirror = Some((
                    ui.locator.ordinal.0,
                    local_images.into_iter().map(|(_, index)| index).collect(),
                ));
                withhold(model, false);
            }
        }
        if turn.has_ui || !complete {
            for i in 0..turn.pending.len() {
                let (turn_id, Producer::Labeled { fallback, media, .. }, row) =
                    &mut turn.pending[i]
                else {
                    continue;
                };
                if matched[i] || fallback.is_empty() {
                    continue;
                }
                for part in &mut row.parts {
                    if fallback.binary_search(&part.number).is_ok() {
                        part.class = Cold;
                        part.text = None;
                    }
                }
                if row.outcome == Outcome::Understood {
                    row.outcome = Outcome::Opaque;
                }
                row.media_only_prompt = *media
                    && !row.parts.iter().any(|p| p.text.as_ref().is_some_and(|s| !s.is_empty()));
                let turn_id = *turn_id;
                if let Some(key) = fingerprint(row)
                    && let Some(j) = turn.pending.iter().enumerate().position(|(j, (t, p, _))| {
                        *t == turn_id && p.is_ui() && !matched[j] && fingerprints[j] == Some(key)
                    })
                {
                    matched[i] = true;
                    matched[j] = true;
                    turn.keep_model_copy(i, j);
                }
            }
        }
        for i in 0..turn.pending.len() {
            let (turn_id, producer, _) = &turn.pending[i];
            if matched[i] || producer.is_ui() {
                continue;
            }
            let uncertain = match producer {
                Producer::Model(_) => turn.has_ui,
                Producer::Labeled { .. } => turn
                    .pending
                    .iter()
                    .enumerate()
                    .any(|(j, (t, p, _))| t == turn_id && p.is_ui() && !matched[j]),
                Producer::Ui(_) => unreachable!(),
            };
            if uncertain || !complete {
                withhold(&mut turn.pending[i].2, true);
            }
        }
        for (_, _, row) in turn.pending {
            emit(row)?;
        }
        Ok(())
    }
    fn keep_model_copy(&mut self, model_index: usize, ui_index: usize) {
        let ((_, producer, model), (_, _, ui)) =
            paired_rows(&mut self.pending, model_index, ui_index);
        let has_local_image = ui.codex_input_files.iter().any(|file| file.image_slot.is_some());
        let images = match producer {
            Producer::Model(images) | Producer::Labeled { images, .. } => images,
            Producer::Ui(_) => unreachable!(),
        };
        images.answer_input_files(&mut ui.codex_input_files);
        if matches!(producer, Producer::Labeled { .. }) || has_local_image {
            ui.user_mirror = Some((model.locator.ordinal.0, Vec::new()));
        }
        withhold(ui, false);
    }
}

/// A text match is independent of which producer was recorded first.
fn paired_rows<T>(rows: &mut [T], model: usize, ui: usize) -> (&mut T, &mut T) {
    let (before, after) = rows.split_at_mut(model.max(ui));
    if model < ui { (&mut before[model], &mut after[0]) } else { (&mut after[0], &mut before[ui]) }
}

fn withhold(row: &mut RecordInterpretation, uncertain: bool) {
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
fn fingerprint(row: &RecordInterpretation) -> Option<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut texts = row.parts.iter().filter(|p| p.class == User).filter_map(|p| p.text.as_deref());
    hash.update(texts.next()?.as_bytes());
    for text in texts {
        hash.update(text.as_bytes());
    }
    Some(hash.finalize().into())
}
