//! Shared quality and spelling evidence for one record, title or root.
//! Repetition has no weight. Activity and ordinal break ties at the caller.
use super::Spelling;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(super) type Replacement = Arc<(String, String)>;

#[derive(Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Rank {
    pub exact: bool,
    pub title: bool,
}
impl Rank {
    pub fn score(self) -> f32 {
        (2 * u8::from(self.exact) + u8::from(self.title)) as f32
    }
}

/// Only successful alternatives contribute. In particular, the dictionary
/// alone can never justify sending a spelling to a caller.
#[derive(Default)]
pub(super) struct Proof {
    pub exact: bool,
    pub used: BTreeSet<Replacement>,
}
impl Proof {
    pub fn include(&mut self, other: &Self) {
        self.exact |= other.exact;
        self.used.extend(other.used.iter().cloned());
    }
    pub fn changes(&self) -> Vec<Spelling> {
        let mut by_word = BTreeMap::<String, Vec<String>>::new();
        for pair in &self.used {
            by_word.entry(pair.0.clone()).or_default().push(pair.1.clone());
        }
        by_word.into_iter().map(|(from, to)| Spelling { from, to }).collect()
    }
}
