//! Responsibilities: the Intelligence step that drops v0.5's per-visit semantic index rows
//! (`ai_embeddings`, `ai_embedding_totals`); when the archive is handed to PathKeep 0.5.0, it
//! makes them again, empty and in version 2's form, and says in every semantic index ledger
//! row what 0.5.0 says of an index with no files.
//! Not responsible for: moving a v0.5 index's vectors (the browsing semantic index reads v0.5's
//! vector files, not these rows) or version 2's resume state (`ai_embedding_upgrade`), which
//! every open reads to know that version 2's move is done.
//!
//! The browsing semantic index keeps one vector per page text in its own files, so nothing in
//! this version reads or writes a row per visit. A large v0.5 archive holds one for each visit
//! and model, each with a copy of the visit's address, title, site and time. 0.5.0 counts, reads
//! and writes these tables, so its handoff gets them back. Without its rows no v0.5 index can be
//! kept, and this version's index of pages goes with the handoff, so every ledger row says
//! `semantic-sidecar-v1` with no files: 0.5.0 builds its index from the beginning after its
//! next backup, and this version, back again, moves what 0.5.0 made, as after an upgrade. Both
//! happen in the transaction that takes the archive back to version 2, so no stop between them
//! leaves 0.5.0 a row that points at files it cannot keep.
use super::intelligence_lineage::{
    EMBEDDING_TOTALS, EMBEDDINGS, EMBEDDINGS_BY_HISTORY, EMBEDDINGS_BY_LINEAGE,
};
use vault_store::Migration;

pub(super) fn migration() -> Migration {
    Migration::rust(6, |s| {
        // Dropping a table drops its indexes with it.
        s.execute("DROP TABLE ai_embeddings", ())?;
        s.execute("DROP TABLE ai_embedding_totals", ())?;
        Ok(())
    })
    .with_reverse_sql(EMBEDDINGS)
    .with_reverse_sql(EMBEDDING_TOTALS)
    .with_reverse_sql(EMBEDDINGS_BY_LINEAGE)
    .with_reverse_sql(EMBEDDINGS_BY_HISTORY)
    // `crate::ai::PER_VISIT_LEDGER_VERSION`, the version 0.5.0 writes, which never changes.
    .with_reverse_sql(
        "UPDATE ai_index_ledger SET index_version='semantic-sidecar-v1', sidecar_table=''",
    )
}
