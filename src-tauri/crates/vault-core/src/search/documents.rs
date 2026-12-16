//! Responsibilities: stream normalized canonical documents into index batches, and build
//! the documents a text check reads, with only the fields it reads.
//! Not responsible for: committing the index or deciding query eligibility.
//! Failure modes: raw punctuation/accents fail token matching, invisible pages survive,
//! profiles duplicate documents, an interrupted stream appears complete, a rebuild copies a
//! page's stored visit summary without checking it against the visits, a batch gives a page
//! a first visit that is not its first visible one, or reads a busy page's whole history to
//! find it; a text check leaves out a field it reads, which is then blank, and a matching
//! page is dropped.
//! Tests: search::tests, search::summary_tests and archive::search_documents::tests.

use crate::archive::search_lexical::index_tokens;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use vault_search::{Batch, PageDocument, ProfileVisits, TextField};
use vault_store::{Result, Session};

/// The text columns of `search_documents`, in `TextField` order.
const TEXT_COLUMNS: [&str; TextField::ALL.len()] = [
    "d.url",
    "d.title",
    "d.search_terms",
    "d.normalized_url",
    "d.normalized_title",
    "d.normalized_search_terms",
    "d.cjk_grams",
    "d.enrichment_text",
    "d.notes_text",
    "d.tags_text",
];

/// The text fields a text check reads. Tokenizing a field costs more than reading the
/// whole row, and a typo search can check every page of the archive with three of the ten.
/// A field left out is blank in the document, so a check must never read one it left out
/// (`query::fields_read` mirrors `query::matches_document` for that).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Fields([bool; TextField::ALL.len()]);
impl Fields {
    pub(super) const ALL: Self = Self([true; TextField::ALL.len()]);
    pub(super) const NONE: Self = Self([false; TextField::ALL.len()]);
    /// Where a typo is looked for: the normalized URL, title and search terms (with the
    /// compact text, which every check reads).
    pub(super) const TYPO: Self = Self::NONE
        .with(TextField::NormalizedUrl)
        .with(TextField::NormalizedTitle)
        .with(TextField::NormalizedSearchTerms);
    pub(super) const fn with(mut self, field: TextField) -> Self {
        self.0[field as usize] = true;
        self
    }
    pub(super) fn union(self, other: Self) -> Self {
        Self(std::array::from_fn(|index| self.0[index] || other.0[index]))
    }
}

/// The columns `document` reads, with `''` in place of a text column left out: every column
/// keeps its position, and a left-out column is neither read from the archive nor tokenized.
pub(super) fn columns(fields: Fields) -> String {
    let text = TEXT_COLUMNS
        .iter()
        .zip(fields.0)
        .map(|(column, read)| if read { *column } else { "''" })
        .collect::<Vec<_>>()
        .join(",");
    format!("d.page_id,{text},d.compact_text,d.newest_visit_ms,d.domain")
}

pub(super) fn watermark(s: &Session<'_>) -> Result<u64> {
    s.query_one(
        "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name='search_outbox'),0)",
        (),
        |r| Ok(r.get::<i64>(0)? as u64),
    )
}

pub(super) fn document(row: &vault_store::Row) -> Result<PageDocument> {
    let mut doc = PageDocument::new(row.get::<i64>(0)? as u64);
    for (index, text) in doc.text.iter_mut().enumerate() {
        let source = row.get::<String>(index + 1)?;
        // An empty field tokenizes to nothing; most pages have no notes, tags or search terms.
        *text = if index == TextField::CjkGrams as usize || source.is_empty() {
            source
        } else {
            index_tokens(&source)
        };
    }
    doc.compact_text = row.get(11)?;
    doc.newest_visit_ms = row.get(12)?;
    doc.domain = row.get::<Option<String>>(13)?.unwrap_or_default();
    Ok(doc)
}

fn index_document(row: &vault_store::Row) -> Result<PageDocument> {
    let mut doc = document(row)?;
    let pairs = super::typo::pairs(&doc);
    doc.typo_bigrams.reserve(pairs.len() * 3);
    for [a, b] in pairs {
        doc.typo_bigrams.push(char::from(a));
        doc.typo_bigrams.push(char::from(b));
        doc.typo_bigrams.push(' ');
    }
    Ok(doc)
}

