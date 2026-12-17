//! Pair the two rollout representations of submitted input within the bounded turn queue.
use super::pairing::{Input, PASSES, Pass, withhold};
use super::replay::{Replay, Survey};
use super::*;

pub(in super::super) enum Producer {
    Model(Images),
    Labeled { images: Images, fallback: Vec<usize>, media: bool },
    Ui(Images),
}

impl Producer {
    pub(super) fn is_ui(&self) -> bool {
        matches!(self, Self::Ui(_))
    }
    pub(super) fn image_bytes(&self) -> usize {
        match self {
            Self::Labeled { images, fallback, .. } => {
                images.heap_bytes() + fallback.capacity() * size_of::<usize>()
            }
            Self::Model(images) | Self::Ui(images) => images.heap_bytes(),
        }
    }
}

const MAX_BYTES: usize = 16 * 1024 * 1024;
#[derive(Default)]
pub(in super::super) struct UserInputs {
    pending: Vec<Input>,
    turn: u64,
    bytes: usize,
    has_ui: bool,
    survey: Option<Survey>,
    limited: bool,
}
impl UserInputs {
    pub(super) const MAX_PENDING: usize = 256;
    fn fits(&self, bytes: usize) -> bool {
        self.bytes + bytes <= MAX_BYTES && self.pending.len() < Self::MAX_PENDING
    }

    pub fn push(
        &mut self,
        producer: Producer,
        row: RecordInterpretation,
        replay: &mut Replay<'_>,
        emit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        if self.survey.as_ref().is_some_and(|s| s.complete && !s.has_ui) {
            return emit(row);
        }
        let input = Input::new(self.turn, producer, row);
        self.has_ui |= input.producer.is_ui();
        if self.survey.is_none() && !self.fits(input.bytes()) {
            let survey = if self.has_ui { Survey::known_ui() } else { Survey::read(replay)? };
            self.has_ui = survey.has_ui;
            self.survey = Some(survey);
            let current = self.turn;
            let prefix = std::mem::take(&mut self.pending);
            self.bytes = 0;
            for old in prefix {
                if self.turn != old.turn {
                    self.flush(true, emit)?;
                    self.turn = old.turn;
                }
                self.buffer(old, emit)?;
            }
            if self.turn != current {
                self.flush(true, emit)?;
                self.turn = current;
            }
        }
        self.buffer(input, emit)
    }

    fn buffer(
        &mut self,
        mut input: Input,
        emit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        if let Some(survey) = &self.survey {
            if !survey.has_ui {
                if !survey.complete {
                    input.prepare(Pass::ExplicitText);
                    input.unpaired(false, false, false);
                }
                return emit(input.row);
            }
            if matches!(input.producer, Producer::Model(_)) && !survey.can_pair(input.key) {
                withhold(&mut input.row, true);
                return emit(input.row);
            }
            if self.limited || !self.fits(input.bytes()) {
                // Real turns stay far below this: a prompt is bounded by the model's context.
                // The UI copies keep the person's words; the model copies are left out.
                self.limited = true;
                self.bytes = 0;
                for old in std::mem::take(&mut self.pending).into_iter().chain([input]) {
                    let mut row = old.row;
                    if !old.producer.is_ui() {
                        withhold(&mut row, true);
                        row.outcome = Outcome::ResourceLimited;
                    }
                    emit(row)?;
                }
                return Ok(());
            }
        }
        self.bytes += input.bytes();
        self.pending.push(input);
        Ok(())
    }

    pub fn next_turn(
        &mut self,
        emit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        if self.has_ui || self.survey.is_some() {
            self.flush(true, emit)?;
        }
        self.limited = false;
        self.turn += 1;
        Ok(())
    }

    pub fn finish(
        &mut self,
        complete: bool,
        emit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        self.flush(complete, emit)
    }

    fn flush(
        &mut self,
        complete: bool,
        emit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        self.bytes = 0;
        let mut rows = std::mem::take(&mut self.pending);
        if rows.is_empty() {
            return Ok(());
        }
        {
            let mut matched = vec![false; rows.len()];
            for pass in PASSES {
                if pass == Pass::ExplicitText && !self.has_ui && complete {
                    continue;
                }
                for i in 0..rows.len() {
                    if matched[i] || !rows[i].prepare(pass) {
                        continue;
                    }
                    for j in 0..rows.len() {
                        if matched[j] || !rows[j].producer.is_ui() {
                            continue;
                        }
                        let (head, tail) = rows.split_at_mut(i.max(j));
                        let (model, ui) = if i < j {
                            (&mut head[i], &mut tail[0])
                        } else {
                            (&mut tail[0], &mut head[j])
                        };
                        if model.pair(ui, pass) {
                            matched[i] = true;
                            matched[j] = true;
                            break;
                        }
                    }
                }
            }
            let unclaimed = rows
                .iter()
                .zip(&matched)
                .filter(|(r, m)| r.producer.is_ui() && !**m)
                .map(|(r, _)| r.turn)
                .collect::<std::collections::BTreeSet<_>>();
            for (row, paired) in rows.iter_mut().zip(matched) {
                if !paired {
                    row.unpaired(self.has_ui, unclaimed.contains(&row.turn), complete);
                }
            }
        }
        for input in rows {
            emit(input.row)?;
        }
        Ok(())
    }
}
