//! Responsibilities: the text the browsing semantic index embeds for each url row of some
//! pages (the page as one browser profile has it: its address, that profile's title, and the
//! page's best enrichment), the key of that text, and which url rows the index counts.
//! Not responsible for: which pages are read (`super::feeds`, the fill), embedding them.
//! Failure modes: a url row whose visits are all hidden, or whose profile is gone, reads as
//! having no text, so it is neither embedded nor counted; two url rows with the same text get
//! the same key, so they share a vector; a text format the model renders differently gets
//! another key.
//!
//! A page read again lists every url row it has: within one archive no writer deletes a url row
//! or moves one to another page (a wipe or a restore puts in another archive, with another
//! origin, which is read whole). A writer that did would leave the index a row it no longer
//! reads.
use crate::ai::embedding_prompt::PromptProfile;
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use vault_store::Db;
use vault_store::params_owned as params;

/// The summary a page's best enrichment adds to its text, if it has one. Empty or blank ones
/// add nothing, so a page never enriched keeps the text and key it had.
fn enrichment_summary_for(
    enrichment: Option<&crate::enrichment::StoredEnrichment>,
) -> Option<&str> {
    enrichment
        .and_then(|value| value.enrichment_summary.as_deref())
        .map(str::trim)
        .filter(|summary| !summary.is_empty())
}

/// The text of one url row and its key.
pub(crate) struct Text {
    pub key: [u8; 32],
    pub body: String,
}
/// One url row of a page as the index reads it.
pub(crate) struct UrlText {
    pub url: i64,
    pub page: i64,
    /// `None` when no visit the index counts is on this row.
    pub text: Option<Text>,
    /// The key v0.5 gave its content (`super::visits`), when asked for and it has a text.
    pub content_key: Option<u64>,
}

/// The key of a text: the text format and the text, so a new format is a new key.
pub(crate) fn key(format: &str, text: &str) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(format.as_bytes());
    hash.update(b"\n");
    hash.update(text.as_bytes());
    hash.finalize().into()
}

struct Row {
    url: i64,
    page: i64,
    address: String,
    title: Option<String>,
    canonical: String,
    counted: bool,
}

/// Every url row of `pages` (ascending, each page's rows by id), with its text when the index
/// counts it, and with the key v0.5 gave its content when `content_keys`. Archive and
/// Intelligence are each read once per batch.
pub(crate) fn read(
    vault: &crate::Vault,
    prompt: &PromptProfile,
    format: &str,
    pages: &[i64],
    content_keys: bool,
) -> Result<Vec<UrlText>> {
    let mut out = Vec::new();
    for batch in pages.chunks(crate::ai::SQLITE_BATCH_SIZE) {
        let ids = batch.to_vec();
        let rows = vault.read(Db::Archive, move |s| {
            let placeholders = vec!["?"; ids.len()].join(",");
            let mut statement = s.prepare(&format!(
                "SELECT u.id,u.page_id,u.url,u.title,p.canonical_url,
                        EXISTS(SELECT 1 FROM visits v INDEXED BY idx_visits_visible_url_time
                               CROSS JOIN source_profiles sp ON sp.id=v.source_profile_id
                               WHERE v.url_id=u.id AND v.reverted_at IS NULL)
                 FROM pages p CROSS JOIN urls u INDEXED BY idx_urls_page_id ON u.page_id=p.id
                 WHERE p.id IN ({placeholders})
                 ORDER BY u.page_id,u.id"
            ))?;
            let mut rows = statement.query(vault_store::params_from_iter(ids))?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(Row {
                    url: row.get(0)?,
                    page: row.get(1)?,
                    address: row.get(2)?,
                    title: row.get(3)?,
                    canonical: row.get(4)?,
                    counted: row.get::<i64>(5)? != 0,
                });
            }
            Ok(out)
        })?;
        let mut canonicals: Vec<String> =
            rows.iter().filter(|r| r.counted).map(|r| r.canonical.clone()).collect();
        canonicals.sort_unstable();
        canonicals.dedup();
        let paths = vault.paths().clone();
        let enrichments = if canonicals.is_empty() {
            HashMap::new()
        } else {
            vault.read(Db::Intelligence, move |s| {
                let list: Vec<&str> = canonicals.iter().map(String::as_str).collect();
                crate::enrichment::load_best_enrichments_by_canonical(&paths, s, &list)
            })?
        };
        for row in rows {
            let enrichment = enrichments.get(&row.canonical);
            let text = row.counted.then(|| {
                let document = crate::enrichment::build_embedding_document(
                    &row.address,
                    row.title.as_deref(),
                    enrichment.and_then(|e| e.readable_title.as_deref()),
                    enrichment_summary_for(enrichment),
                    enrichment.and_then(|e| e.readable_text.as_deref()),
                );
                let body = prompt.render_document(&document);
                Text { key: key(format, &body), body }
            });
            let content_key = (content_keys && row.counted).then(|| {
                super::visits::content_key(
                    &row.address,
                    row.title.as_deref(),
                    enrichment_summary_for(enrichment),
                )
            });
            out.push(UrlText { url: row.url, page: row.page, text, content_key });
        }
    }
    Ok(out)
}

/// How many pages there are, and how many of them come up to `through`: a build's progress.
pub(crate) fn page_counts(vault: &crate::Vault, through: i64) -> Result<(u64, u64)> {
    vault.read(Db::Archive, move |s| {
        Ok(s.query_one(
            "SELECT (SELECT COUNT(*) FROM pages WHERE id<=?1),(SELECT COUNT(*) FROM pages)",
            params![through],
            |row| Ok((row.get::<i64>(0)?.max(0) as u64, row.get::<i64>(1)?.max(0) as u64)),
        )?)
    })
}

/// The pages after `after` in id order, at most `limit`.
pub(crate) fn pages_after(vault: &crate::Vault, after: i64, limit: usize) -> Result<Vec<i64>> {
    vault.read(Db::Archive, move |s| {
        Ok(s.query(
            "SELECT id FROM pages WHERE id>?1 ORDER BY id LIMIT ?2",
            params![after, limit as i64],
            |row| Ok(row.get::<i64>(0)?),
        )?)
    })
}
