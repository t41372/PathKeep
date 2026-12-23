//! Record-local numbers are the join key between a Records preview and Find.
//! Find still visits the display positions in order, including cold tool text.
use super::expression::Match;
use crate::read_model::publication::authored::DisplaySpan;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Occurrences {
    // Only records with gaps need a map. In all other records evidence
    // either has no authored matches or adds matches after all of them.
    mixed: HashMap<(i64, i64), Vec<Region>>,
}
pub(super) struct Region {
    pub location: DisplaySpan,
    pub length: usize,
}
impl Occurrences {
    pub fn remember(
        &mut self,
        projection: i64,
        ordinal: i64,
        spans: impl Iterator<Item = Region> + Clone,
    ) {
        if spans
            .clone()
            .enumerate()
            .any(|(i, s)| s.location.part != i || s.location.bytes != s.length)
        {
            self.mixed.insert((projection, ordinal), spans.collect());
        }
    }
    pub fn numbers(&mut self, projection: i64, ordinal: i64, hits: &[Match]) -> Option<Vec<usize>> {
        let spans = self.mixed.remove(&(projection, ordinal))?;
        // Number the authored hits first. Tool-only hits then get unique
        // numbers without changing the reader's display order or position keys.
        let mut numbers = vec![usize::MAX; hits.len()];
        let mut count = 0;
        for (i, m) in hits.iter().enumerate() {
            if spans.iter().any(|s| {
                let loc = s.location;
                loc.part == m.part
                    && loc.offset <= m.range.start
                    && m.range.end <= loc.offset + s.length
            }) {
                numbers[i] = count;
                count += 1;
            }
        }
        for n in &mut numbers {
            if *n == usize::MAX {
                *n = count;
                count += 1;
            }
        }
        Some(numbers)
    }
}
