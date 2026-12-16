//! Responsibilities: Define the versioned schema and deterministic token analyzers.
//! Not responsible for: Language normalization or query parsing.
//! Failure modes: Fields lose positions, weights, or multi-valued membership; short/CJK
//! grams disappear; analyzer/schema drift opens silently. Tested in contracts and recovery.

use crate::{PageDocument, TextField};
use tantivy::schema::{
    FAST, Field, INDEXED, IndexRecordOption, STRING, Schema, TextFieldIndexing, TextOptions,
};
use tantivy::{Index, TantivyDocument};

pub(crate) const SCHEMA_VERSION: u32 = 5;
pub(crate) const ANALYZER_VERSION: u32 = 3;

#[derive(Clone)]
pub(crate) struct Fields {
    pub text: [Field; 10],
    pub grams: Field,
    pub typo_bigrams: Field,
    pub id: Field,
    pub newest: Field,
    pub domain: Field,
    pub profiles: Field,
    pub profile_visits: Field,
    pub profile_newest: Field,
    pub profile_oldest: Field,
}
pub(crate) fn schema() -> (Schema, Fields) {
    let mut b = Schema::builder();
    let options = TextOptions::default().set_indexing_options(
        TextFieldIndexing::default()
            .set_tokenizer("normalized")
            .set_index_option(IndexRecordOption::WithFreqsAndPositions),
    );
    let text = TextField::NAMES.map(|name| b.add_text_field(name, options.clone()));
    let grams = b.add_text_field(
        "trigrams",
        TextOptions::default().set_indexing_options(
            TextFieldIndexing::default()
                .set_tokenizer("grams")
                .set_index_option(IndexRecordOption::WithFreqsAndPositions),
        ),
    );
    let fields = Fields {
        text,
        grams,
        typo_bigrams: b.add_text_field(
            "typo_bigrams",
            TextOptions::default().set_indexing_options(
                TextFieldIndexing::default()
                    .set_tokenizer("whitespace")
                    .set_fieldnorms(false)
                    .set_index_option(IndexRecordOption::Basic),
            ),
        ),
        id: b.add_u64_field("page_id", INDEXED | FAST),
        newest: b.add_i64_field("newest_visit_ms", FAST),
        domain: b.add_text_field("domain", STRING | FAST),
        profiles: b.add_u64_field("profile_ids", INDEXED | FAST),
        profile_visits: b.add_u64_field("profile_visits", FAST),
        profile_newest: b.add_u64_field("profile_newest", FAST),
        profile_oldest: b.add_u64_field("profile_oldest", FAST),
    };
    (b.build(), fields)
}
pub(crate) fn register(index: &Index) {
    index.tokenizers().register("normalized", crate::analyzer::PrefixTokenizer::default());
    index.tokenizers().register("grams", crate::analyzer::TrigramTokenizer);
}
impl Fields {
    pub fn document(&self, page: PageDocument) -> TantivyDocument {
        let mut doc = TantivyDocument::default();
        if let Some(values) = summary_values(&page) {
            for (visits, newest, oldest) in values {
                doc.add_u64(self.profile_visits, visits);
                doc.add_u64(self.profile_newest, newest);
                doc.add_u64(self.profile_oldest, oldest);
            }
        }
        doc.add_u64(self.id, page.page_id);
        doc.add_i64(self.newest, page.newest_visit_ms);
        doc.add_text(self.domain, page.domain);
        for profile in &page.profiles {
            doc.add_u64(self.profiles, profile.profile_id);
        }
        for (field, text) in self.text.into_iter().zip(page.text) {
            doc.add_text(field, text);
        }
        doc.add_text(self.grams, page.compact_text);
        doc.add_text(self.typo_bigrams, page.typo_bigrams);
        doc
    }
}

/// Each value carries its profile ID in the low bits, so a page's values need no order:
/// tantivy keeps a document's values in the order they were added today, but nothing says so.
const PROFILE_BITS: u32 = 24;
const PROFILE_MASK: u64 = (1 << PROFILE_BITS) - 1;
/// Visits, and how long before the page's newest visit a profile's newest and oldest were,
/// in ms.
const VALUE_LIMIT: u64 = 1 << (64 - PROFILE_BITS);

/// A profile's newest and oldest visits are stored as their distance from the page's newest:
/// one profile's pages are mostly its own, so the newest distance is mostly zero and packs
/// small. A page whose numbers do not fit (a profile ID past 2^24, 2^40 visits, visits 35
/// years apart) stores none, and the owner reads that page's visits from the archive instead.
fn summary_values(page: &PageDocument) -> Option<Vec<(u64, u64, u64)>> {
    let newest = page.profiles.iter().map(|p| p.newest_visit_ms).max()?;
    if newest != page.newest_visit_ms {
        return None;
    }
    page.profiles
        .iter()
        .map(|p| {
            let lag = u64::try_from(newest.checked_sub(p.newest_visit_ms)?).ok()?;
            let first = u64::try_from(newest.checked_sub(p.oldest_visit_ms)?).ok()?;
            (p.profile_id <= PROFILE_MASK
                && p.visits > 0
                && p.visits < VALUE_LIMIT
                && p.oldest_visit_ms <= p.newest_visit_ms
                && first < VALUE_LIMIT)
                .then_some((
                    (p.visits << PROFILE_BITS) | p.profile_id,
                    (lag << PROFILE_BITS) | p.profile_id,
                    (first << PROFILE_BITS) | p.profile_id,
                ))
        })
        .collect()
}

/// One stored value's profile and number.
pub(crate) fn unpack(value: u64) -> (u64, u64) {
    (value & PROFILE_MASK, value >> PROFILE_BITS)
}
