//! Both postings and original text supply sorted positions for each query term.
//! Only this module decides whether those positions satisfy a record.
use super::plan::{Path, Plan, Unit};
use super::rank::Proof;

/// The high bits identify a role field or a source part. Tantivy leaves a
/// position gap between parts of the same field.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Position {
    pub at: u64,
    pub exact: bool,
}
impl Position {
    pub fn new(field: usize, word: u32, exact: bool) -> Self {
        Self { at: ((field as u64) << 32) | word as u64, exact }
    }
}
#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub start: u64,
    pub last: u64,
    pub exact: bool,
}

/// Reuse the buffers across a segment, including on high-frequency queries.
pub(super) struct Evaluator {
    pub lists: Vec<Vec<Position>>,
    hits: Vec<Hit>,
    pub proof: Proof,
}

impl Evaluator {
    pub fn new(plan: &Plan) -> Self {
        Self { lists: vec![vec![]; plan.terms.len()], hits: vec![], proof: Proof::default() }
    }
    pub fn clear(&mut self) {
        for list in &mut self.lists {
            list.clear();
        }
    }
    pub fn evaluate(&mut self, plan: &Plan) -> &[Hit] {
        self.hits.clear();
        self.proof.exact = true;
        self.proof.used.clear();
        for list in &mut self.lists {
            if !list.is_sorted_by_key(|p| p.at) {
                list.sort_unstable_by_key(|p| p.at);
            }
            list.dedup_by(|later, first| {
                if later.at != first.at {
                    return false;
                }
                first.exact |= later.exact;
                true
            });
        }
        for group in &plan.required {
            let before = self.hits.len();
            for unit in group {
                self.collect(unit);
            }
            self.proof.exact &= self.hits[before..].iter().any(|hit| hit.exact);
            if before == self.hits.len() {
                return &[];
            }
        }
        let positive = self.hits.len();
        for unit in &plan.excluded {
            self.collect(unit);
            if self.hits.len() > positive {
                return &[];
            }
        }
        // Several alternatives (including a compound ending and the whole
        // word) can prove the same start. Overlapping different starts survive.
        self.hits.sort_unstable_by_key(|h| (h.start, !h.exact, std::cmp::Reverse(h.last)));
        self.hits.dedup_by_key(|h| h.start);
        &self.hits
    }
    fn collect(&mut self, unit: &Unit) {
        let mut active = Vec::new();
        let mut following = Vec::new();
        for path in &unit.steps[0].choices {
            for &pos in &self.lists[path.terms[0]] {
                let Some(hit) = follow(&self.lists, path, pos) else {
                    continue;
                };
                if unit.steps.len() == 1 {
                    self.hits.push(hit);
                    if let Some(change) = &path.replacement {
                        self.proof.used.insert(change.clone());
                    }
                    continue;
                }
                // A spelling can be a prefix of another (虚拟机 / 虚拟机器).
                // Retain each possible end until the next step resolves it.
                active.clear();
                active.push((hit, path.replacement.iter().cloned().collect::<Vec<_>>()));
                for step in &unit.steps[1..] {
                    following.clear();
                    for (prior, changes) in &active {
                        for path in &step.choices {
                            let Some(first) = at(&self.lists[path.terms[0]], prior.last + 1) else {
                                continue;
                            };
                            if let Some(next) = follow(&self.lists, path, first) {
                                let mut used = changes.clone();
                                used.extend(path.replacement.iter().cloned());
                                following.push((
                                    Hit {
                                        start: prior.start,
                                        last: next.last,
                                        exact: prior.exact && next.exact,
                                    },
                                    used,
                                ));
                            }
                        }
                    }
                    following.sort_unstable_by_key(|(h, used)| (h.last, used.len(), !h.exact));
                    following.dedup_by_key(|(h, _)| h.last);
                    std::mem::swap(&mut active, &mut following);
                    if active.is_empty() {
                        break;
                    }
                }
                for (hit, used) in active.drain(..) {
                    self.hits.push(hit);
                    self.proof.used.extend(used);
                }
            }
        }
    }
}
fn at(list: &[Position], pos: u64) -> Option<Position> {
    list.binary_search_by_key(&pos, |p| p.at).ok().map(|i| list[i])
}
fn follow(lists: &[Vec<Position>], path: &Path, first: Position) -> Option<Hit> {
    let mut exact = first.exact && !path.joined;
    let mut last = first.at;
    for &term in &path.terms[1..] {
        last += 1;
        exact &= at(&lists[term], last)?.exact;
    }
    Some(Hit { start: first.at, last, exact })
}
