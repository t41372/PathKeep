//! Responsibilities: prove which pages a typo proof (`Ast::Near`) claims.
//! Not responsible for: what a typo search accepts (vault-core) or ranking.
//! Failure modes, written down before the code: a prefix passes for a whole word; a word
//! further than the edits passes; a hashed long word passes; a prefix with a non-ASCII letter
//! passes; a prefix shorter than asked passes; a word only in notes, tags or enrichment passes;
//! more edits than the proof supports build anyway.
mod support;
use support::*;
use vault_search::*;

fn near(text: &str, distance: u8, prefix_min_chars: Option<usize>) -> Ast {
    Ast::Near { text: text.into(), distance, prefix_min_chars }
}

#[test]
fn a_proof_claims_only_words_and_long_ascii_prefixes_within_the_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let long = format!("archivex{}", "y".repeat(140));
    let mut docs: Vec<_> = [
        (1, "archive"),
        (2, "archives"),
        (3, "architecture"),
        (4, "arc"),
        (5, "archivé"),
        (6, "ärchive"),
        (7, long.as_str()),
        (8, "unrelated"),
        // Only its prefix `ärchive` is one edit away, and that prefix is not ASCII.
        (11, "ärchivelog"),
    ]
    .into_iter()
    .map(|(id, word)| {
        let mut page = PageDocument::new(id);
        page.text[TextField::NormalizedTitle as usize] = format!("intro {word}");
        page
    })
    .collect();
    // In the URL and search terms too; never in notes.
    docs[7].text[TextField::Notes as usize] = "archive".into();
    let mut url = PageDocument::new(9);
    url.text[TextField::NormalizedUrl as usize] = "example archive".into();
    let mut terms = PageDocument::new(10);
    terms.text[TextField::NormalizedSearchTerms as usize] = "archive".into();
    docs.extend([url, terms]);
    let index = create(tmp.path(), docs);
    let found = |ast| {
        let mut ids = ids(&session(&index, ast));
        ids.sort_unstable();
        ids
    };
    assert_eq!(found(near("archive", 1, None)), [1, 2, 5, 6, 9, 10], "whole words");
    assert_eq!(found(near("archive", 1, Some(4))), [1, 2, 3, 5, 6, 7, 9, 10], "and prefixes");
    assert_eq!(found(near("archive", 1, Some(8))), [1, 2, 5, 6, 7, 9, 10], "longer prefixes");
    assert_eq!(found(near("archive", 0, None)), [1, 9, 10], "no edits");
    assert_eq!(found(near("archve", 2, Some(4))), [1, 2, 3, 5, 6, 7, 9, 10], "two edits");
    assert!(matches!(
        index.search(near("archive", Ast::NEAR_MAX_DISTANCE + 1, None), Filters::default()),
        Err(Error::Input(_))
    ));
}
