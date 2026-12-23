//! Generate possible corrections from the pinned whole-word dictionaries.
//! The evaluator and the selected catalog decide which ones may be disclosed.
use super::{
    Spelling,
    expression::Expression,
    index::{self, Opened},
    stream::Role,
    tokenizer::words,
};
use crate::{Archive, Result};
use levenshtein_automata::{DFA, Distance, LevenshteinAutomatonBuilder, SINK_STATE};
use std::{collections::BTreeSet, sync::OnceLock};
use tantivy::Searcher;
use tantivy_fst::Automaton;
use vault_store::Db;

struct Neighbours(DFA);
impl Automaton for Neighbours {
    type State = u32;
    fn start(&self) -> u32 {
        self.0.initial_state()
    }
    fn is_match(&self, state: &u32) -> bool {
        matches!(self.0.distance(*state), Distance::Exact(_))
    }
    fn can_match(&self, state: &u32) -> bool {
        *state != SINK_STATE
    }
    fn accept(&self, state: &u32, byte: u8) -> u32 {
        self.0.transition(*state, byte)
    }
}
impl Neighbours {
    fn new(word: &str, edits: usize) -> Self {
        static BUILDERS: [OnceLock<LevenshteinAutomatonBuilder>; 2] =
            [const { OnceLock::new() }; 2];
        let builder = BUILDERS[edits - 1]
            .get_or_init(|| LevenshteinAutomatonBuilder::new(edits as u8, false));
        Self(builder.build_dfa(&format!("r:{word}")))
    }
    fn accepts(&self, key: &[u8]) -> bool {
        let state = key.iter().fold(self.start(), |s, &b| self.accept(&s, b));
        self.is_match(&state)
    }
}

/// Each retry widens the distance only after the entire preceding attempt
/// (including effective titles) was empty in the caller's scope.
pub(super) struct Retries {
    targets: BTreeSet<(String, String)>,
    renamed: BTreeSet<String>,
    previous: Vec<Spelling>,
}
impl Retries {
    pub fn new(archive: &Archive, expr: &Expression) -> Result<Option<Self>> {
        let targets = [&expr.body.plan, &expr.title.plan]
            .into_iter()
            .flat_map(|plan| plan.targets.iter().cloned())
            .collect::<BTreeSet<_>>();
        if targets.is_empty() {
            return Ok(None);
        }
        // Renames are visible immediately, before the next index commit.
        let renamed = archive.store.read(Db::AgentHistoryReadModel, |s| {
            let mut names = BTreeSet::new();
            s.for_each("SELECT title FROM ah_user_state WHERE title IS NOT NULL", (), |r| {
                for word in words(&r.get::<String>(0)?) {
                    names.insert(word.whole);
                }
                Ok(())
            })?;
            Ok(names)
        })?;
        Ok(Some(Self { targets, renamed, previous: vec![] }))
    }

    pub fn expand(
        &mut self,
        opened: &Opened,
        searcher: &Searcher,
        roles: &[Role],
        distance: usize,
        mut pulse: impl FnMut() -> Result<()>,
    ) -> Result<Option<&[Spelling]>> {
        let mut changes = vec![];
        for (from, word) in &self.targets {
            let edits = distance.min(if word.len() < 6 { 1 } else { 2 });
            let near = Neighbours::new(word, edits);
            let mut to = BTreeSet::new();
            let mut note = |candidate: &str| {
                if candidate != word && candidate.bytes().all(|c| c.is_ascii_alphabetic()) {
                    to.insert(candidate.to_owned());
                }
            };
            for segment in searcher.segment_readers() {
                for field in roles
                    .iter()
                    .map(|r| opened.fields.readable[*r as usize])
                    .chain([opened.fields.title])
                {
                    pulse()?;
                    let inv = index::checked(segment.inverted_index(field), &opened.directory)?;
                    let mut terms = inv.terms().search(&near).into_stream()?;
                    while terms.advance() {
                        pulse()?;
                        if let Some(key) = terms.key().strip_prefix(b"r:")
                            && let Ok(candidate) = std::str::from_utf8(key)
                        {
                            note(candidate);
                        }
                    }
                }
            }
            for name in &self.renamed {
                if near.accepts(format!("r:{name}").as_bytes()) {
                    note(name);
                }
            }
            if !to.is_empty() {
                changes.push(Spelling { from: from.clone(), to: to.into_iter().collect() });
            }
        }
        index::checked(Ok(()), &opened.directory)?;
        if changes == self.previous {
            return Ok(None);
        }
        self.previous = changes;
        Ok(Some(&self.previous))
    }
}
