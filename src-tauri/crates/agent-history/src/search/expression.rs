//! Read authored spans or rendered reader parts without losing original UTF-8 offsets.
use super::{
    evaluator::{Evaluator, Position},
    plan::{self, Plan, Spelling, Understood},
    rank::Proof,
    stream::Role,
    tokenizer::words,
};
use crate::{Error, Result, read_model::PartKind};
use regex::{Regex, RegexBuilder};
use std::{collections::HashMap, ops::Range};
use vault_store::CancelToken;

pub(crate) struct Part {
    pub role: Option<Role>,
    pub kind: PartKind,
    pub text: String,
}

pub(crate) fn readable_parts(
    parts: Vec<crate::read_model::RecordPart>,
    role: Option<&str>,
) -> Vec<Part> {
    parts.into_iter().map(|p| display_part(p.kind, role == Some("user"), p.text)).collect()
}

pub(super) fn display_part(kind: PartKind, user: bool, text: String) -> Part {
    let role = match kind {
        PartKind::Thinking => Some(Role::Thinking),
        PartKind::CallInput | PartKind::CallResult => None,
        PartKind::Text if user => Some(Role::User),
        PartKind::Text => Some(Role::Agent),
    };
    let text = if role == Some(Role::Agent) { markdown(&text) } else { text };
    Part { role, kind, text }
}
fn markdown(src: &str) -> String {
    use pulldown_cmark::{Event, Parser, TagEnd};
    let mut out = String::new();
    for event in Parser::new(src) {
        match event {
            Event::Text(t) | Event::Code(t) => out.push_str(&t),
            Event::SoftBreak
            | Event::HardBreak
            | Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::CodeBlock,
            ) => out.push('\n'),
            _ => {}
        }
    }
    out.truncate(out.trim_end_matches('\n').len());
    out
}

pub(super) struct Expression {
    pub body: Matcher,
    pub title: Matcher,
    pub understood: Understood,
}
#[derive(Clone)]
pub(super) struct Match {
    pub part: usize,
    pub range: Range<usize>,
    pub exact: bool,
}

pub(super) struct Matcher {
    pub plan: Plan,
    regex: Option<Regex>,
    // Index query terms by spelling so reading a long pasted expression
    // doesn't compare every source word to every query word.
    literal: HashMap<String, Vec<(usize, bool)>>,
    prefixes: Vec<(String, usize)>,
    longest_key: usize,
}
impl Expression {
    pub fn parse(query: &str, changes: &[Spelling]) -> Result<Self> {
        let q = query.trim();
        if q.len() > 4096 {
            return Err(Error::InvalidInput("search query exceeds 4096 bytes".into()));
        }
        if let Some(pattern) = q.strip_prefix('/').and_then(|s| s.strip_suffix('/')) {
            let regex = RegexBuilder::new(pattern)
                .case_insensitive(true)
                .build()
                .map_err(|_| Error::InvalidRegex)?;
            let mut body = Matcher::new(Plan::default());
            body.regex = Some(regex);
            return Ok(Self {
                body,
                title: Matcher::new(Plan::default()),
                understood: Understood::default(),
            });
        }
        let (body, title, understood) = plan::parse(q, changes)?;
        Ok(Self { body: Matcher::new(body), title: Matcher::new(title), understood })
    }
}
impl Matcher {
    fn new(plan: Plan) -> Self {
        let mut literal = HashMap::<String, Vec<_>>::new();
        let mut prefixes = vec![];
        for (i, t) in plan.terms.iter().enumerate() {
            t.keys(|kind, word, prefix| {
                let key = format!("{kind}{word}");
                literal.entry(key.clone()).or_default().push((i, kind == 'r' && word == t.word));
                if prefix {
                    prefixes.push((key, i));
                }
            });
        }
        let longest_key = literal.keys().map(String::len).max().unwrap_or_default();
        Self { plan, literal, prefixes, longest_key, regex: None }
    }
    pub fn empty(&self) -> bool {
        self.regex.is_none() && self.plan.required.is_empty()
    }
    pub fn is_regex(&self) -> bool {
        self.regex.is_some()
    }
    pub fn needs_whole(&self) -> bool {
        self.is_regex() || self.plan.required.len() > 1 || !self.plan.excluded.is_empty()
    }
    pub fn matches(&self, parts: &[(usize, &str)], cancel: &CancelToken) -> Result<Vec<Match>> {
        Ok(self.evaluate(parts, cancel)?.0)
    }
    pub fn evaluate(
        &self,
        parts: &[(usize, &str)],
        cancel: &CancelToken,
    ) -> Result<(Vec<Match>, Proof)> {
        if self.empty() {
            return Ok(Default::default());
        }
        let check = || cancel.check().map_err(|_| Error::Cancelled);
        let mut result = vec![];
        if let Some(regex) = &self.regex {
            for &(part, text) in parts {
                check()?;
                for m in regex.find_iter(text) {
                    check()?;
                    result.push(Match { part, range: m.range(), exact: true });
                }
            }
            return Ok((result, Proof { exact: true, ..Default::default() }));
        }
        let mut eval = Evaluator::new(&self.plan);
        let mut offsets = Vec::with_capacity(parts.len());
        let mut key = String::new();
        for (field, &(_, text)) in parts.iter().enumerate() {
            let mut ranges = vec![];
            for (index, mut w) in words(text).enumerate() {
                if index % 256 == 0 {
                    check()?;
                }
                ranges.push(w.bytes);
                let mut note = |kind: char, word: &str| {
                    key.clear();
                    key.push(kind);
                    // No exact query spelling can be longer than the longest
                    // dictionary key. Prefixes only need their own byte count.
                    if word.len() < self.longest_key {
                        key.push_str(word);
                    }
                    if let Some(ids) = self.literal.get(&key) {
                        for &(i, exact) in ids {
                            eval.lists[i].push(Position::new(field, index as u32, exact));
                        }
                    }
                    for (prefix, i) in &self.prefixes {
                        if word.len() + 1 > prefix.len()
                            && prefix.starts_with(kind)
                            && word.starts_with(&prefix[1..])
                        {
                            eval.lists[*i].push(Position::new(field, index as u32, false));
                        }
                    }
                };
                note('r', &w.whole);
                while let Some(ending) = w.endings.next() {
                    note('p', ending);
                }
            }
            offsets.push(ranges);
        }
        for hit in eval.evaluate(&self.plan) {
            let field = (hit.start >> 32) as usize;
            let start = offsets[field][hit.start as u32 as usize].start;
            let end = offsets[field][hit.last as u32 as usize].end;
            result.push(Match { part: parts[field].0, range: start..end, exact: hit.exact });
        }
        Ok((result, eval.proof))
    }
}
