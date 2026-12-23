//! Compile the grammar once for postings and source text. Alternatives belong
//! to the unit they replace. Consecutive regional choices never multiply plans.
use super::tokenizer::{self, INLINE};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use vault_search_text::{Quotes, parse_query_days, regional, split_operator, tokenize_query};

#[derive(Default, Serialize)]
pub(super) struct Understood {
    pub excluded: Vec<String>,
    pub title: Vec<String>,
    pub after: Option<String>,
    pub before: Option<String>,
}

/// Find replays the corrections the person actually opened.
#[derive(Clone, Deserialize)]
pub struct Spelling {
    pub from: String,
    pub to: Vec<String>,
}

#[derive(Default)]
pub(super) struct Plan {
    pub terms: Vec<Term>,
    pub required: Vec<Vec<Unit>>,
    pub excluded: Vec<Unit>,
}
/// The first spelling is always the whole word. Extra spellings can only
/// satisfy an unquoted last word and never improve its quality.
pub(super) struct Term {
    pub word: String,
    pub expand: bool,
}
impl Term {
    pub fn keys(&self, mut emit: impl FnMut(char, &str, bool)) {
        let prefix = self.expand && self.word.chars().count() >= 3;
        emit('r', &self.word, prefix);
        if self.expand {
            let compact = self.word.replace('_', "");
            if compact.chars().count() >= 3 {
                if compact != self.word {
                    emit('r', &compact, true);
                }
                emit('p', &compact, true);
            }
        }
    }
}

pub(super) struct Unit {
    pub steps: Vec<Step>,
    pub latin: Option<String>,
}
/// Neighboring steps must be consecutive, but regional alternatives may
/// consume different numbers of source positions.
pub(super) struct Step {
    pub choices: Vec<Path>,
}
impl Step {
    fn direct(path: Path) -> Self {
        Self { choices: vec![path] }
    }
}
pub(super) struct Path {
    pub terms: Vec<usize>,
    pub joined: bool,
}

