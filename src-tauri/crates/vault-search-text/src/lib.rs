//! Common lexical primitives. Each archive owns its grammar, matching and ranking.
mod opencc;
use chrono::NaiveDate;
pub use opencc::{fold_han, regional, simplified_script_variants};
use std::borrow::Cow;

/// Normalize compatibility characters before archive-specific folding.
pub fn nfkc(raw: &str) -> Cow<'_, str> {
    icu_normalizer::ComposingNormalizerBorrowed::new_nfkc().normalize(raw)
}

/// Agent search also recognizes corner quotes. Browser queries retain their original grammar.
#[derive(Clone, Copy)]
pub enum Quotes {
    Browser,
    Agent,
}

/// Preserve quote offsets so operators inside quotes stay literal.
pub fn tokenize_query(raw: &str, quotes: Quotes) -> Vec<QueryToken> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut closing = None;
    let mut quote_start = None;
    let mut characters = raw.chars().peekable();

    while let Some(character) = characters.next() {
        match character {
            ch if closing == Some(ch) || (closing == Some('"') && matches!(ch, '“' | '”')) => {
                closing = None;
            }
            ch if closing.is_none()
                && (matches!(ch, '"' | '“' | '”')
                    || matches!(quotes, Quotes::Agent) && matches!(ch, '「' | '『')) =>
            {
                if current.is_empty() || current == "-" || current.ends_with(':') {
                    quote_start.get_or_insert(current.len());
                    closing = Some(match ch {
                        '「' => '」',
                        '『' => '』',
                        _ => '"',
                    });
                } else {
                    current.push(ch);
                }
            }
            '\\' if closing.is_some() => {
                if let Some(next) = characters.next() {
                    current.push(next);
                }
            }
            character if character.is_whitespace() && closing.is_none() => {
                push_token(&mut tokens, &mut current, quote_start);
                quote_start = None;
            }
            _ => current.push(character),
        }
    }
    push_token(&mut tokens, &mut current, quote_start);
    tokens
}

fn push_token(tokens: &mut Vec<QueryToken>, current: &mut String, quote_start: Option<usize>) {
    let value = current.trim();
    if !value.is_empty() {
        tokens.push(QueryToken { value: value.to_string(), quote_start });
    }
    current.clear();
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// One whitespace-delimited piece, with quoted runs intact.
pub struct QueryToken {
    pub value: String,
    /// Byte offset of the first quoted run, so parsers can separate syntax from text.
    /// Zero quotes the whole token; one after a minus quotes excluded text.
    pub quote_start: Option<usize>,
}

/// Split only ASCII operator names, leaving paths and punctuation to the caller.
pub fn split_operator(value: &str) -> (Option<String>, &str) {
    let Some(separator) = value.find(':') else {
        return (None, value);
    };
    let operator = value[..separator].trim().to_ascii_lowercase();
    if operator.is_empty() || !operator.chars().all(|character| character.is_ascii_alphabetic()) {
        return (None, value);
    }
    (Some(operator), value[separator + 1..].trim())
}

/// The first and last day a date operand names: one day, or a whole year.
pub fn parse_query_days(raw: &str) -> Option<(NaiveDate, NaiveDate)> {
    let trimmed = raw.trim().replace('/', "-");
    if trimmed.len() == 4 && trimmed.chars().all(|character| character.is_ascii_digit()) {
        let year = trimmed.parse::<i32>().ok()?;
        return Some((
            NaiveDate::from_ymd_opt(year, 1, 1)?,
            NaiveDate::from_ymd_opt(year, 12, 31)?,
        ));
    }
    let day = NaiveDate::parse_from_str(&trimmed, "%Y-%m-%d").ok()?;
    Some((day, day))
}

/// Keep non-Latin marks such as Japanese voicing. Compatibility composition
/// runs before stripping accents, so decomposed Hangul has its usual spelling.
pub fn fold_latin_marks(text: &str) -> Cow<'_, str> {
    use icu_normalizer::{
        ComposingNormalizerBorrowed, DecomposingNormalizerBorrowed,
        properties::CanonicalCombiningClassMapBorrowed,
    };
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    let classes = CanonicalCombiningClassMapBorrowed::new();
    let nfd = DecomposingNormalizerBorrowed::new_nfd().normalize(text);
    let mut latin = false;
    let stripped = nfd
        .chars()
        .filter(|c| {
            if classes.get_u8(*c) > 0 {
                return !latin;
            }
            latin = c.is_ascii_alphabetic()
                || matches!(*c,'\u{c0}'..='\u{24f}'|'\u{1e00}'..='\u{1eff}');
            true
        })
        .collect::<String>();
    Cow::Owned(ComposingNormalizerBorrowed::new_nfc().normalize(&stripped).into_owned())
}
