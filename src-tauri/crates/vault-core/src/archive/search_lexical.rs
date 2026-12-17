//! Shared lexical normalization for archive keyword recall.
//!
//! ## Responsibilities
//! - Normalize indexed document fields and user keyword queries through the
//!   same deterministic pipeline.
//! - Own Unicode NFKC, OpenCC-compatible Traditional-to-Simplified folding,
//!   lowercase normalization, compact text, and CJK gram generation.
//! - Validate Latin typo distance over every indexed candidate, without input windows.
//!
//! ## Not responsible for
//! - Ranking or pagination policy.
//! - Regex mode, which intentionally bypasses this analyzer.
//! - Semantic, embedding, pinyin, or user-learned query expansion.
//!
//! ## Dependencies
//! - ICU4X `icu_normalizer`, already present in the workspace dependency graph,
//!   for Unicode NFKC compatibility folding.
//! - Repo-owned OpenCC-compatible converter over official OpenCC dictionary
//!   assets for Traditional/Simplified Chinese search normalization.
//! - Standard library Unicode lowercase and character classification.
//!
//! ## Performance notes
//! - ICU4X NFKC uses compiled data already linked into the binary by the
//!   existing URL/IDNA stack.
//! - A typo search with nothing in the index to narrow it checks every page, so the check runs
//!   in one pass over each field with bit-parallel edit distance (Myers, as Hyyrö gives it)
//!   instead of a distance table per text window.
//! - OpenCC dictionary assets are parsed once per process and reused across
//!   projection rows, avoiding per-row converter initialization.

use super::search_opencc::simplified_script_variants;
use icu_normalizer::ComposingNormalizerBorrowed;
use std::collections::BTreeSet;

pub(crate) const FUZZY_MIN_CHARS: usize = 4;
const QUERY_ALIASES: &[(&str, &[&str])] =
    &[("gh", &["github"]), ("yt", &["youtube"]), ("pr", &["pull request"])];

/// Derived document fields stored in the rebuildable search projection.
pub(crate) struct LexicalDocument {
    pub normalized_url: String,
    pub normalized_title: String,
    pub normalized_search_terms: String,
    pub compact_text: String,
    pub cjk_grams: String,
}

/// A Latin spelling the query may be a typo of, checked without a candidate or text window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FuzzyTarget {
    pub text: String,
    /// How far a page's text may differ.
    pub edits: usize,
    chars: Vec<char>,
    /// For each ASCII character, the target positions that hold it. Present for targets of up
    /// to 64 characters, which fit one machine word; longer ones use the distance table.
    positions: Option<Box<[u64; 128]>>,
}

impl FuzzyTarget {
    /// Whether a page this close can share no trigram with the target, so the index has to
    /// visit the pages that share none. Each edit can destroy three grams. This reads the full
    /// allowance for the target's length, not `edits`: the index keeps accents (`déjàvu`) that
    /// the check folds away, so a page can differ from the target by more than its edits.
    pub(crate) fn can_lose_every_gram(&self) -> bool {
        let length = self.text.chars().count();
        length <= max_allowed_distance(length) * 3 + 2
    }

    fn new(text: String, edits: usize) -> Self {
        let chars = text.chars().collect::<Vec<_>>();
        let positions = (chars.len() <= 64 && chars.iter().all(char::is_ascii)).then(|| {
            let mut positions = Box::new([0u64; 128]);
            for (index, character) in chars.iter().enumerate() {
                positions[*character as usize] |= 1 << index;
            }
            positions
        });
        Self { text, edits, chars, positions }
    }

