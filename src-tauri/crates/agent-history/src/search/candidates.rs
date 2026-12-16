//! A search's words count from the posting lists. Words without quotes: the records whose
//! selected roles hold every word, and the words' occurrences there. A phrase: its words at
//! consecutive positions of one role's field. Such a search reads only the records its snippets
//! show. A regex reads every selected record.
use super::{expression::Expression, index};
use crate::{Error, Result};
use std::collections::HashMap;
use tantivy::{
    DocId, DocSet, Searcher, SegmentReader, TERMINATED, Term,
    postings::{Postings, SegmentPostings},
    schema::IndexRecordOption,
};
use vault_store::CancelToken;

/// The words of a search in one source. The index holds each record's readable parts, cut into
/// words as search reads them, so its occurrence counts are the matches reading would find.
#[derive(Default)]
pub(super) struct Counted {
    /// The first records holding the words, in order, with how often each holds them.
    pub first: Vec<(i64, u64)>,
    /// Occurrences in the whole source.
    pub hits: u64,
}
impl Counted {
    fn note(&mut self, ordinal: i64, hits: u64, keep: usize) {
        self.hits += hits;
        let at = self.first.partition_point(|(o, _)| *o < ordinal);
        match self.first.get_mut(at) {
            // The same record in another role's field.
            Some((o, n)) if *o == ordinal => *n += hits,
            // A record pushed out never returns: `keep` earlier records stay ahead of it.
            _ if at < keep => {
                self.first.insert(at, (ordinal, hits));
                self.first.truncate(keep);
            }
            _ => {}
        }
    }
}
pub(super) type Counts = HashMap<i64, Counted>;

/// Which records of a selected source a search reads.
pub(super) enum Candidates {
    All,
    /// The first records holding the words; the rest are counted from the index.
    Counted(Counts),
}
impl Candidates {
    pub fn sources(&self) -> Option<Vec<i64>> {
        match self {
            Self::All => None,
            Self::Counted(map) => Some(map.keys().copied().collect()),
        }
    }
    pub fn holds(&self, projection: i64) -> bool {
        match self {
            Self::All => true,
            Self::Counted(map) => map.contains_key(&projection),
        }
    }
}
/// A search's words as the index holds them.
pub(super) struct IndexWords {
    /// Each word once, in the field of every selected role; the fields in the same order for
    /// every word.
    words: Vec<Vec<Term>>,
    /// A phrase's words in order, as places in `words`.
    phrase: Option<Vec<usize>>,
}
impl IndexWords {
    /// `None` for a regex, which has no words.
    pub fn new(
        opened: &index::Opened,
        expression: &Expression,
        roles: &[super::Role],
    ) -> Option<Self> {
        let mut words: Vec<Vec<Term>> = Vec::new();
        let mut order = Vec::new();
        for word in expression.terms() {
            let mut terms = Vec::new();
            for role in roles {
                let term = Term::from_field_text(opened.fields.readable[*role as usize], word);
                if !terms.contains(&term) {
                    terms.push(term);
                }
            }
            // A phrase may repeat a word; its postings are read once.
            let at = words.iter().position(|w| *w == terms).unwrap_or(words.len());
            if at == words.len() {
                words.push(terms);
            }
            order.push(at);
        }
        let phrase = matches!(expression, Expression::Phrase(_)).then_some(order);
        (!words.is_empty()).then_some(Self { words, phrase })
    }
    /// The occurrences of the words in the records holding them, per source, keeping the
    /// first `keep` of those records.
    pub fn counts(
        &self,
        searcher: &Searcher,
        opened: &index::Opened,
        keep: usize,
        cancel: &CancelToken,
    ) -> Result<Counts> {
        let mut result = Counts::new();
        for segment in searcher.segment_readers() {
            let projections =
                segment.fast_fields().u64("projection_id").map_err(|_| Error::IndexBehind)?;
            let ordinals = segment.fast_fields().u64("ordinal").map_err(|_| Error::IndexBehind)?;
            self.walk(segment, opened, cancel, |doc, hits| {
                let projection = projections.first(doc).ok_or(Error::IndexBehind)? as i64;
                let ordinal = ordinals.first(doc).ok_or(Error::IndexBehind)? as i64;
                result.entry(projection).or_default().note(ordinal, hits, keep);
                Ok(())
            })?;
        }
        index::checked(Ok(result), &opened.directory)
    }
    /// Calls `found` with each live record of `segment` that holds the words, in document
    /// order, and how often they occur in it. A document is one record; words without quotes
    /// may sit in different roles of it, a phrase stands in one.
    fn walk(
        &self,
        segment: &SegmentReader,
        opened: &index::Opened,
        cancel: &CancelToken,
        mut found: impl FnMut(DocId, u64) -> Result<()>,
    ) -> Result<()> {
        let option = match self.phrase {
            Some(_) => IndexRecordOption::WithFreqsAndPositions,
            None => IndexRecordOption::WithFreqs,
        };
        // Each word's postings in the fields that hold it, with the field's place.
        let mut words = Vec::with_capacity(self.words.len());
        for terms in &self.words {
            let mut postings = Vec::with_capacity(terms.len());
            for (field, term) in terms.iter().enumerate() {
                let inv = index::checked(segment.inverted_index(term.field()), &opened.directory)?;
                if let Some(list) = inv.read_postings(term, option)? {
                    postings.push((field, list));
                }
            }
            if postings.is_empty() {
                // No record of this segment holds the word.
                return Ok(());
            }
            words.push(postings);
        }
        // The first document at or after `target` holding the word, in any of its fields.
        fn seek(word: &mut [(usize, SegmentPostings)], target: DocId) -> DocId {
            word.iter_mut()
                .map(|(_, list)| if list.doc() < target { list.seek(target) } else { list.doc() })
                .min()
                .unwrap_or(TERMINATED)
        }
        let fields = self.words[0].len();
        let mut positions = vec![Vec::new(); words.len()];
        let mut target = 0;
        let mut steps = 0_u32;
        loop {
            steps = steps.wrapping_add(1);
            if steps % 4096 == 0 {
                cancel.check().map_err(|_| Error::Cancelled)?;
            }
            // Every word moves to the target or past it; one past it moves the target.
            let mut agreed = true;
            for word in &mut words {
                let doc = seek(word, target);
                if doc == TERMINATED {
                    return Ok(());
                }
                if doc > target {
                    target = doc;
                    agreed = false;
                    break;
                }
            }
            if !agreed {
                continue;
            }
            if !segment.is_deleted(target) {
                let hits = match &self.phrase {
                    None => words
                        .iter()
                        .flatten()
                        .filter(|(_, list)| list.doc() == target)
                        .map(|(_, list)| u64::from(list.term_freq()))
                        .sum(),
                    Some(order) => (0..fields)
                        .map(|f| phrase_hits(&mut words, order, f, target, &mut positions))
                        .sum(),
                };
                if hits > 0 {
                    found(target, hits)?;
                }
            }
            target += 1;
        }
    }
}

