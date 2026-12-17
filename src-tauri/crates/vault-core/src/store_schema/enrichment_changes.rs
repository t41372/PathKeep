//! Responsibilities: the Intelligence schema of the enrichment change feed: one number per
//! canonical URL, moved past every earlier number in the transaction that stores one of its
//! enrichments, and the feed's origin, drawn when the database is made and again when a restore
//! installs a copy of one (`Vault::renew_enrichment_feed_origin`).
//! Not responsible for: writing the numbers (`enrichment::store_enrichment_with_cache`) or
//! reading them (the browsing semantic index).
//!
//! The semantic index embeds a page's readable title, summary and text, which live here and
//! not in the archive, so the archive's page changes cannot say when they change. An index
//! that read the feed up to a number finds what changed after it without reading every
//! enrichment. Numbers count up within one database; one that is made again, or a copy put in
//! its place, starts lower, so an index compares the origin it read with this one before it
//! trusts its number.
use vault_store::Migration;

pub(super) fn migration() -> Migration {
    Migration::rust(5, |s| {
        s.execute(
            "CREATE TABLE enrichment_changes(canonical_url TEXT PRIMARY KEY, last_seq INTEGER NOT NULL)",
            (),
        )?;
        s.execute("CREATE INDEX idx_enrichment_changes_seq ON enrichment_changes(last_seq)", ())?;
        s.execute(
            "CREATE TABLE enrichment_feed(id INTEGER PRIMARY KEY CHECK(id=1), origin TEXT NOT NULL)",
            (),
        )?;
        s.execute(
            "INSERT INTO enrichment_feed(id,origin) VALUES(1,lower(hex(randomblob(16))))",
            (),
        )?;
        // What is already stored gets a number too, its newest row's id, so every later write
        // is numbered above it.
        s.execute(
            "INSERT INTO enrichment_changes(canonical_url,last_seq)
             SELECT canonical_url,MAX(id) FROM page_content_enrichments GROUP BY canonical_url",
            (),
        )?;
        Ok(())
    })
    .with_reverse_sql("DROP INDEX idx_enrichment_changes_seq")
    .with_reverse_sql("DROP TABLE enrichment_changes")
    .with_reverse_sql("DROP TABLE enrichment_feed")
}
