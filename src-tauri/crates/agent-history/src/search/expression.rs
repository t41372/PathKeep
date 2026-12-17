//! Match readable parts, preserving their UTF-8 coordinates. Index terms are only candidates.
use super::{
    stream::Role,
    tokenizer::{HistoryTokenizer, Term, words},
};
use crate::{Error, Result, read_model::PartKind};
use regex::{Regex, RegexBuilder};
use std::{
    collections::{HashSet, VecDeque},
    ops::Range,
};
use tantivy::tokenizer::{TokenStream, Tokenizer};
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

pub(super) enum Expression {
    Words(WordQuery),
    Phrase(Vec<String>),
    Regex(Regex),
}

/// Words a record must hold, each anywhere in it.
pub(super) struct WordQuery {
    /// As the index holds them, sorted.
    pub terms: Vec<String>,
    matchers: Vec<Term>,
    /// For words that are all ASCII: finds every place one of them could be, so a part
    /// without any is skipped without reading its words. A word only matches as its own
    /// lowercase, and the only other character that lowercases into ASCII on its own is the
    /// Kelvin sign (to `k`); `İ` lowercases to `i` and a combining dot.
    prefilter: Option<regex::bytes::Regex>,
    kelvin: bool,
}

impl WordQuery {
    fn new(terms: Vec<String>) -> Self {
        let matchers = terms.iter().map(|term| Term::new(term)).collect::<Vec<_>>();
        let ascii = matchers
            .iter()
            .map(|term| match term {
                Term::Lowercase(word) if word.is_ascii() => Some(regex::escape(word)),
                _ => None,
            })
            .collect::<Option<Vec<_>>>();
        let prefilter = ascii.and_then(|words| {
            regex::bytes::RegexBuilder::new(&words.join("|"))
                .case_insensitive(true)
                .unicode(false)
                .build()
                .ok()
        });
        let kelvin = terms.iter().any(|term| term.contains('k'));
        Self { terms, matchers, prefilter, kelvin }
    }

    /// Whether the part may hold one of the words.
    fn may_hold(&self, text: &str) -> bool {
        self.prefilter.as_ref().is_none_or(|prefilter| {
            prefilter.is_match(text.as_bytes()) || self.kelvin && text.contains('\u{212A}')
        })
    }