    /// Whether any field of the document holds this text, within the allowed edits.
    pub(crate) fn is_near(&self, document: &FuzzyDocument<'_>) -> bool {
        let fields =
            [document.normalized_title, document.normalized_url, document.normalized_search_terms];
        let Some(positions) = self.positions.as_deref() else {
            return fields.into_iter().any(|field| near_token(&self.chars, self.edits, field))
                || near_compact(&self.text, &self.chars, self.edits, document.compact_text);
        };
        let words = |field: &str| {
            field
                .split(|character: char| !character.is_alphanumeric())
                .any(|word| self.word_within(positions, word))
        };
        // A text within `edits` of the target is at least `len - edits` long, so a run that has
        // one is a match unless that could be shorter than the four letters a window needs.
        let short = self.chars.len().saturating_sub(self.edits) < FUZZY_MIN_CHARS;
        fields.into_iter().any(words)
            || document.compact_text.split_whitespace().any(|run| {
                run.contains(&self.text)
                    || (self.inside_within(positions, run)
                        && (!short || near_compact(&self.text, &self.chars, self.edits, run)))
            })
    }

    /// Whether the whole word is within the edits of the target.
    fn word_within(&self, positions: &[u64; 128], word: &str) -> bool {
        !word.is_empty() && self.distances(positions, word, true).last() <= Some(self.edits)
    }

    /// Whether some stretch of `run` is within the edits of the target.
    fn inside_within(&self, positions: &[u64; 128], run: &str) -> bool {
        self.distances(positions, run, false).any(|distance| distance <= self.edits)
    }

    /// The edit distance from the target to `text` read up to each of its characters: to the
    /// whole prefix when `whole`, otherwise to the closest stretch that ends there.
    fn distances<'a>(
        &self,
        positions: &'a [u64; 128],
        text: &'a str,
        whole: bool,
    ) -> impl Iterator<Item = usize> + 'a {
        let last = 1u64 << (self.chars.len() - 1);
        let (mut up, mut down, mut distance) = (!0u64, 0u64, self.chars.len());
        text.chars().map(move |character| {
            let equal = positions.get(character as usize).copied().unwrap_or(0);
            let vertical = equal | down;
            let horizontal = ((equal & up).wrapping_add(up) ^ up) | equal;
            let mut grew = down | !(horizontal | up);
            let mut shrank = up & horizontal;
            if grew & last != 0 {
                distance += 1;
            } else if shrank & last != 0 {
                distance -= 1;
            }
            grew = (grew << 1) | u64::from(whole);
            shrank <<= 1;
            up = shrank | !(vertical | grew);
            down = grew & vertical;
            distance
        })
    }
}

/// Borrowed search projection fields used by the Rust-side typo check.
pub(crate) struct FuzzyDocument<'a> {
    pub normalized_url: &'a str,
    pub normalized_title: &'a str,
    pub normalized_search_terms: &'a str,
    pub compact_text: &'a str,
}