/// How often the phrase `order` stands in `field` of `doc`: its words at consecutive positions,
/// overlapping occurrences each counted, as reading finds them. The index leaves a gap between
/// two parts of one field, so a phrase never runs from one part into the next.
fn phrase_hits(
    words: &mut [Vec<(usize, SegmentPostings)>],
    order: &[usize],
    field: usize,
    doc: DocId,
    positions: &mut [Vec<u32>],
) -> u64 {
    for (word, at) in words.iter_mut().zip(positions.iter_mut()) {
        match word.iter_mut().find(|(f, list)| *f == field && list.doc() == doc) {
            Some((_, list)) => list.positions(at),
            None => return 0,
        }
    }
    let (first, rest) = order.split_first().expect("a phrase has a word");
    positions[*first]
        .iter()
        .filter(|&&start| {
            rest.iter()
                .zip(1..)
                .all(|(&word, offset)| positions[word].binary_search(&(start + offset)).is_ok())
        })
        .count() as u64
}

/// A large title posting list goes through the ordinary ordered traversal.
pub(super) fn titles(
    searcher: &Searcher,
    opened: &index::Opened,
    expr: &Expression,
) -> Result<Option<Vec<String>>> {
    use tantivy::{DocAddress, TantivyDocument, schema::Value};
    let mut best = None;
    for word in expr.terms() {
        let term = Term::from_field_text(opened.fields.title, word);
        let freq = index::checked(searcher.doc_freq(&term), &opened.directory)?;
        if best.as_ref().is_none_or(|(f, _)| freq < *f) {
            best = Some((freq, term));
        }
    }
    let Some((freq, term)) = best else { return Ok(None) };
    if freq > 128 {
        return Ok(None);
    }
    let mut ids = vec![];
    for (i, segment) in searcher.segment_readers().iter().enumerate() {
        let inv = index::checked(segment.inverted_index(opened.fields.title), &opened.directory)?;
        if let Some(mut docs) = inv.read_postings(&term, IndexRecordOption::Basic)? {
            while docs.doc() != TERMINATED {
                if !segment.is_deleted(docs.doc()) {
                    let doc: TantivyDocument = index::checked(
                        searcher.doc(DocAddress::new(i as u32, docs.doc())),
                        &opened.directory,
                    )?;
                    ids.push(
                        doc.get_first(opened.fields.card_id)
                            .and_then(|v| v.as_str())
                            .ok_or(Error::IndexBehind)?
                            .to_owned(),
                    );
                }
                docs.advance();
            }
        }
    }
    index::checked(Ok(Some(ids)), &opened.directory)
}