    /// The index of the word `text` is, if any.
    fn find(&self, text: &str) -> Option<usize> {
        self.matchers.iter().position(|term| term.matches(text))
    }
}
impl Expression {
    pub fn parse(query: &str) -> Result<Self> {
        let q = query.trim();
        if q.len() > 4096 {
            return Err(Error::InvalidInput("search query exceeds 4096 bytes".into()));
        }
        if let Some(regex) = q.strip_prefix('/').and_then(|s| s.strip_suffix('/')) {
            return Ok(Self::Regex(
                RegexBuilder::new(regex)
                    .case_insensitive(true)
                    .build()
                    .map_err(|_| Error::InvalidRegex)?,
            ));
        }
        let phrase = q.strip_prefix('"').and_then(|s| s.strip_suffix('"'));
        let mut analyzer = HistoryTokenizer;
        let mut stream = analyzer.token_stream(phrase.unwrap_or(q));
        let mut words = vec![];
        while stream.advance() {
            words.push(stream.token().text.clone());
        }
        if words.is_empty() {
            return Err(Error::InvalidInput("enter a word, phrase or /regex/".into()));
        }
        Ok(if phrase.is_some() {
            Self::Phrase(words)
        } else {
            words.sort();
            words.dedup();
            Self::Words(WordQuery::new(words))
        })
    }
    pub fn terms(&self) -> &[String] {
        match self {
            Self::Regex(_) => &[],
            Self::Words(WordQuery { terms: w, .. }) | Self::Phrase(w) => w,
        }
    }
    pub fn visit(
        &self,
        parts: &[(usize, &str)],
        cancel: &CancelToken,
        mut hit: impl FnMut(usize, Range<usize>) -> Result<()>,
    ) -> Result<()> {
        let check = || cancel.check().map_err(|_| Error::Cancelled);
        if let Self::Words(query) = self
            && query.terms.len() > 1
        {
            let mut found = HashSet::new();
            for (_, text) in parts.iter().filter(|(_, text)| query.may_hold(text)) {
                for (position, word) in words(text).enumerate() {
                    if position % 256 == 0 {
                        check()?
                    }
                    if let Some(i) = query.find(&text[word]) {
                        found.insert(i);
                    }
                    if found.len() == query.terms.len() {
                        break;
                    }
                }
                if found.len() == query.terms.len() {
                    break;
                }
            }
            if found.len() != query.terms.len() {
                return Ok(());
            }
        }
        for &(part, text) in parts {
            check()?;
            match self {
                Self::Regex(re) => {
                    for m in re.find_iter(text) {
                        check()?;
                        hit(part, m.range())?;
                    }
                }
                Self::Words(query) => {
                    if !query.may_hold(text) {
                        continue;
                    }
                    for (position, word) in words(text).enumerate() {
                        if position % 256 == 0 {
                            check()?
                        }
                        if query.find(&text[word.clone()]).is_some() {
                            hit(part, word)?
                        }
                    }
                }
                Self::Phrase(w) => {
                    let mut analyzer = HistoryTokenizer;
                    let mut tokens = analyzer.token_stream(text);
                    let mut recent = VecDeque::new();
                    while tokens.advance() {
                        let t = tokens.token();
                        if t.position % 256 == 0 {
                            check()?
                        }
                        recent.push_back((t.text.clone(), t.offset_from));
                        if recent.len() > w.len() {
                            recent.pop_front();
                        }
                        if recent.len() == w.len() && recent.iter().map(|(term, _)| term).eq(w) {
                            hit(part, recent[0].1..t.offset_to)?
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tantivy::tokenizer::{TokenStream, Tokenizer};

    /// Words and their terms as the index cut and encoded them before words were found without
    /// encoding: the index built then must still answer the same.
    fn reference_tokens(text: &str) -> Vec<(Range<usize>, String)> {
        let cjk = |c: char| {
            matches!(c as u32,
                0x2e80..=0x2fff | 0x3040..=0x30ff | 0x31f0..=0x31ff |
                0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xac00..=0xd7af |
                0xf900..=0xfaff | 0x20000..=0x323af)
        };
        let mut out = Vec::new();
        let mut cursor = 0;
        while cursor < text.len() {
            let start = cursor;
            let character = text[start..].chars().next().unwrap();
            cursor += character.len_utf8();
            if !character.is_alphanumeric() && character != '_' {
                continue;
            }
            if !cjk(character) {
                while let Some(next) = text[cursor..].chars().next() {
                    if cjk(next) || (!next.is_alphanumeric() && next != '_') {
                        break;
                    }
                    cursor += next.len_utf8();
                }
            }
            let mut analyzer = HistoryTokenizer;
            let mut one = analyzer.token_stream(&text[start..cursor]);
            assert!(one.advance());
            out.push((start..cursor, one.token().text.clone()));
        }
        out
    }

    /// The hits of a word query as found by encoding every word of every part.
    fn reference_hits(terms: &[String], parts: &[(usize, &str)]) -> Vec<(usize, Range<usize>)> {
        let tokens = parts.iter().map(|(_, text)| reference_tokens(text)).collect::<Vec<_>>();
        let all = terms.iter().all(|term| tokens.iter().flatten().any(|(_, t)| t == term));
        if terms.len() > 1 && !all {
            return vec![];
        }
        parts
            .iter()
            .zip(&tokens)
            .flat_map(|((part, _), tokens)| {
                tokens
                    .iter()
                    .filter(|(_, t)| terms.binary_search(t).is_ok())
                    .map(move |(range, _)| (*part, range.clone()))
            })
            .collect()
    }

    /// Finding words without encoding them gives the encoded answer. Ways it could differ: a
    /// word in another case; the Kelvin sign, which lowercases to `k` and could be skipped by
    /// the ASCII prefilter; `İ`, which lowercases to `i` and a combining dot; a query word
    /// inside a longer word; words over 128 bytes, which are hashed, of equal length but other
    /// letters; Han next to Latin; a non-ASCII query word; two words, one in another part or
    /// missing; the index cutting words differently than before.
    #[test]
    fn words_found_without_encoding_equal_the_encoded_reference() {
        let long = |c: &str| c.repeat(130);
        let queries = [
            "the".to_owned(),
            "THE k".to_owned(),
            "kk".to_owned(),
            "i".to_owned(),
            "é".to_owned(),
            "ß".to_owned(),
            "中".to_owned(),
            "the_1".to_owned(),
            "ſ".to_owned(),
            long("t"),
            long("T") + " k",
        ];
        let alphabet = [
            "t", "h", "e", "T", "H", "E", "k", "K", "\u{212A}", "İ", "i", "_", "1", " ", "-", "中",
            "é", "É", "ß", "ſ", "s", "\n",
        ];
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |bound: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize % bound
        };
        let cancel = CancelToken::new();
        for round in 0..30_000 {
            let mut texts = Vec::new();
            for _ in 0..1 + next(3) {
                let mut text = String::new();
                for _ in 0..next(14) {
                    if next(40) == 0 {
                        text.push_str(&long(["t", "T", "u", "k"][next(4)]));
                    } else {
                        text.push_str(alphabet[next(alphabet.len())]);
                    }
                }
                texts.push(text);
            }
            let parts = texts.iter().enumerate().map(|(i, t)| (i, t.as_str())).collect::<Vec<_>>();
            for text in &texts {
                let mut analyzer = HistoryTokenizer;
                let mut stream = analyzer.token_stream(text);
                let mut current = Vec::new();
                while stream.advance() {
                    let t = stream.token();
                    current.push((t.offset_from..t.offset_to, t.text.clone()));
                }
                assert_eq!(current, reference_tokens(text), "{text:?}");
            }
            let query = &queries[round % queries.len()];
            let Expression::Words(words) = Expression::parse(query).unwrap() else {
                unreachable!()
            };
            let expected = reference_hits(&words.terms, &parts);
            let mut found = Vec::new();
            Expression::Words(words)
                .visit(&parts, &cancel, |part, range| {
                    found.push((part, range));
                    Ok(())
                })
                .unwrap();
            assert_eq!(found, expected, "{query:?} in {texts:?}");
        }
    }
}
