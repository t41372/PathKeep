//! Decide which terms can contribute before opening posting lists. A unit
//! needs all its steps in one field, but different units may use different roles.
use super::{
    index::{self, Opened},
    plan::{Plan, Unit},
    tokenizer::key,
};
use crate::Result;
use tantivy::{SegmentReader, schema::Field};

pub(super) struct Lookup {
    pub spelling: String,
    pub prefix: bool,
    pub exact: bool,
}
impl Lookup {
    pub fn end(&self) -> Vec<u8> {
        let mut end = self.spelling.as_bytes().to_vec();
        end.push(255);
        end
    }
}
pub(super) struct Selection {
    pub keys: Vec<Vec<Lookup>>,
    pub needed: Vec<Vec<bool>>,
}

fn possible(unit: &Unit, present: &[bool], needed: &mut [bool]) -> bool {
    let fits = |path: &super::plan::Path| path.terms.iter().all(|&id| present[id]);
    if !unit.steps.iter().all(|step| step.choices.iter().any(fits)) {
        return false;
    }
    for step in &unit.steps {
        for path in &step.choices {
            if fits(path) {
                for &id in &path.terms {
                    needed[id] = true;
                }
            }
        }
    }
    true
}

pub(super) fn select(
    segment: &SegmentReader,
    opened: &Opened,
    fields: &[Field],
    plan: &Plan,
    mut pulse: impl FnMut() -> Result<()>,
) -> Result<Option<Selection>> {
    let keys = plan
        .terms
        .iter()
        .map(|term| {
            let mut keys = vec![];
            term.keys(|kind, word, prefix| {
                keys.push(Lookup {
                    spelling: key(kind, word),
                    prefix,
                    exact: kind == 'r' && word == term.word,
                })
            });
            keys
        })
        .collect::<Vec<_>>();
    let mut needed = vec![];
    let mut viable = vec![false; plan.required.len()];
    for &field in fields {
        pulse()?;
        let inv = index::checked(segment.inverted_index(field), &opened.directory)?;
        let dictionary = inv.terms();
        let mut present = vec![false; keys.len()];
        for (slot, lookups) in keys.iter().enumerate() {
            for lookup in lookups {
                let literal = lookup.spelling.as_bytes();
                if dictionary.get(literal)?.is_some()
                    || lookup.prefix
                        && dictionary.range().gt(literal).lt(lookup.end()).into_stream()?.advance()
                {
                    present[slot] = true;
                    break;
                }
            }
        }
        let mut used = vec![false; keys.len()];
        for (available, group) in viable.iter_mut().zip(&plan.required) {
            for unit in group {
                *available |= possible(unit, &present, &mut used);
            }
        }
        // A negative clause can veto a record from another enabled role,
        // even if this field cannot contribute any positive hit.
        for unit in &plan.excluded {
            possible(unit, &present, &mut used);
        }
        needed.push(used);
    }
    index::checked(
        Ok(viable.into_iter().all(|b| b).then_some(Selection { keys, needed })),
        &opened.directory,
    )
}
