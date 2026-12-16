//! Responsibilities: read-model statements that are fast through one index only.
//! Not responsible for: what the statements mean; their callers say that.
//!
//! Turso 0.8.4 can cost two indexes of a table the same even when only one of them serves a
//! statement's range and order. It then takes whichever index it loaded first, and a database
//! opened again loads its indexes in another order than the session that created them. The
//! other index reads all of a conversation's rows and sorts them to return one: publishing a
//! Codex chat with 28,000 prompts took minutes instead of seconds. These statements name their
//! index, so the choice no longer depends on load order.
//!
//! Statements assembled at run time, and those in the evidence database, name their index where
//! they are written. `tests/reopen_plans.rs` runs a backup and the conversation screens in a new
//! archive and again after reopening it, and fails when a statement costs more in either one.
use vault_store::{OptionalRow, Session, params};

/// Duplicate rows hidden before a native rank (Codex writes each message twice).
pub(crate) const SKIPPED_BEFORE_NATIVE: &str = "SELECT skipped FROM ah_chat_mirror_rank INDEXED BY sqlite_autoindex_ah_chat_mirror_rank_1 WHERE publication=?1 AND branch=?2 AND native_rank<?3 ORDER BY native_rank DESC LIMIT 1";
/// The walk runs of a leaf below a reverse rank, nearest first.
pub(crate) const RUNS_BEFORE: &str = "SELECT reverse_rank,first_ordinal,count FROM ah_reader_walk_run INDEXED BY sqlite_autoindex_ah_reader_walk_run_1 WHERE owner=?1 AND leaf=?2 AND reverse_rank<?3 ORDER BY reverse_rank DESC LIMIT 128";
/// The walk runs that one page of a leaf reads.
pub(crate) const RUN_PAGE: &str = "SELECT reverse_rank, first_ordinal, count, stamp FROM ah_reader_walk_run INDEXED BY sqlite_autoindex_ah_reader_walk_run_1 WHERE owner=?1 AND leaf=?2 AND reverse_rank>=?3 AND reverse_rank<?4 ORDER BY reverse_rank DESC LIMIT 201";
/// The selected line's position of a visible record, from the run that holds it.
pub(crate) const RUN_AT_ORDINAL: &str = "SELECT ?3-reverse_rank-count+?2-first_ordinal FROM ah_reader_walk_run INDEXED BY ah_chat_run_ordinal WHERE owner=?1 AND leaf=-1 AND first_ordinal<=?2 AND first_ordinal+count>?2 ORDER BY first_ordinal DESC LIMIT 1";
/// Rows another source added before a screen rank.
pub(crate) const ADDED_BEFORE_RANK: &str = "SELECT added FROM ah_chat_insert_rank INDEXED BY sqlite_autoindex_ah_chat_insert_rank_1 WHERE publication=?1 AND branch=?2 AND rank<?3 ORDER BY rank DESC LIMIT 1";
/// The added rows within a range of screen ranks.
pub(crate) const ADDED_IN_RANKS: &str = "SELECT rank,source,ordinal FROM ah_chat_insert_rank INDEXED BY sqlite_autoindex_ah_chat_insert_rank_1 WHERE publication=?1 AND branch=?2 AND rank>=?3 AND rank<?4 ORDER BY rank";
/// A conversation's usage and time span, from its own insight pages.
pub(crate) const INSIGHT_SPAN: &str = "UPDATE ah_chat_summary SET insight_first_usage=(SELECT min(first_usage) FROM ah_insight_page INDEXED BY sqlite_autoindex_ah_insight_page_1 WHERE publication=?1),insight_first=(SELECT min(lo) FROM ah_insight_page INDEXED BY sqlite_autoindex_ah_insight_page_1 WHERE publication=?1),insight_last=(SELECT max(hi) FROM ah_insight_page INDEXED BY sqlite_autoindex_ah_insight_page_1 WHERE publication=?1) WHERE publication=?1";
/// One batch of a conversation's sessions in id order.
pub(crate) const SESSION_PAGE: &str = "SELECT id,projection_id,revision_id,parser_version FROM ah_sessions INDEXED BY ah_sessions_conversation WHERE conversation_id=?1 AND id>?2 ORDER BY id LIMIT 128";

/// Duplicate rows hidden before `native`, for turning a native rank into a screen rank.
pub(crate) fn skipped_before_native(
    s: &Session<'_>,
    publication: &str,
    branch: &str,
    native: i64,
) -> vault_store::Result<i64> {
    Ok(s.query_one(SKIPPED_BEFORE_NATIVE, params![publication, branch, native], |r| Ok(r.get(0)?))
        .optional()?
        .unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Archive;
    use vault_store::{Db, Priority, Value};

    /// Fails when a statement leaves its index: on a new read model the creating session's
    /// load order decides, on a reopened one the other order does.
    #[test]
    fn each_statement_keeps_its_index_in_a_new_and_a_reopened_read_model() {
        // (statement, parameters, table, the index it must use there, whether it may sort)
        let cases = [
            (
                SKIPPED_BEFORE_NATIVE,
                3,
                "ah_chat_mirror_rank",
                "sqlite_autoindex_ah_chat_mirror_rank_1",
                false,
            ),
            (RUNS_BEFORE, 3, "ah_reader_walk_run", "sqlite_autoindex_ah_reader_walk_run_1", false),
            (RUN_PAGE, 4, "ah_reader_walk_run", "sqlite_autoindex_ah_reader_walk_run_1", false),
            (RUN_AT_ORDINAL, 3, "ah_reader_walk_run", "ah_chat_run_ordinal", false),
            (
                ADDED_BEFORE_RANK,
                3,
                "ah_chat_insert_rank",
                "sqlite_autoindex_ah_chat_insert_rank_1",
                false,
            ),
            (
                ADDED_IN_RANKS,
                4,
                "ah_chat_insert_rank",
                "sqlite_autoindex_ah_chat_insert_rank_1",
                false,
            ),
            (INSIGHT_SPAN, 1, "ah_insight_page", "sqlite_autoindex_ah_insight_page_1", false),
            // A conversation has few sessions; sorting them is fine, reading every session is not.
            (SESSION_PAGE, 2, "ah_sessions", "ah_sessions_conversation", true),
        ];
        let mut wrong = Vec::new();
        let mut check = |archive: &Archive, opened: &str| {
            for (sql, n, table, index, sorts) in cases {
                let plan = archive
                    .store
                    // A write session, because one statement is an UPDATE; EXPLAIN runs nothing.
                    .write(Db::AgentHistoryReadModel, Priority::Batch, move |s| {
                        s.query(&format!("EXPLAIN QUERY PLAN {sql}"), vec![Value::Null; n], |r| {
                            Ok(r.get::<String>(3)?)
                        })
                    })
                    .unwrap();
                let reads: Vec<_> = plan
                    .iter()
                    .filter(|p| {
                        p.starts_with(&format!("SEARCH {table} "))
                            || p.starts_with(&format!("SCAN {table}"))
                    })
                    .collect();
                let indexed = !reads.is_empty()
                    && reads.iter().all(|p| p.starts_with("SEARCH ") && p.contains(index));
                if !indexed || (!sorts && plan.iter().any(|p| p.contains("SORTER"))) {
                    wrong.push(format!("{opened}: {sql}\n  {plan:?}"));
                }
            }
        };
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("archive");
        let archive = Archive::create_unencrypted(&root).unwrap();
        check(&archive, "new");
        drop(archive);
        check(&Archive::open(&root, b"").unwrap(), "reopened");
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
