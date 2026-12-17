//! Responsibilities: find the indexed words within a few edits of a typo target, as proof
//! that a page matches the target without reading the page.
//! Not responsible for: what a typo search accepts (vault-core decides and verifies the rest)
//! or scoring: a proof scores nothing.
//! Failure modes: a prefix passes for a whole word; a word further than the edits passes; a
//! hashed long word, or a prefix with non-ASCII letters, passes; a prefix shorter than the
//! owner allows passes; building an automaton per search costs more than the walk it saves.
//! Tests: tests/near.rs.
use levenshtein_automata::{DFA, Distance, LevenshteinAutomatonBuilder, SINK_STATE};
use std::sync::{Arc, OnceLock};
use tantivy::query::{
    AutomatonWeight, BooleanQuery, ConstScoreQuery, EnableScoring, Query, Weight,
};
use tantivy::schema::Field;
use tantivy_fst::Automaton;

/// The largest distance a proof supports. Automata for three and more edits take seconds and
/// hundreds of megabytes to build; those targets are verified page by page.
pub(crate) const MAX_DISTANCE: u8 = 2;

fn builder(distance: u8) -> &'static LevenshteinAutomatonBuilder {
    static BUILDERS: [OnceLock<LevenshteinAutomatonBuilder>; MAX_DISTANCE as usize + 1] =
        [const { OnceLock::new() }; MAX_DISTANCE as usize + 1];
    BUILDERS[distance as usize].get_or_init(|| LevenshteinAutomatonBuilder::new(distance, false))
}

/// Indexed terms of one kind within the distance: whole words (`=r…`) or prefixes (`^r…`,
/// `analyzer::indexed_token`). Hashed long words (`=h…`) never match. A prefix must be ASCII
/// and at least `min_chars` long.
struct Terms {
    dfa: DFA,
    kind: u8,
    prefix_min_chars: Option<usize>,
}

#[derive(Clone)]
enum State {
    Kind,
    Raw,
    Text { dfa: u32, chars: usize },
    Dead,
}

impl Automaton for Terms {
    type State = State;
    fn start(&self) -> State {
        State::Kind
    }
    fn is_match(&self, state: &State) -> bool {
        match state {
            State::Text { dfa, chars } => {
                matches!(self.dfa.distance(*dfa), Distance::Exact(_))
                    && self.prefix_min_chars.is_none_or(|min| *chars >= min)
            }
            _ => false,
        }
    }
    fn can_match(&self, state: &State) -> bool {
        match state {
            State::Dead => false,
            State::Text { dfa, .. } => *dfa != SINK_STATE,
            State::Kind | State::Raw => true,
        }
    }
    fn accept(&self, state: &State, byte: u8) -> State {
        match *state {
            State::Kind if byte == self.kind => State::Raw,
            State::Raw if byte == b'r' => State::Text { dfa: self.dfa.initial_state(), chars: 0 },
            State::Text { dfa, chars } if self.prefix_min_chars.is_none() || byte.is_ascii() => {
                State::Text {
                    dfa: self.dfa.transition(dfa, byte),
                    chars: chars + usize::from(byte & 0xC0 != 0x80),
                }
            }
            _ => State::Dead,
        }
    }
}

#[derive(Clone)]
struct TermsQuery {
    field: Field,
    terms: Arc<Terms>,
}
impl std::fmt::Debug for TermsQuery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TermsQuery").field("field", &self.field).finish_non_exhaustive()
    }
}
impl Query for TermsQuery {
    fn weight(&self, _: EnableScoring<'_>) -> tantivy::Result<Box<dyn Weight>> {
        Ok(Box::new(AutomatonWeight::<Terms>::new(self.field, self.terms.clone())))
    }
}

/// Pages with a word in `fields` within `distance` edits of `text`, or, when
/// `prefix_min_chars` is set, with a word starting with an ASCII prefix of that many letters or
/// more within the edits. Scores nothing.
pub(crate) fn query(
    fields: &[Field],
    text: &str,
    distance: u8,
    prefix_min_chars: Option<usize>,
) -> crate::Result<Box<dyn Query>> {
    if distance > MAX_DISTANCE {
        return Err(crate::Error::Input(format!("a typo proof supports {MAX_DISTANCE} edits")));
    }
    let build = |kind, prefix_min_chars| {
        Arc::new(Terms { dfa: builder(distance).build_dfa(text), kind, prefix_min_chars })
    };
    let mut kinds = vec![build(b'=', None)];
    if let Some(min) = prefix_min_chars {
        kinds.push(build(b'^', Some(min)));
    }
    let clauses = fields
        .iter()
        .flat_map(|field| {
            kinds.iter().map(|terms| {
                Box::new(TermsQuery { field: *field, terms: terms.clone() }) as Box<dyn Query>
            })
        })
        .collect();
    Ok(Box::new(ConstScoreQuery::new(Box::new(BooleanQuery::union(clauses)), 0.0)))
}
