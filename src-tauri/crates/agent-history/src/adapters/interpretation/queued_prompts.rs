//! Pair a Claude queued prompt with a later human delivery in this physical file.
//! Only the classified prompt is buffered. Expiry and exhaustion release its user span.
use super::{AuthoredClass, RecordInterpretation};
use crate::Result;
use std::collections::VecDeque;

const WINDOW_RECORDS: u64 = 256;
const WINDOW_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub(super) struct QueuedPrompts {
    pending: VecDeque<RecordInterpretation>,
    bytes: usize,
}

impl QueuedPrompts {
    pub fn record(
        &mut self,
        mut row: RecordInterpretation,
        queued: bool,
        emit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        let ordinal = row.locator.ordinal.0;
        while self.pending.front().is_some_and(|r| ordinal - r.locator.ordinal.0 > WINDOW_RECORDS) {
            emit(self.remove(0))?;
        }
        if queued {
            let size = row.locator.length as usize;
            if size > WINDOW_BYTES {
                return emit(row);
            }
            while self.bytes + size > WINDOW_BYTES || self.pending.len() >= WINDOW_RECORDS as usize
            {
                emit(self.remove(0))?;
            }
            self.bytes += size;
            self.pending.push_back(row);
            return Ok(());
        }
        // Bound substring search as well as buffered data. Unclaimed prompts
        // survive when a very large delivery exceeds the comparison budget.
        let mut budget = WINDOW_BYTES;
        for part in &row.parts {
            if self.pending.is_empty() || budget == 0 {
                break;
            }
            if part.class == AuthoredClass::User
                && let Some(text) = part.text.as_deref()
            {
                let mut available = vec![text];
                let mut i = 0;
                while i < self.pending.len() && budget > 0 {
                    let needle =
                        self.pending[i].parts[0].text.as_deref().expect("queued human prompt");
                    if claim(&mut available, needle, &mut budget) {
                        row.delivers_queued_prompt = true;
                        let mut matched = self.remove(i);
                        matched.parts[0].text = None;
                        matched.parts[0].class = AuthoredClass::Cold;
                        emit(matched)?;
                    } else {
                        i += 1;
                    }
                }
            }
        }
        emit(row)
    }

    fn remove(&mut self, i: usize) -> RecordInterpretation {
        let row = self.pending.remove(i).expect("pending queued prompt");
        self.bytes -= row.locator.length as usize;
        row
    }

    pub fn finish(
        &mut self,
        emit: &mut dyn FnMut(RecordInterpretation) -> Result<()>,
    ) -> Result<()> {
        while !self.pending.is_empty() {
            emit(self.remove(0))?;
        }
        Ok(())
    }
}

/// Remove exactly one verbatim occurrence. Other queued prompts can claim either
/// side of that range, including another copy of the same words.
fn claim(available: &mut Vec<&str>, needle: &str, budget: &mut usize) -> bool {
    for i in 0..available.len() {
        if *budget == 0 {
            break;
        }
        *budget -= 1;
        let span = available[i];
        if span.len() < needle.len() {
            continue;
        }
        let mut end = (*budget).min(span.len());
        while !span.is_char_boundary(end) {
            end -= 1;
        }
        if let Some(start) = span[..end].find(needle) {
            let consumed = start + needle.len();
            *budget -= consumed;
            available[i] = &span[..start];
            available.insert(i + 1, &span[consumed..]);
            return true;
        }
        *budget -= end;
        if end < span.len() {
            *budget = 0;
            break;
        }
    }
    false
}
