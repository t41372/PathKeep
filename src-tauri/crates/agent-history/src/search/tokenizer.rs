//! Responsibilities: stream Unicode word tokens without silently dropping long words.
//! Not responsible for: stemming, fuzzy matching, linguistic translation or ranking.
//! Han, kana and Hangul scalars are individual terms, so short CJK queries can find
//! text inside an unspaced sentence. Long words use the same hash at index and query.

use sha2::{Digest, Sha256};
use std::ops::Range;
use tantivy::tokenizer::{Token, TokenStream, Tokenizer};

#[derive(Clone, Default)]
pub(super) struct HistoryTokenizer;

impl Tokenizer for HistoryTokenizer {
    type TokenStream<'a> = HistoryTokens<'a>;

    fn token_stream<'a>(&'a mut self, text: &'a str) -> Self::TokenStream<'a> {
        HistoryTokens { text, words: words(text), next_position: 0, token: Token::default() }
    }
}

pub(super) struct HistoryTokens<'a> {
    text: &'a str,
    words: Words<'a>,
    next_position: usize,
    token: Token,
}

impl TokenStream for HistoryTokens<'_> {
    fn advance(&mut self) -> bool {
        let Some(word) = self.words.next() else {
            return false;
        };
        self.token.offset_from = word.start;
        self.token.offset_to = word.end;
        self.token.position = self.next_position;
        self.next_position += 1;
        self.token.text = encode_word(&self.text[word]);
        true
    }

    fn token(&self) -> &Token {
        &self.token
    }

    fn token_mut(&mut self) -> &mut Token {
        &mut self.token
    }
}

/// Where the words of `text` lie: runs of letters, digits and `_`, and each Han, kana or
/// Hangul scalar on its own. The index and the search read words through this one place.
pub(super) fn words(text: &str) -> Words<'_> {
    Words { text, cursor: 0 }
}

pub(super) struct Words<'a> {
    text: &'a str,
    cursor: usize,
}

impl Words<'_> {
    /// The character at the cursor, which moves past it. ASCII needs no decoding.
    fn take(&mut self) -> char {
        let byte = self.text.as_bytes()[self.cursor];
        let character = if byte.is_ascii() {
            char::from(byte)
        } else {
            self.text[self.cursor..].chars().next().unwrap()
        };
        self.cursor += character.len_utf8();
        character
    }
}

impl Iterator for Words<'_> {
    type Item = Range<usize>;

    fn next(&mut self) -> Option<Range<usize>> {
        while self.cursor < self.text.len() {
            let start = self.cursor;
            let character = self.take();
            if !in_word(character) {
                continue;
            }
            if !is_cjk(character) {
                while self.cursor < self.text.len() {
                    let at = self.cursor;
                    let next = self.take();
                    if is_cjk(next) || !in_word(next) {
                        self.cursor = at;
                        break;
                    }
                }
            }
            return Some(start..self.cursor);
        }
        None
    }
}

fn in_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// A query word as the index holds it, compared with a word of the text without encoding that
/// word. Encoding every word of every record, a string and a hash each, made a frequent word
/// several times slower to search than a regex over the same records.
pub(super) enum Term {
    /// Up to 128 bytes once lowercased: the index holds the lowercase text.
    Lowercase(String),
    /// Longer: the index holds the length and a hash.
    Hashed { bytes: usize, term: String },
}

impl Term {
    pub(super) fn new(term: &str) -> Self {
        match term.strip_prefix("r:") {
            Some(lowercase) => Self::Lowercase(lowercase.to_owned()),
            None => Self::Hashed {
                bytes: term.split(':').nth(1).and_then(|n| n.parse().ok()).unwrap_or(usize::MAX),
                term: term.to_owned(),
            },
        }
    }

    /// Whether `word` is indexed as this term.
    pub(super) fn matches(&self, word: &str) -> bool {
        match self {
            Self::Lowercase(lowercase) if word.is_ascii() => {
                word.len() == lowercase.len()
                    && word.bytes().zip(lowercase.bytes()).all(|(a, b)| a.to_ascii_lowercase() == b)
            }
            Self::Lowercase(lowercase) => {
                word.chars().flat_map(char::to_lowercase).eq(lowercase.chars())
            }
            Self::Hashed { bytes, term } => {
                word.chars().flat_map(char::to_lowercase).map(char::len_utf8).sum::<usize>()
                    == *bytes
                    && encode_word(word) == *term
            }
        }
    }
}

fn is_cjk(character: char) -> bool {
    matches!(character as u32,
        0x2e80..=0x2fff | 0x3040..=0x30ff | 0x31f0..=0x31ff |
        0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xac00..=0xd7af |
        0xf900..=0xfaff | 0x20000..=0x323af)
}

fn encode_word(word: &str) -> String {
    // Tantivy silently discards terms above its own byte limit. A fixed-size
    // namespace avoids that loss without retaining a second copy of a huge word.
    let mut small = String::new();
    let mut hash = Sha256::new();
    let mut length = 0;
    for character in word.chars().flat_map(char::to_lowercase) {
        let mut buffer = [0; 4];
        let bytes = character.encode_utf8(&mut buffer).as_bytes();
        hash.update(bytes);
        length += bytes.len();
        if length <= 128 {
            small.push(character);
        }
    }
    if length <= 128 {
        format!("r:{small}")
    } else {
        format!("h:{length}:{}", hex::encode(hash.finalize()))
    }
}

pub(super) fn query_terms(text: &str) -> Vec<String> {
    let mut tokenizer = HistoryTokenizer;
    let mut stream = tokenizer.token_stream(text);
    let mut terms = Vec::new();
    while stream.advance() {
        let term = stream.token().text.clone();
        if !terms.contains(&term) {
            terms.push(term);
        }
    }
    terms
}
