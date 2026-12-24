//! Resolve the plan against a segment. Prefix expansions are streamed into
//! packed positions, never a Boolean clause or an open cursor per expansion.
use super::{
    evaluator::{Evaluator, Position},
    index::{self, Opened},
    plan::Plan,
    prune,
    rank::Proof,
};
use crate::{Error, Result};
use tantivy::{
    DocId, DocSet, SegmentReader, TERMINATED, Term,
    postings::{Postings, SegmentPostings},
    schema::{Field, IndexRecordOption},
};
use vault_store::CancelToken;

const POSITIONS: IndexRecordOption = IndexRecordOption::WithFreqsAndPositions;

enum Cursor {
    Word(Box<SegmentPostings>),
    Expanded { pairs: Vec<(DocId, u32)>, at: usize },
}
struct Input {
    cursor: Cursor,
    slot: usize,
    field: usize,
    exact: bool,
}
impl Input {
    fn doc(&self) -> DocId {
        match &self.cursor {
            Cursor::Word(p) => p.doc(),
            Cursor::Expanded { pairs, at } => pairs.get(*at).map_or(TERMINATED, |p| p.0),
        }
    }
    fn take(&mut self, doc: DocId, eval: &mut Evaluator, buffer: &mut Vec<u32>) {
        let positions = &mut eval.lists[self.slot];
        match &mut self.cursor {
            Cursor::Word(p) => {
                p.positions(buffer);
                positions
                    .extend(buffer.iter().map(|&word| Position::new(self.field, word, self.exact)));
                p.advance();
            }
            Cursor::Expanded { pairs, at } => {
                while let Some(&(d, word)) = pairs.get(*at)
                    && d == doc
                {
                    positions.push(Position::new(self.field, word, false));
                    *at += 1;
                }
            }
        }
    }
}

fn inputs(
    segment: &SegmentReader,
    opened: &Opened,
    fields: &[Field],
    plan: &Plan,
    pulse: &mut impl FnMut() -> Result<()>,
) -> Result<Vec<Input>> {
    let Some(selected) = prune::select(segment, opened, fields, plan, &mut *pulse)? else {
        return Ok(vec![]);
    };
    let mut inputs = vec![];
    let mut buffer = vec![];
    for (field, &f) in fields.iter().enumerate() {
        let inv = index::checked(segment.inverted_index(f), &opened.directory)?;
        for (slot, keys) in selected.keys.iter().enumerate() {
            if !selected.needed[field][slot] {
                continue;
            }
            let mut extra = vec![];
            for lookup in keys {
                let exact = lookup.exact;
                let t = Term::from_field_text(f, &lookup.spelling);
                if let Some(p) = inv.read_postings(&t, POSITIONS)? {
                    inputs.push(Input { cursor: Cursor::Word(Box::new(p)), field, slot, exact });
                }
                if !lookup.prefix {
                    continue;
                }
                let mut stream = inv
                    .terms()
                    .range()
                    .gt(lookup.spelling.as_bytes())
                    .lt(lookup.end())
                    .into_stream()?;
                while stream.advance() {
                    pulse()?;
                    let mut list = inv.read_postings_from_terminfo(stream.value(), POSITIONS)?;
                    while list.doc() != TERMINATED {
                        if extra.len() % 4096 == 0 {
                            pulse()?;
                        }
                        list.positions(&mut buffer);
                        extra.extend(buffer.iter().map(|&word| (list.doc(), word)));
                        list.advance();
                    }
                }
            }
            if !extra.is_empty() {
                extra.sort_unstable();
                inputs.push(Input {
                    cursor: Cursor::Expanded { pairs: extra, at: 0 },
                    field,
                    slot,
                    exact: false,
                });
            }
        }
    }
    Ok(inputs)
}

/// Emit each live record exactly once. Titles use the same walk over their
/// separate field. Neither ordering nor a page boundary can limit this walk.
pub(super) fn walk(
    segment: &SegmentReader,
    opened: &Opened,
    fields: &[Field],
    plan: &Plan,
    cancel: &CancelToken,
    mut progress: impl FnMut() -> Result<()>,
    mut found: impl FnMut(DocId, u64, bool, &Proof) -> Result<()>,
) -> Result<()> {
    let mut pulse = || {
        cancel.check().map_err(|_| Error::Cancelled)?;
        progress()
    };
    let mut inputs = inputs(segment, opened, fields, plan, &mut pulse)?;
    let mut eval = Evaluator::new(plan);
    let mut buffer = vec![];
    let mut steps = 0;
    loop {
        let doc = inputs.iter().map(Input::doc).min().unwrap_or(TERMINATED);
        if doc == TERMINATED {
            break;
        }
        if steps % 4096 == 0 {
            pulse()?;
        }
        steps += 1;
        eval.clear();
        for input in &mut inputs {
            if input.doc() == doc {
                input.take(doc, &mut eval, &mut buffer);
            }
        }
        if !segment.is_deleted(doc) {
            let hits = eval.evaluate(plan);
            if !hits.is_empty() {
                let count = hits.len() as u64;
                let exact = hits.iter().any(|h| h.exact);
                found(doc, count, exact, &eval.proof)?;
            }
        }
    }
    index::checked(Ok(()), &opened.directory)
}