/// Builds all normalized projection fields for one canonical URL document.
///
/// `notes` + `tags` are the user-authored annotation text. They do NOT feed the field-specific
/// `normalized_url`/`normalized_title`/`normalized_search_terms` columns (those stay url/title/search-term
/// only, so `intitle:`/`inurl:` filters never leak into notes), but they DO fold into the field-agnostic
/// `compact_text` (trigram plane) and `cjk_grams` (term-FTS gram plane). That is what makes a
/// contiguous-CJK note like "meta 的设计系统" recallable by a plain "设计系统" search — PathKeep's CJK
/// recall is entirely gram/trigram-based, so the unicode61 `notes_text`/`tags_text` columns alone could
/// only ever serve Latin. Empty notes/tags contribute nothing.
pub(crate) fn analyze_document(
    url: &str,
    title: &str,
    search_terms: &str,
    notes: &str,
    tags: &str,
) -> LexicalDocument {
    let normalized_url = normalize_text(url);
    let normalized_title = normalize_text(title);
    let normalized_search_terms = normalize_text(search_terms);
    let normalized_notes = normalize_text(notes);
    let normalized_tags = normalize_text(tags);
    let compact_variants = normalized_url
        .variants
        .iter()
        .chain(normalized_title.variants.iter())
        .chain(normalized_search_terms.variants.iter())
        .chain(normalized_notes.variants.iter())
        .chain(normalized_tags.variants.iter())
        .flat_map(|value| value.split('|').map(compact_text))
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    let compact_text = compact_variants
        .iter()
        .filter(|value| !value.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    let cjk_grams = cjk_grams_for_fields(compact_variants.iter().map(String::as_str));

    LexicalDocument {
        normalized_url: normalized_url.index_text(),
        normalized_title: normalized_title.index_text(),
        normalized_search_terms: normalized_search_terms.index_text(),
        compact_text,
        cjk_grams,
    }
}

/// Enrichment joins the same compact/gram projection without changing field-specific text.
pub(crate) fn append_enrichment(document: &mut LexicalDocument, text: &str) {
    for variant in normalize_text(text).variants {
        for part in variant.split('|') {
            let compact = compact_text(part);
            if !compact.is_empty() {
                document.compact_text.push(' ');
                document.compact_text.push_str(&compact);
            }
        }
    }
    document.cjk_grams = cjk_grams_for_fields(document.compact_text.split_whitespace());
}

/// Produces normalized text variants for SQL-side advanced query filters.
///
/// These filters intentionally reuse the keyword analyzer's NFKC/OpenCC/lowercase
/// path so `-設定`, exact phrases, and field operators do not silently drift from
/// the indexed keyword recall semantics.
pub(crate) fn normalized_filter_terms(raw: &str) -> Vec<String> {
    normalize_text(raw).variants.into_iter().fold(Vec::<String>::new(), |mut unique, variant| {
        let trimmed = variant.trim();
        if !trimmed.is_empty() {
            push_unique(&mut unique, trimmed.to_string());
        }
        unique
    })
}

/// Produces normalized and compact variants for field-agnostic advanced filters.
///
/// Exact and exclusion filters can check the compact projection, unlike
/// `intitle:` or `inurl:` where compact variants would make a single field
/// predicate too strict.
pub(crate) fn normalized_compact_filter_terms(raw: &str) -> Vec<String> {
    normalize_text(raw).variants.into_iter().fold(Vec::<String>::new(), |mut unique, variant| {
        let trimmed = variant.trim();
        if !trimmed.is_empty() {
            push_unique(&mut unique, trimmed.to_string());
        }
        let compact = compact_text(trimmed);
        if !compact.is_empty() {
            push_unique(&mut unique, compact);
        }
        unique
    })
}

struct NormalizedText {
    variants: Vec<String>,
}

impl NormalizedText {
    fn index_text(&self) -> String {
        self.variants.join(" ")
    }
}

fn normalize_text(raw: &str) -> NormalizedText {
    let without_nuls = raw.replace('\0', "");
    let nfkc = ComposingNormalizerBorrowed::new_nfkc().normalize(&without_nuls).to_string();
    let variants = simplified_script_variants(&nfkc)
        .into_iter()
        .map(|variant| variant.to_lowercase())
        .fold(Vec::<String>::new(), |mut unique, variant| {
            if !unique.iter().any(|existing| existing == &variant) {
                unique.push(variant);
            }
            unique
        });
    NormalizedText { variants }
}

fn expand_query_aliases(variants: Vec<String>) -> Vec<String> {
    variants.into_iter().fold(Vec::<String>::new(), |mut unique, variant| {
        push_unique(&mut unique, variant.clone());
        for alias in aliases_for_variant(&variant) {
            push_unique(&mut unique, alias);
        }
        unique
    })
}

fn aliases_for_variant(variant: &str) -> Vec<String> {
    let compact = compact_text(variant);
    QUERY_ALIASES
        .iter()
        .find(|(alias, _)| *alias == compact)
        .map(|(_, expansions)| {
            expansions.iter().map(|expansion| (*expansion).to_string()).collect()
        })
        .unwrap_or_default()
}

fn compact_text(normalized: &str) -> String {
    normalized.chars().filter(|character| character.is_alphanumeric()).collect()
}

/// The typo targets of a word, or of several words read as one (`git hubb`). CJK and words
/// under four letters have none: they can only match as written.
///
/// Edits stop short of the shortest word as typed, so `e-comerce` is one word, not `e` and
/// `comerce`. Otherwise they could delete it, and `typescript api` would match every TypeScript
/// page, with `api` nowhere on it.
pub(crate) fn fuzzy_targets(raw: &str) -> Vec<FuzzyTarget> {
    let mut targets = Vec::new();
    for variant in query_variants(raw) {
        let tokens = normalized_tokens(&variant);
        let text = compact_text(&tokens);
        if !is_latin_fuzzy_target(&text) {
            continue;
        }
        let shortest = variant
            .split_whitespace()
            .map(|word| compact_text(word).chars().count())
            .filter(|length| *length > 0)
            .min()
            .unwrap_or(0);
        let edits = max_allowed_distance(text.chars().count()).min(shortest.saturating_sub(1));
        let target = FuzzyTarget::new(text, edits);
        if !targets.contains(&target) {
            targets.push(target);
        }
    }
    targets
}

fn is_latin_fuzzy_target(compact: &str) -> bool {
    let count = compact.chars().count();
    count >= FUZZY_MIN_CHARS
        && compact.chars().any(|character| character.is_ascii_alphabetic())
        && compact.chars().all(|character| character.is_ascii_alphanumeric())
}

fn near_token(target: &[char], edits: usize, field: &str) -> bool {
    let mut token_chars = Vec::new();
    field.split(|character: char| !character.is_alphanumeric()).any(|token| {
        token_chars.clear();
        token_chars.extend(token.chars());
        !token_chars.is_empty() && bounded_edit_distance(target, &token_chars, edits).is_some()
    })
}

fn near_compact(text: &str, target: &[char], edits: usize, compact: &str) -> bool {
    let min_window = target.len().saturating_sub(edits).max(FUZZY_MIN_CHARS);
    compact.split_whitespace().any(|run| {
        if run.contains(text) {
            return true;
        }
        let chars = run.chars().collect::<Vec<_>>();
        let max_window = target.len().saturating_add(edits).min(chars.len());
        (min_window..=max_window).any(|length| {
            chars
                .windows(length)
                .any(|window| bounded_edit_distance(target, window, edits).is_some())
        })
    })
}

/// How far a target of this length may be from a page's text.
fn max_allowed_distance(target_len: usize) -> usize {
    match target_len {
        0..=3 => 0,
        4..=5 => 1,
        6..=9 => 2,
        10..=16 => 3,
        _ => 4,
    }
}

/// Whether two texts are at most `max_distance` insertions, deletions or substitutions apart.
pub(crate) fn within_edits(left: &[char], right: &[char], max_distance: usize) -> bool {
    bounded_edit_distance(left, right, max_distance).is_some()
}

fn bounded_edit_distance(left: &[char], right: &[char], max_distance: usize) -> Option<usize> {
    if left.len().abs_diff(right.len()) > max_distance {
        return None;
    }
    if left == right {
        return Some(0);
    }
    let outside = max_distance + 1;
    let mut previous = vec![outside; right.len() + 1];
    let mut current = vec![outside; right.len() + 1];
    for (column, value) in previous.iter_mut().enumerate().take(max_distance + 1) {
        *value = column;
    }
    for (index, ch) in left.iter().enumerate() {
        let row = index + 1;
        let first = row.saturating_sub(max_distance).max(1);
        let last = (row + max_distance).min(right.len());
        current[0] = row.min(outside);
        if first > 1 {
            current[first - 1] = outside;
        }
        if last < right.len() {
            current[last + 1] = outside;
        }
        let mut row_min = current[0];
        for column in first..=last {
            current[column] = (current[column - 1] + 1)
                .min(previous[column] + 1)
                .min(previous[column - 1] + usize::from(*ch != right[column - 1]));
            row_min = row_min.min(current[column]);
        }
        if row_min > max_distance {
            return None;
        }
        std::mem::swap(&mut previous, &mut current);
    }
    (previous[right.len()] <= max_distance).then_some(previous[right.len()])
}

fn push_unique(values: &mut Vec<String>, value: String) {
    if !values.iter().any(|existing| existing == &value) {
        values.push(value);
    }
}

fn cjk_grams_for_fields<'a>(fields: impl IntoIterator<Item = &'a str>) -> String {
    let mut grams = BTreeSet::new();
    for field in fields {
        for run in cjk_runs(field) {
            add_cjk_grams(&run, &mut grams);
        }
    }
    grams.into_iter().collect::<Vec<_>>().join(" ")
}
/// Shares the projection's script boundaries with the typed query adapter.
pub(crate) fn cjk_runs(text: &str) -> Vec<Vec<char>> {
    let mut runs = Vec::new();
    let mut current = Vec::new();
    for ch in text.chars() {
        if is_cjk(ch) {
            current.push(ch);
        } else if !current.is_empty() {
            runs.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        runs.push(current);
    }
    runs
}

fn add_cjk_grams(run: &[char], grams: &mut BTreeSet<String>) {
    for size in [2usize, 3usize] {
        if run.len() < size {
            continue;
        }
        for window in run.windows(size) {
            grams.insert(window.iter().collect::<String>());
        }
    }
}

fn is_cjk(character: char) -> bool {
    matches!(
        character,
        '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{2A6DF}'
            | '\u{2A700}'..='\u{2B73F}'
            | '\u{2B740}'..='\u{2B81F}'
            | '\u{2B820}'..='\u{2CEAF}'
            | '\u{2CEB0}'..='\u{2EBEF}'
            | '\u{30000}'..='\u{3134F}'
    )
}

/// Shared tokenization for Tantivy's whitespace-only analyzer. ICU owns accent
/// decomposition; the existing NFKC/OpenCC pipeline still owns script folding.
pub(crate) fn index_tokens(raw: &str) -> String {
    normalize_text(raw)
        .variants
        .iter()
        .map(|variant| normalized_tokens(variant))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Tokenizes an already folded variant without making phrase positions cross variants.
pub(crate) fn normalized_tokens(raw: &str) -> String {
    let ccc = icu_normalizer::properties::CanonicalCombiningClassMapBorrowed::new();
    let decomposer = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
    let mut result = String::new();
    for ch in decomposer.normalize(raw).chars().filter(|ch| ccc.get_u8(*ch) == 0) {
        if is_cjk(ch) {
            if !result.ends_with(' ') && !result.is_empty() {
                result.push(' ');
            }
            result.push(ch);
            result.push(' ');
        } else if ch == '|' {
            if !result.ends_with(' ') && !result.is_empty() {
                result.push(' ');
            }
            result.push_str("| ");
        } else if ch.is_alphanumeric() {
            result.push(ch);
        } else if !result.ends_with(' ') && !result.is_empty() {
            result.push(' ');
        }
    }
    result.trim().to_owned()
}

pub(crate) fn query_variants(raw: &str) -> Vec<String> {
    expand_query_aliases(normalize_text(raw).variants)
}
pub(crate) fn contains_cjk(raw: &str) -> bool {
    raw.chars().any(is_cjk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_validation_has_no_query_length_or_document_prefix_window() {
        let target = "a".repeat(80) + "bcdef";
        let candidate = "a".repeat(80) + "bcxef";
        assert!(fuzzy_targets(&target)[0].is_near(&FuzzyDocument {
            normalized_url: "",
            normalized_title: &candidate,
            normalized_search_terms: "",
            compact_text: ""
        }));
        let text = "z".repeat(600) + " gihub";
        assert!(fuzzy_targets("github")[0].is_near(&FuzzyDocument {
            normalized_url: "",
            normalized_title: "",
            normalized_search_terms: "",
            compact_text: &text
        }));
    }
    /// The one-pass check gives the window-by-window answer. Ways it could differ: a stretch
    /// shorter than four letters accepted for a four-letter target; a word matched as part of
    /// itself; a character outside ASCII, or a separator, taken as a letter; a run shorter than
    /// the target; no edits allowed; a target longer than one machine word.
    #[test]
    fn one_pass_check_equals_the_window_reference() {
        let reference = |target: &FuzzyTarget, document: &FuzzyDocument<'_>| {
            [document.normalized_title, document.normalized_url, document.normalized_search_terms]
                .into_iter()
                .any(|field| near_token(&target.chars, target.edits, field))
                || near_compact(&target.text, &target.chars, target.edits, document.compact_text)
        };
        let check = |target: &FuzzyTarget, text: &str| {
            let as_word = FuzzyDocument {
                normalized_url: "",
                normalized_title: text,
                normalized_search_terms: "",
                compact_text: "",
            };
            let as_run = FuzzyDocument { compact_text: text, normalized_title: "", ..as_word };
            for document in [as_word, as_run] {
                assert_eq!(
                    target.is_near(&document),
                    reference(target, &document),
                    "{target:?} in {text:?}"
                );
            }
        };
        let spell = |mut value: usize, length: usize, alphabet: &[char]| {
            (0..length)
                .map(|_| {
                    let character = alphabet[value % alphabet.len()];
                    value /= alphabet.len();
                    character
                })
                .collect::<String>()
        };
        let texts = (0..=5)
            .flat_map(|length| (0..5usize.pow(length)).map(move |value| (value, length as usize)))
            .map(|(value, length)| spell(value, length, &['a', 'b', 'é', ' ', '-']))
            .collect::<Vec<_>>();
        for length in 4..=6 {
            for value in 0..1 << length {
                for edits in 0..length.min(4) {
                    let target = FuzzyTarget::new(spell(value, length, &['a', 'b']), edits);
                    assert!(target.positions.is_some());
                    for text in &texts {
                        check(&target, text);
                    }
                }
            }
        }
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = |bound: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize % bound
        };
        for length in [10, 16, 64, 65] {
            for _ in 0..2_000 {
                let edits = next(5);
                let target = FuzzyTarget::new(spell(next(usize::MAX), length, &['a', 'b']), edits);
                assert_eq!(target.positions.is_some(), length <= 64);
                let mut text = target.text.clone();
                for _ in 0..next(6) {
                    let at = text.char_indices().nth(next(text.chars().count())).map(|(i, _)| i);
                    match (next(3), at) {
                        (0, Some(at)) => {
                            text.remove(at);
                        }
                        (1, Some(at)) => text.insert(at, ['a', 'b', 'é', ' '][next(4)]),
                        _ => text.push(['a', 'b', '-'][next(3)]),
                    }
                }
                check(&target, &text);
            }
        }
    }

    #[test]
    fn distance_bands_equal_an_exhaustive_reference() {
        let words = (0..81usize)
            .map(|mut value| {
                let mut word = Vec::new();
                for _ in 0..4 {
                    word.push(['a', 'b', 'c'][value % 3]);
                    value /= 3;
                }
                word
            })
            .collect::<Vec<_>>();
        for left in &words {
            for right in &words {
                let mut table = vec![vec![0; right.len() + 1]; left.len() + 1];
                for (i, row) in table.iter_mut().enumerate() {
                    row[0] = i;
                }
                for (j, value) in table[0].iter_mut().enumerate() {
                    *value = j;
                }
                for i in 1..=left.len() {
                    for j in 1..=right.len() {
                        table[i][j] = (table[i - 1][j] + 1)
                            .min(table[i][j - 1] + 1)
                            .min(table[i - 1][j - 1] + usize::from(left[i - 1] != right[j - 1]));
                    }
                }
                let expected = table[left.len()][right.len()];
                for bound in 0..=4 {
                    assert_eq!(
                        bounded_edit_distance(left, right, bound),
                        (expected <= bound).then_some(expected)
                    );
                }
            }
        }
    }
}