pub(super) fn batch(s: &Session<'_>, after: u64) -> Result<Option<Batch>> {
    let events = s.query(
        "SELECT seq,page_id FROM search_outbox WHERE seq>?1 ORDER BY seq LIMIT 10000",
        [after as i64],
        |r| Ok((r.get::<i64>(0)? as u64, r.get::<i64>(1)?)),
    )?;
    let Some(&(last_seq, _)) = events.last() else { return Ok(None) };
    let mut ids = events.into_iter().map(|(_, id)| id).collect::<Vec<_>>();
    ids.sort_unstable();
    ids.dedup();
    let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
    let sql = format!(
        "SELECT {} FROM search_documents d WHERE d.page_id IN ({placeholders}) AND d.newest_visit_ms IS NOT NULL ORDER BY d.page_id",
        columns(Fields::ALL)
    );
    let mut upserts = s.query(&sql, ids.clone(), index_document)?;
    // The writers that changed these pages updated their summaries in the same transaction
    // (`archive::search_documents`). Recounting the visits here instead would re-read a
    // busy page's whole history on every batch of an import.
    let mut summaries = summaries(
        s,
        &format!(
            "SELECT {SUMMARY_COLUMNS} FROM search_document_profiles WHERE page_id IN ({placeholders})"
        ),
        ids.clone(),
    )?;
    let mut first = BTreeMap::new();
    s.for_each(
        &format!("{FIRST_VISITS} ({placeholders}) GROUP BY p.id,u.source_profile_id"),
        ids.clone(),
        |r| {
            if let Some(time) = r.get::<Option<i64>>(2)? {
                first.insert((r.get::<i64>(0)? as u64, r.get::<i64>(1)? as u64), time);
            }
            Ok(())
        },
    )?;
    for doc in &mut upserts {
        doc.profiles = summaries.remove(&doc.page_id).unwrap_or_default();
        for profile in &mut doc.profiles {
            // A summary without a first visit (the archive changed it in the meantime) does
            // not fit and leaves the page to its visits.
            profile.oldest_visit_ms =
                first.get(&(doc.page_id, profile.profile_id)).copied().unwrap_or(i64::MAX);
        }
    }
    Ok(Some(Batch { upserts, deletes: ids.into_iter().map(|id| id as u64).collect(), last_seq }))
}

const SUMMARY_COLUMNS: &str = "page_id,source_profile_id,visible_visit_count,newest_visit_ms,NULL";

/// The archive keeps no first visit per page: each URL's is one seek at the start of its
/// visible visits, oldest first. A URL's visits are its profile's (`DAMAGED_PAGES` holds the
/// archive to that), so its profile groups them as the visits' own would.
pub(super) const FIRST_VISITS: &str = "SELECT p.id,u.source_profile_id,MIN((SELECT v.visit_time_ms
    FROM visits v INDEXED BY idx_visits_visible_url_time WHERE v.url_id=u.id AND v.reverted_at IS NULL
    ORDER BY v.visit_time_ms,v.id LIMIT 1))
    FROM pages p CROSS JOIN urls u INDEXED BY idx_urls_page_id ON u.page_id=p.id WHERE p.id IN";

/// A rebuild counts each page's visible visits from the visits themselves, the way a search
/// reads them and the way `search_documents::refresh` counts them, rather than trusting
/// summaries an older version kept.
const COUNTED_SUMMARIES: &str =
    "SELECT u.page_id,v.source_profile_id,COUNT(*),MAX(v.visit_time_ms),MIN(v.visit_time_ms)
    FROM urls u INDEXED BY idx_urls_page_id
    CROSS JOIN visits v INDEXED BY idx_visits_visible_url_time ON v.url_id=u.id
    WHERE u.page_id>?1 AND u.page_id<=?2 AND v.reverted_at IS NULL
    GROUP BY u.page_id,v.source_profile_id";

/// Page → its profiles in ID order.
fn summaries(
    s: &Session<'_>,
    sql: &str,
    params: impl vault_store::IntoParams,
) -> Result<BTreeMap<u64, Vec<ProfileVisits>>> {
    let mut pages = BTreeMap::<u64, Vec<ProfileVisits>>::new();
    s.for_each(sql, params, |r| {
        pages.entry(r.get::<i64>(0)? as u64).or_default().push(ProfileVisits {
            profile_id: r.get::<i64>(1)? as u64,
            visits: r.get::<i64>(2)? as u64,
            newest_visit_ms: r.get(3)?,
            oldest_visit_ms: r.get::<Option<i64>>(4)?.unwrap_or(i64::MAX),
        });
        Ok(())
    })?;
    for profiles in pages.values_mut() {
        profiles.sort_unstable_by_key(|p| p.profile_id);
    }
    Ok(pages)
}

