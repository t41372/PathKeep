//! Source ranges and term spellings shared by indexing and retrieval. Query
//! syntax never changes the positions or the bytes attributed to a word.
use sha2::{Digest, Sha256};
use std::ops::Range;
use tantivy::tokenizer::{Token, TokenStream, Tokenizer};
use vault_search_text::{fold_han, fold_latin_marks, nfkc};

pub(super) const INLINE: usize = 128;
/// Keep the head in dictionary order for short prefix lookups. Queries past
/// this boundary require original text, since the tail is only a digest.
pub(super) fn key(kind: char, word: &str) -> String {
    if word.len() <= INLINE {
        return format!("{kind}:{word}");
    }
    let mut end = INLINE;
    while !word.is_char_boundary(end) {
        end -= 1;
    }
    let head = &word[..end];
    // An ending is never consulted by an exact-only lookup. Beyond the
    // inline length its literal spelling is checked against the source.
    if kind == 'p' {
        return format!("p:{head}:");
    }
    format!("{kind}:{head}:{}", hex::encode(Sha256::digest(word.as_bytes())))
}

pub(super) fn cjk(c: char) -> bool {
    matches!(c as u32, 0x2e80..=0x2fff | 0x3005 | 0x3040..=0x30ff | 0x31f0..=0x31ff |
        0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xac00..=0xd7af |
        0xf900..=0xfaff | 0xff66..=0xff9d | 0x20000..=0x323af)
}

fn mark(c: char) -> bool {
    matches!(c as u32,0x300..=0x36f|0x3099..=0x309a|0xff9e..=0xff9f|0x1ab0..=0x1aff|0x1dc0..=0x1dff)
}

pub(super) struct Word {
    pub bytes: Range<usize>,
    pub whole: String,
    pub endings: Endings,
}

/// Split on source boundaries before normalization can change byte lengths.
pub(super) fn words(text: &str) -> impl Iterator<Item = Word> + '_ {
    let mut chars = text.char_indices().peekable();
    std::iter::from_fn(move || {
        loop {
            let (start, c) = chars.next()?;
            if !c.is_alphanumeric() && c != '_' {
                continue;
            }
            if matches!(c as u32, 0x1100..=0x1112) {
                chars.next_if(|&(_, v)| matches!(v as u32, 0x1161..=0x1175));
                chars.next_if(|&(_, v)| matches!(v as u32, 0x11a8..=0x11c2));
            } else if !cjk(c) {
                while chars
                    .next_if(|&(_, v)| {
                        mark(v)
                            || (!cjk(v)
                                && (v.is_alphanumeric() || v == '_')
                                && !matches!(v as u32, 0x1100..=0x1112))
                    })
                    .is_some()
                {}
            }
            while chars.next_if(|&(_, v)| mark(v)).is_some() {}
            let end = chars.peek().map_or(text.len(), |&(n, _)| n);
            let raw = &text[start..end];
            if cjk(c)
                && c.len_utf8() == raw.len()
                && !matches!(c as u32,0xf900..=0xfaff|0xff66..=0xff9d)
            {
                return Some(Word {
                    bytes: start..end,
                    whole: fold_han(c).to_string(),
                    endings: Endings::default(),
                });
            }
            let normalized = nfkc(raw);
            let clean = fold_latin_marks(&normalized);
            let endings = endings(&clean);
            let whole = clean.chars().flat_map(char::to_lowercase).collect();
            return Some(Word { bytes: start..end, whole, endings });
        }
    })
}

/// All endings borrow one compact spelling. Copying each suffix of a
/// generated identifier would require quadratic space.
#[derive(Default)]
pub(super) struct Endings {
    compact: String,
    starts: std::vec::IntoIter<usize>,
}

impl Endings {
    pub fn next(&mut self) -> Option<&str> {
        let at = self.starts.next()?;
        Some(&self.compact[at..])
    }
}

// Split before lowercasing. HTTPResponse has a boundary before R, not P.
fn endings(word: &str) -> Endings {
    let snake = word.contains('_');
    if !snake && !word.chars().any(char::is_uppercase) {
        return Endings::default();
    }
    let mut starts = vec![];
    let mut compact = String::with_capacity(word.len());
    let mut prev = '_';
    let mut chars = word.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '_' {
            let camel = c.is_uppercase()
                && (prev.is_lowercase()
                    || prev.is_uppercase() && chars.peek().is_some_and(|next| next.is_lowercase()));
            if (prev == '_' && snake) || camel {
                starts.push(compact.len());
            }
            compact.extend(c.to_lowercase());
        }
        prev = c;
    }
    starts.retain(|&at| compact[at..].chars().nth(2).is_some());
    Endings { compact, starts: starts.into_iter() }
}

#[derive(Clone, Default)]
pub(super) struct HistoryTokenizer;
pub(super) struct HistoryTokens<'a> {
    words: Box<dyn Iterator<Item = Word> + 'a>,
    position: usize,
    endings: Endings,
    token: Token,
}
impl Tokenizer for HistoryTokenizer {
    type TokenStream<'a> = HistoryTokens<'a>;
    fn token_stream<'a>(&'a mut self, text: &'a str) -> HistoryTokens<'a> {
        HistoryTokens {
            words: Box::new(words(text)),
            position: 0,
            endings: Default::default(),
            token: Default::default(),
        }
    }
}
impl TokenStream for HistoryTokens<'_> {
    fn advance(&mut self) -> bool {
        if let Some(ending) = self.endings.next() {
            self.token.text = key('p', ending);
            return true;
        }
        let Some(word) = self.words.next() else {
            return false;
        };
        self.token.offset_from = word.bytes.start;
        self.token.offset_to = word.bytes.end;
        self.token.position = self.position;
        self.position += 1;
        self.token.text = key('r', &word.whole);
        self.endings = word.endings;
        true
    }
    fn token(&self) -> &Token {
        &self.token
    }
    fn token_mut(&mut self) -> &mut Token {
        &mut self.token
    }
}
