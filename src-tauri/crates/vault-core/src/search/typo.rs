//! Necessary short-gram predicates for the canonical typo verifier. Its token and compact
//! window checks still decide membership, and the original posting query supplies scores.
use super::query::FuzzyQuery;
use crate::archive::search_lexical::{FuzzyTarget, normalized_tokens};
use std::collections::BTreeSet;
use vault_search::{Ast, PageDocument, TextField};

fn usable(pair: &[u8]) -> bool {
    pair.iter().all(u8::is_ascii_alphanumeric) && pair.iter().any(u8::is_ascii_alphabetic)
}

/// Token fields already passed through index_tokens. The compact verifier additionally
/// folds accents and splits runs; pair boundaries must agree with that same representation.
pub(super) fn pairs(doc: &PageDocument) -> BTreeSet<[u8; 2]> {
    let compact = normalized_tokens(&doc.compact_text);
    let mut unique = BTreeSet::new();
    for field in [
        &doc.text[TextField::NormalizedUrl as usize],
        &doc.text[TextField::NormalizedTitle as usize],
        &doc.text[TextField::NormalizedSearchTerms as usize],
        &compact,
    ] {
        for pair in field.as_bytes().windows(2).filter(|pair| usable(pair)) {
            unique.insert([pair[0], pair[1]]);
        }
    }
    unique
}

impl FuzzyQuery {
    /// What, in the pinned index, settles that a page matches without reading it: an exact
    /// part's own postings, and for a target within two edits a word of the URL, title or
    /// search terms within the edits (the check's word test), or a word starting with an
    /// ASCII prefix of four letters or more within them (a stretch of the compact text the
    /// check's window test accepts; the compact text holds those words' letters in a row).
    /// None when some part has no proof; such pages are checked one by one.
    pub(super) fn proof(&self) -> Option<Ast> {
        match self {
            Self::Exact(ast) => Some(ast.clone()),
            Self::Near(target) => {
                let distance = u8::try_from(target.edits).ok()?;
                (distance <= Ast::NEAR_MAX_DISTANCE).then(|| Ast::Near {
                    text: target.text.clone(),
                    distance,
                    prefix_min_chars: Some(crate::archive::search_lexical::FUZZY_MIN_CHARS),
                })
            }
            Self::All(parts) => {
                Some(Ast::And(parts.iter().map(Self::proof).collect::<Option<_>>()?))
            }
            Self::Any(parts) => {
                let proofs: Vec<_> = parts.iter().filter_map(Self::proof).collect();
                (!proofs.is_empty()).then_some(Ast::Or(proofs))
            }
        }
    }

    /// Rules out, in the pinned index, the nominees that cannot match: the pair condition
    /// holds for a target of any length, not only one whose edits can destroy every trigram.
    /// A long target nominates every page sharing one trigram with it, which at 14.4M visits
    /// was nearly all of them (a misspelled rare word read 2.9M pages, 22-30 s).
    pub(super) fn candidate_filter(&self) -> Option<Ast> {
        self.has_target().then(|| self.prefilter()).flatten()
    }
    /// None means the legacy candidate universe. An unproved alternative retains the walk.
    fn prefilter(&self) -> Option<Ast> {
        match self {
            Self::Exact(ast) => Some(ast.clone()),
            Self::Near(target) => near(target),
            Self::All(parts) => {
                Some(Ast::And(parts.iter().map(Self::prefilter).collect::<Option<_>>()?))
            }
            Self::Any(parts) => {
                Some(Ast::Or(parts.iter().map(Self::prefilter).collect::<Option<_>>()?))
            }
        }
    }
}

fn near(target: &FuzzyTarget) -> Option<Ast> {
    let mut clauses = Vec::new();
    for offset in [0, 1] {
        // Each insertion, deletion or substitution can break at most one disjoint pair.
        // Both alignments are necessary, independently. Repeated pairs count only once.
        let pairs: BTreeSet<_> = target.text.as_bytes()[offset..]
            .chunks_exact(2)
            .filter(|pair| usable(pair))
            .map(|pair| std::str::from_utf8(pair).expect("ASCII target").to_owned())
            .collect();
        if pairs.len() > target.edits {
            clauses.push(Ast::Bigrams {
                minimum_match: pairs.len() - target.edits,
                pairs: pairs.into_iter().collect(),
            });
        }
    }
    (!clauses.is_empty()).then_some(Ast::And(clauses))
}