/// One bounded canonical read. Page bounds include invisible anchors so a long revoked
/// range cannot turn one read request into a whole-archive scan. Also returns the pages
/// whose stored summary differs from their visits, for the owner to repair.
pub(super) fn range(
    s: &Session<'_>,
    after: i64,
    through: i64,
) -> Result<(Vec<PageDocument>, i64, Vec<i64>)> {
    let ids=s.query("SELECT page_id FROM search_documents WHERE page_id>?1 AND page_id<=?2 ORDER BY page_id LIMIT 1024",vault_store::params![after,through],|r|Ok(r.get::<i64>(0)?))?;
    let Some(last) = ids.last().copied() else { return Ok((Vec::new(), through, Vec::new())) };
    let mut documents=s.query(&format!("SELECT {} FROM search_documents d WHERE d.page_id>?1 AND d.page_id<=?2 AND d.newest_visit_ms IS NOT NULL ORDER BY d.page_id",columns(Fields::ALL)),vault_store::params![after,last],index_document)?;
    let mut counted = summaries(s, COUNTED_SUMMARIES, vault_store::params![after, last])?;
    let stored = summaries(
        s,
        &format!(
            "SELECT {SUMMARY_COLUMNS} FROM search_document_profiles WHERE page_id>?1 AND page_id<=?2"
        ),
        vault_store::params![after, last],
    )?;
    // The archive keeps visits and newest visit, not the first.
    let kept = |profiles: Option<&Vec<ProfileVisits>>| {
        profiles.map(|all| {
            all.iter().map(|p| (p.profile_id, p.visits, p.newest_visit_ms)).collect::<Vec<_>>()
        })
    };
    let mut drifted: Vec<i64> = counted
        .keys()
        .chain(stored.keys())
        .filter(|page| kept(counted.get(page)) != kept(stored.get(page)))
        .map(|page| *page as i64)
        .collect();
    drifted.sort_unstable();
    drifted.dedup();
    for document in &mut documents {
        document.profiles = counted.remove(&document.page_id).unwrap_or_default();
        if let Some(newest) = document.profiles.iter().map(|p| p.newest_visit_ms).max() {
            document.newest_visit_ms = newest;
        }
    }
    Ok((documents, last, drifted))
}

/// Source iteration closes each Store read before feeding its rows to Tantivy. Changes
/// after the starting watermark are replayed before the owner publishes the generation.
pub(super) struct Source {
    store: std::sync::Arc<vault_store::Store>,
    cancel: vault_store::CancelToken,
    stop: vault_store::CancelToken,
    after: i64,
    through: i64,
    rows: std::vec::IntoIter<PageDocument>,
    failed: bool,
    drifted: Arc<Mutex<Vec<i64>>>,
}
impl Source {
    pub fn new(
        store: std::sync::Arc<vault_store::Store>,
        cancel: vault_store::CancelToken,
        stop: vault_store::CancelToken,
        through: i64,
    ) -> Self {
        Self {
            store,
            cancel,
            stop,
            after: 0,
            through,
            rows: Vec::new().into_iter(),
            failed: false,
            drifted: Arc::default(),
        }
    }
    /// Pages read so far whose stored summary was not what their visits say.
    pub fn drifted(&self) -> Arc<Mutex<Vec<i64>>> {
        self.drifted.clone()
    }
}
impl Iterator for Source {
    type Item = vault_search::Result<PageDocument>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.failed {
            return None;
        }
        loop {
            if self.cancel.check().is_err() || self.stop.check().is_err() {
                self.failed = true;
                return Some(Err(vault_search::Error::Cancelled));
            }
            if let Some(row) = self.rows.next() {
                return Some(Ok(row));
            }
            if self.after >= self.through {
                return None;
            }
            let (after, through) = (self.after, self.through);
            match self.store.read(vault_store::Db::Archive, move |s| range(s, after, through)) {
                Ok((rows, last, drifted)) => {
                    self.after = last;
                    self.rows = rows.into_iter();
                    self.drifted.lock().unwrap().extend(drifted);
                }
                Err(error) => {
                    self.failed = true;
                    return Some(Err(vault_search::Error::Input(error.to_string())));
                }
            }
        }
    }
}
