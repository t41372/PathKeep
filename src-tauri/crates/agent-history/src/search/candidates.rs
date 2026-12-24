//! Count every matching record, retaining only the records needed to build
//! previews. A selective query can also narrow the catalog by indexed titles.
use super::rank::Proof;
use super::{delivery::SNIPPETS, expression::Matcher, index, postings, stream::Role};
use crate::{Error, Result};
use std::collections::HashMap;
use tantivy::{DocAddress, Searcher, TantivyDocument, schema::Value};
use vault_store::CancelToken;

#[derive(Default)]
pub(super) struct Counted {
    pub first: Vec<Preview>,
    pub proof: Proof,
    pub hits: u64,
}
pub(super) struct Preview {
    pub ordinal: i64,
    pub before: u64,
    pub hits: u64,
    pub exact: bool,
}
impl Counted {
    fn note(&mut self, mut entry: Preview, proof: &Proof) {
        self.proof.include(proof);
        entry.before = self.hits;
        self.hits += entry.hits;
        let at =
            self.first.partition_point(|p| (!p.exact, p.ordinal) < (!entry.exact, entry.ordinal));
        if at < SNIPPETS {
            self.first.insert(at, entry);
            self.first.truncate(SNIPPETS);
        }
    }
}
pub(super) enum Candidates {
    All,
    Counted(HashMap<i64, Counted>),
}
impl Candidates {
    pub fn holds(&self, projection: i64) -> bool {
        match self {
            Self::All => true,
            Self::Counted(map) => map.contains_key(&projection),
        }
    }
}

pub(super) fn records(
    opened: &index::Opened,
    searcher: &Searcher,
    matcher: &Matcher,
    roles: &[Role],
    cancel: &CancelToken,
    mut progress: impl FnMut() -> Result<()>,
    mut found: impl FnMut(i64, Preview, &Proof) -> Result<()>,
) -> Result<()> {
    let fields = roles.iter().map(|r| opened.fields.readable[*r as usize]).collect::<Vec<_>>();
    for segment in searcher.segment_readers() {
        let projections =
            segment.fast_fields().u64("projection_id").map_err(|_| Error::IndexBehind)?;
        let ordinals = segment.fast_fields().u64("ordinal").map_err(|_| Error::IndexBehind)?;
        postings::walk(
            segment,
            opened,
            &fields,
            &matcher.plan,
            cancel,
            &mut progress,
            |doc, hits, exact, proof| {
                let id = projections.first(doc).ok_or(Error::IndexBehind)? as i64;
                let ordinal = ordinals.first(doc).ok_or(Error::IndexBehind)? as i64;
                found(id, Preview { ordinal, hits, exact, before: 0 }, proof)
            },
        )?;
    }
    Ok(())
}

pub(super) fn select(
    opened: &index::Opened,
    searcher: &Searcher,
    matcher: &Matcher,
    roles: &[Role],
    cancel: &CancelToken,
    progress: impl FnMut() -> Result<()>,
) -> Result<Candidates> {
    if matcher.is_regex() || matcher.plan.needs_source() {
        return Ok(Candidates::All);
    }
    let mut counts = HashMap::<i64, Counted>::new();
    if !matcher.empty() {
        records(opened, searcher, matcher, roles, cancel, progress, |id, entry, proof| {
            counts.entry(id).or_default().note(entry, proof);
            Ok(())
        })?;
    }
    for source in counts.values_mut() {
        source.first.sort_by_key(|p| p.ordinal);
    }
    Ok(Candidates::Counted(counts))
}

/// Beyond the selective path the ordinary ordered traversal covers all titles.
pub(super) fn titles(
    searcher: &Searcher,
    opened: &index::Opened,
    matcher: &Matcher,
    cancel: &CancelToken,
) -> Result<Option<Vec<String>>> {
    if matcher.plan.needs_source() {
        return Ok(None);
    }
    let mut ids = vec![];
    for (i, segment) in searcher.segment_readers().iter().enumerate() {
        postings::walk(
            segment,
            opened,
            &[opened.fields.title],
            &matcher.plan,
            cancel,
            || Ok(()),
            |doc, _, _, _| {
                if ids.len() <= 128 {
                    let address = DocAddress::new(i as u32, doc);
                    let doc: TantivyDocument =
                        index::checked(searcher.doc(address), &opened.directory)?;
                    ids.push(
                        doc.get_first(opened.fields.card_id)
                            .and_then(|v| v.as_str())
                            .ok_or(Error::IndexBehind)?
                            .to_owned(),
                    );
                }
                Ok(())
            },
        )?;
        if ids.len() > 128 {
            return Ok(None);
        }
    }
    Ok(Some(ids))
}
