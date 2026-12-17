//! Responsibilities: Compile a typed AST into weighted Tantivy queries.
//! Not responsible for: Parsing text or changing normalized tokens.
//! Failure modes: Single-term prefixes fail or truncate expansion; punctuation becomes
//! syntax; phrases cross fields; exclusions and empty AND/OR change meaning; typo
//! thresholds cap recall. Tested in ast.

use crate::{Error, Result, TextField, schema::Fields};
use tantivy::Term;
use tantivy::query::{
    AllQuery, BooleanQuery, BoostQuery, ConstScoreQuery, EmptyQuery, Occur, PhraseQuery, Query,
    TermQuery,
};
use tantivy::schema::{Field, IndexRecordOption};

/// Typed normalized expressions. Empty AND is all pages; empty OR/phrase is none.
/// Prefix tokens are literal, never regex or query-parser syntax. Trigrams use a
/// caller-selected number of distinct matching Unicode grams, with no candidate cap.
#[derive(Clone, Debug)]
pub enum Ast {
    Term {
        token: String,
        field: Option<TextField>,
    },
    Prefix {
        token: String,
        field: Option<TextField>,
    },
    Phrase {
        tokens: Vec<PhraseTerm>,
        field: Option<TextField>,
    },
    Not(Box<Ast>),
    And(Vec<Ast>),
    Or(Vec<Ast>),
    Trigrams {
        text: String,
        minimum_match: usize,
    },
    /// A non-scoring candidate predicate over distinct verifier-input pairs.
    Bigrams {
        pairs: Vec<String>,
        minimum_match: usize,
    },
    /// Exact adjacent Unicode grams, for the caller-normalized compact text.
    Substring {
        text: String,
    },
    /// A page with a word in the normalized URL, title or search terms within `distance`
    /// edits of `text` (at most [`Ast::NEAR_MAX_DISTANCE`]), or, with `prefix_min_chars`, a
    /// word starting with an ASCII prefix that long or longer within the edits. Scores
    /// nothing; a proof for a typo check that would otherwise read the page.
    Near {
        text: String,
        distance: u8,
        prefix_min_chars: Option<usize>,
    },
}
/// A phrase position can require an exact token or a prefix, without string syntax.
#[derive(Clone, Debug)]
pub enum PhraseTerm {
    Exact(String),
    Prefix(String),
}
impl From<String> for PhraseTerm {
    fn from(token: String) -> Self {
        Self::Exact(token)
    }
}
impl From<&str> for PhraseTerm {
    fn from(token: &str) -> Self {
        Self::Exact(token.into())
    }
}
impl PhraseTerm {
    fn indexed(&self) -> String {
        match self {
            Self::Exact(token) => crate::analyzer::indexed_token(token, false),
            Self::Prefix(token) => crate::analyzer::indexed_token(token, true),
        }
    }
}
impl Ast {
    /// The most edits [`Ast::Near`] supports.
    pub const NEAR_MAX_DISTANCE: u8 = crate::near::MAX_DISTANCE;

    pub(crate) fn compile(&self, fields: &Fields) -> Result<Box<dyn Query>> {
        match self {
            Self::Near { text, distance, prefix_min_chars } => crate::near::query(
                &[
                    fields.text[TextField::NormalizedUrl as usize],
                    fields.text[TextField::NormalizedTitle as usize],
                    fields.text[TextField::NormalizedSearchTerms as usize],
                ],
                text,
                *distance,
                *prefix_min_chars,
            ),
            Self::Term { token, field } => across(fields, *field, |f| {
                Ok(term(f, &crate::analyzer::indexed_token(token, false)))
            }),
            Self::Prefix { token, field } => across(fields, *field, |f| {
                Ok(term(f, &crate::analyzer::indexed_token(token, true)))
            }),
            Self::Phrase { tokens, field } => across(fields, *field, |f| {
                Ok(match tokens.as_slice() {
                    [] => Box::new(EmptyQuery),
                    [token] => term(f, &token.indexed()),
                    _ => Box::new(PhraseQuery::new(
                        tokens.iter().map(|s| Term::from_field_text(f, &s.indexed())).collect(),
                    )),
                })
            }),
            Self::Not(child) => Ok(Box::new(BooleanQuery::new(vec![
                (Occur::Must, Box::new(ConstScoreQuery::new(Box::new(AllQuery), 0.0))),
                (Occur::MustNot, child.compile(fields)?),
            ]))),
            Self::And(children) if children.is_empty() => Ok(Box::new(AllQuery)),
            Self::And(children) => {
                Ok(Box::new(BooleanQuery::intersection(compile_all(children, fields)?)))
            }
            Self::Or(children) => Ok(Box::new(BooleanQuery::union(compile_all(children, fields)?))),
            Self::Substring { text } => {
                let chars = text.chars().collect::<Vec<_>>();
                let terms = chars
                    .windows(3)
                    .map(|gram| {
                        Term::from_field_text(fields.grams, &gram.iter().collect::<String>())
                    })
                    .collect::<Vec<_>>();
                Ok(match terms.as_slice() {
                    [] => Box::new(EmptyQuery),
                    [term] => Box::new(TermQuery::new(term.clone(), IndexRecordOption::WithFreqs)),
                    _ => Box::new(PhraseQuery::new(terms)),
                })
            }
            Self::Bigrams { pairs, minimum_match } => {
                if *minimum_match == 0 {
                    return Err(Error::Input("bigram minimum_match must be positive".into()));
                }
                if *minimum_match > pairs.len() {
                    return Ok(Box::new(EmptyQuery));
                }
                let terms = pairs
                    .iter()
                    .map(|pair| {
                        Box::new(TermQuery::new(
                            Term::from_field_text(fields.typo_bigrams, pair),
                            IndexRecordOption::Basic,
                        )) as Box<dyn Query>
                    })
                    .collect();
                Ok(Box::new(ConstScoreQuery::new(
                    Box::new(BooleanQuery::union_with_minimum_required_clauses(
                        terms,
                        *minimum_match,
                    )),
                    0.0,
                )))
            }
            Self::Trigrams { text, minimum_match } => {
                if *minimum_match == 0 {
                    return Err(Error::Input("trigram minimum_match must be positive".into()));
                }
                let chars: Vec<_> = text.chars().collect();
                let mut grams: Vec<String> = chars.windows(3).map(|w| w.iter().collect()).collect();
                grams.sort_unstable();
                grams.dedup();
                if *minimum_match > grams.len() {
                    return Ok(Box::new(EmptyQuery));
                }
                Ok(Box::new(BooleanQuery::union_with_minimum_required_clauses(
                    grams.iter().map(|g| term(fields.grams, g)).collect(),
                    *minimum_match,
                )))
            }
        }
    }
}
fn term(field: Field, token: &str) -> Box<dyn Query> {
    Box::new(TermQuery::new(Term::from_field_text(field, token), IndexRecordOption::WithFreqs))
}
fn compile_all(children: &[Ast], fields: &Fields) -> Result<Vec<Box<dyn Query>>> {
    children.iter().map(|child| child.compile(fields)).collect()
}
fn across(
    fields: &Fields,
    selected: Option<TextField>,
    mut build: impl FnMut(Field) -> Result<Box<dyn Query>>,
) -> Result<Box<dyn Query>> {
    let mut queries = vec![];
    for field in TextField::ALL {
        if selected.is_none_or(|f| f == field) {
            queries.push(Box::new(BoostQuery::new(
                build(fields.text[field as usize])?,
                TextField::WEIGHTS[field as usize],
            )) as Box<dyn Query>);
        }
    }
    Ok(Box::new(BooleanQuery::union(queries)))
}