fn latin(s: &str) -> bool {
    s.len() >= 2 && s.bytes().all(|b| b.is_ascii_alphabetic())
}
impl Plan {
    fn intern(&mut self, word: &str, expand: bool) -> usize {
        let expand = expand && word.chars().count() >= 3;
        if let Some(i) = self.terms.iter().position(|t| t.expand == expand && t.word == word) {
            return i;
        }
        self.terms.push(Term { word: word.to_owned(), expand });
        self.terms.len() - 1
    }
    fn path(&mut self, words: &[String], expand: bool) -> Path {
        let terms = words
            .iter()
            .enumerate()
            .map(|(i, w)| self.intern(w, expand && i + 1 == words.len()))
            .collect();
        Path { terms, joined: false }
    }
    fn joined(&mut self, words: &[&str]) -> Path {
        Path { terms: words.iter().map(|s| self.intern(s, false)).collect(), joined: true }
    }
    fn unit(&mut self, text: &str, quoted: bool) -> Option<Unit> {
        let words = tokenizer::words(text).map(|w| w.whole).collect::<Vec<_>>();
        if words.is_empty() {
            return None;
        }
        let mut steps = vec![];
        let chars = words
            .iter()
            .map(|w| {
                let mut it = w.chars();
                let ch = it.next().unwrap();
                if it.next().is_none() && tokenizer::cjk(ch) { ch } else { '\0' }
            })
            .collect::<Vec<_>>();
        let mut start = 0;
        let mut i = 0;
        while i < words.len() {
            if chars[i] != '\0'
                && let Some((n, variants)) = regional(&chars[i..])
            {
                if !variants.is_empty() {
                    if start < i {
                        steps.push(Step::direct(self.path(&words[start..i], false)));
                    }
                    let mut paths = vec![self.path(&words[i..i + n], false)];
                    for spelling in variants {
                        paths.push(self.path(
                            &spelling.iter().map(char::to_string).collect::<Vec<_>>(),
                            false,
                        ));
                    }
                    steps.push(Step { choices: paths });
                    start = i + n;
                }
                i += n;
            } else {
                i += 1;
            }
        }
        if start < words.len() {
            steps.push(Step::direct(self.path(&words[start..], !quoted)));
        }
        let latin = (!quoted && words.len() == 1 && latin(&words[0])).then(|| words[0].clone());
        if let Some(w) = &latin
            && w.len() >= 5
        {
            for split in 2..=w.len() - 2 {
                steps[0].choices.push(self.joined(&[&w[..split], &w[split..]]));
            }
        }
        Some(Unit { steps, latin })
    }
    /// A pair written as one word can satisfy both adjacent requirements.
    /// The evaluator coalesces their identical position into one occurrence.
    fn join_pairs(&mut self, neighbours: &[bool]) {
        for (i, &allowed) in neighbours.iter().enumerate() {
            if !allowed || self.required[i].len() != 1 || self.required[i + 1].len() != 1 {
                continue;
            }
            let (Some(a), Some(b)) = (&self.required[i][0].latin, &self.required[i + 1][0].latin)
            else {
                continue;
            };
            let joined = format!("{a}{b}");
            for group in [i, i + 1] {
                let p = self.joined(&[&joined]);
                self.required[group][0].steps[0].choices.push(p);
            }
        }
    }
    pub fn needs_source(&self) -> bool {
        self.terms.iter().any(|t| t.expand && t.word.len() > INLINE)
    }
}
pub(super) fn parse(raw: &str, changes: &[Spelling]) -> Result<(Plan, Plan, Understood)> {
    let mut body = Plan::default();
    let mut titles = Plan::default();
    let mut understood = Understood::default();
    let mut neighbours = vec![];
    let mut previous = false;
    let mut or = false;
    for token in tokenize_query(raw, Quotes::Agent) {
        let quoted = token.quote_start.is_some();
        let raw = token.value.as_str();
        if !quoted && raw.eq_ignore_ascii_case("OR") {
            or = previous;
            previous = false;
            continue;
        }
        let negated = raw.strip_prefix('-').filter(|s| {
            token.quote_start != Some(0)
                && !s.starts_with('-')
                && (quoted || s.chars().count() > 1 || !s.chars().all(char::is_alphabetic))
        });
        let text = negated.unwrap_or(raw);
        let (op, value) = split_operator(text);
        if let Some(excluded) = negated {
            if let Some(unit) = body.unit(excluded, quoted) {
                body.excluded.push(unit);
                understood.excluded.push(excluded.into());
            }
        } else if token.quote_start != Some(0) && matches!(op.as_deref(), Some("title" | "intitle"))
        {
            if let Some(unit) = titles.unit(value, quoted) {
                titles.required.push(vec![unit]);
                understood.title.push(value.into());
            }
        } else if token.quote_start != Some(0) && matches!(op.as_deref(), Some("after" | "before"))
        {
            parse_query_days(value)
                .ok_or_else(|| Error::InvalidInput("invalid search date".into()))?;
            if op.as_deref() == Some("after") {
                understood.after = Some(value.into());
            } else {
                understood.before = Some(value.into());
            }
        } else if let Some(unit) = body.unit(text, quoted) {
            let mut units = vec![unit];
            if !quoted {
                for change in changes.iter().filter(|c| c.from == text) {
                    for replacement in &change.to {
                        if let Some(unit) = body.unit(replacement, true) {
                            units.push(unit);
                        }
                    }
                }
            }
            if or {
                body.required.last_mut().unwrap().extend(units);
            } else {
                if !body.required.is_empty() {
                    neighbours.push(previous);
                }
                body.required.push(units);
            }
            previous = true;
            or = false;
            continue;
        }
        previous = false;
        or = false;
    }
    body.join_pairs(&neighbours);
    if body.required.is_empty() && titles.required.is_empty() {
        return Err(Error::NothingToFind);
    }
    Ok((body, titles, understood))
}
