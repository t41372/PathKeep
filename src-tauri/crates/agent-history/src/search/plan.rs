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
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Spelling {
    pub from: String,
    pub to: Vec<String>,
}

#[derive(Default)]
pub(super) struct Plan {
    pub terms: Vec<Term>,
    pub targets: Vec<(String, String)>,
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
    pub replacement: Option<super::rank::Replacement>,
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
        Path { terms, joined: false, replacement: None }
    }
    fn joined(&mut self, words: &[&str]) -> Path {
        Path {
            terms: words.iter().map(|s| self.intern(s, false)).collect(),
            joined: true,
            replacement: None,
        }
    }
    fn unit(&mut self, text: &str, quoted: bool, retry: Option<&[Spelling]>) -> Option<Unit> {
        let mut changes = std::collections::BTreeMap::new();
        let mut words = vec![];
        for w in tokenizer::words(text) {
            if let Some(retry) = retry
                && !quoted
                && latin(&w.whole)
                && (4..=INLINE).contains(&w.whole.len())
            {
                let from = &text[w.bytes];
                self.targets.push((from.to_owned(), w.whole.clone()));
                if let Some(change) = retry.iter().find(|change| change.from == from) {
                    changes.insert(words.len(), change);
                }
            }
            words.push(w.whole);
        }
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
            // A corrected word inside a path still has to meet its two
            // neighbours. Keep the other words and the direct spelling intact.
            if let Some(change) = changes.get(&i) {
                if start < i {
                    steps.push(Step::direct(self.path(&words[start..i], false)));
                }
                let mut step = Step::direct(self.path(&words[i..=i], i + 1 == words.len()));
                for to in &change.to {
                    // The last word already accepts its longer completions.
                    // Do not report a normal prefix hit as a spelling change.
                    if (i + 1 == words.len() && to.starts_with(&words[i]))
                        || !to.bytes().all(|c| c.is_ascii_alphabetic())
                        || to.is_empty()
                    {
                        continue;
                    }
                    step.choices.push(Path {
                        terms: vec![self.intern(to, false)],
                        joined: false,
                        replacement: Some(std::sync::Arc::new((change.from.clone(), to.clone()))),
                    });
                }
                steps.push(step);
                i += 1;
                start = i;
            } else if chars[i] != '\0'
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
                && (quoted || s.len() != 1 || !s.as_bytes()[0].is_ascii_alphabetic())
        });
        let text = negated.unwrap_or(raw);
        let (op, value) = split_operator(text);
        if let Some(excluded) = negated {
            if let Some(unit) = body.unit(excluded, quoted, None) {
                body.excluded.push(unit);
                understood.excluded.push(excluded.into());
            }
        } else if token.quote_start != Some(0) && matches!(op.as_deref(), Some("title" | "intitle"))
        {
            if let Some(unit) = titles.unit(value, quoted, Some(changes)) {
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
        } else {
            let Some(unit) = body.unit(text, quoted, Some(changes)) else {
                previous = false;
                or = false;
                continue;
            };
            if or {
                body.required.last_mut().unwrap().push(unit);
            } else {
                if !body.required.is_empty() {
                    neighbours.push(previous);
                }
                body.required.push(vec![unit]);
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
