//! Archive changes newer than a History reader must remain identifiable after outbox pruning.
//! The table belongs to the archive, including tombstones for pages that no longer exist.
use vault_store::Migration;

pub(super) fn migration() -> Migration {
    Migration::rust(24, |s| {
        s.execute(
            "CREATE TABLE search_page_changes(page_id INTEGER PRIMARY KEY, last_seq INTEGER NOT NULL)",
            (),
        )?;
        // sqlite_sequence retains the watermark even if every outbox event was acknowledged.
        s.execute(
            "INSERT INTO search_page_changes(page_id,last_seq) SELECT id,
             COALESCE((SELECT seq FROM sqlite_sequence WHERE name='search_outbox'),0) FROM pages",
            (),
        )?;
        Ok(())
    })
    .with_reverse_sql("DROP TABLE search_page_changes")
}

/// An index update asks for the pages changed after the number it read, not for every page.
pub(super) fn sequence_index() -> Migration {
    Migration::sql(25, "CREATE INDEX idx_search_page_changes_seq ON search_page_changes(last_seq)")
        .with_reverse_sql("DROP INDEX idx_search_page_changes_seq")
}
