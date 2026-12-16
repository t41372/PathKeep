//! Responsibilities: derive chain coverage consistently for reader, search and verification,
//! and name what was not read the way the list shows it.
//! Not responsible for: counting unavailable files as unread conversation records.
use crate::{Archive, Diagnostic, Result};
use std::collections::BTreeSet;
use std::sync::{Arc, PoisonError};
use vault_store::Db;

/// What search could not read: a search that ends with parts unread says how many
/// conversations those are and lists them, so one cut-off line is not a standing mystery.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartlyRead {
    /// Listed conversations (the top ones the list shows; a subagent counts as the
    /// conversation it belongs to) with a part not read: a cut-off line, a format newer
    /// than PathKeep knows, a continued chat whose earlier part is missing.
    pub conversations: Vec<String>,
    /// Folders the last backup could not read in full (a selected folder it could not open
    /// at all counts too; one no longer backed up does not), and conversation files it could
    /// make no conversation of: what is in them may be missing from search.
    pub folders: u64,
    /// Unread conversations without a listed one to point at yet.
    pub unlisted: bool,
}
impl PartlyRead {
    pub fn is_empty(&self) -> bool {
        self.conversations.is_empty() && self.folders == 0 && !self.unlisted
    }
}

impl Archive {
    /// Whether every current conversation was read into search.
    pub(crate) fn normalization_complete(&self) -> Result<bool> {
        Ok(self.partly_read()?.is_empty())
    }

    /// It walks each lineage conversation, so it answers again only after the read model
    /// changed.
    pub(crate) fn partly_read(&self) -> Result<PartlyRead> {
        // Taken before the read: a write landing meanwhile replaces the identity, so
        // the next call reads again instead of trusting this answer.
        let identity = self.store.read_token(Db::AgentHistoryReadModel)?;
        if let Some((seen, answer)) = &*self.coverage.lock().unwrap_or_else(PoisonError::into_inner)
            && Arc::ptr_eq(seen, &identity)
        {
            return Ok(answer.clone());
        }
        let answer = self.read_partly_read()?;
        *self.coverage.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((identity, answer.clone()));
        Ok(answer)
    }

    fn read_partly_read(&self) -> Result<PartlyRead> {
        self.store.read(Db::AgentHistoryReadModel, |tx| {
            let folders = tx.query_one(
                "SELECT count(*) FROM ah_coverage c
                 WHERE c.complete=0 AND c.affects_conversations=1
                 AND NOT EXISTS(SELECT 1 FROM ah_sessions s WHERE s.id=c.source_id)",
                (),
                |row| Ok(row.get::<i64>(0)?),
            )?;
            let mut unread = tx
                .query(
                    "SELECT DISTINCT conversation_id FROM ah_sessions s
                     WHERE conversation_current=1 AND lineage_base_native_id IS NULL
                       AND (s.complete=0 OR s.raw_head_current=0 OR coalesce(
                         (SELECT complete FROM ah_coverage WHERE source_id=s.id),1)=0)",
                    (),
                    |row| Ok(row.get::<String>(0)?),
                )?
                .into_iter()
                .collect::<BTreeSet<_>>();
            let mut after = String::new();
            loop {
                let ids = tx.query(
                    "SELECT conversation_id FROM ah_sessions WHERE conversation_current=1
                     AND lineage_base_native_id IS NOT NULL AND conversation_id>?1
                     ORDER BY conversation_id LIMIT 128",
                    [after.as_str()],
                    |row| Ok(row.get::<String>(0)?),
                )?;
                if ids.is_empty() {
                    break;
                }
                for id in ids {
                    let status = super::line::describe(tx, &id)
                        .map_err(super::operation)?
                        .expect("published conversation");
                    if !status.complete {
                        unread.insert(id.clone());
                    }
                    after = id;
                }
            }
            let mut answer = PartlyRead {
                folders: u64::try_from(folders).unwrap_or(0),
                ..Default::default()
            };
            if unread.is_empty() {
                return Ok(Ok(answer));
            }
            // A subagent is read in the conversation it belongs to: the list shows that one.
            let ids = serde_json::to_string(&unread).map_err(super::operation)?;
            let listed = tx.query(
                "WITH RECURSIVE up(id,unread) AS (SELECT CAST(j.value AS TEXT),CAST(j.value AS TEXT) FROM json_each(?1) j
                   UNION SELECT c.parent,up.unread FROM up JOIN ah_chat_summary c ON c.id=up.id AND c.live=1
                   WHERE c.parent IS NOT NULL)
                 SELECT s.id,up.unread FROM up JOIN ah_chat_summary s ON s.id=up.id AND s.live=1 AND s.root=1",
                [ids],
                |row| Ok((row.get::<String>(0)?, row.get::<String>(1)?)),
            )?;
            let reached = listed.iter().map(|(_, unread)| unread.as_str()).collect::<BTreeSet<_>>();
            answer.unlisted = unread.iter().any(|id| !reached.contains(id.as_str()));
            answer.conversations = listed
                .into_iter()
                .map(|(id, _)| id)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            Ok(Ok(answer))
        })?
    }

    pub(crate) fn append_lineage_issues(&self, issues: &mut Vec<Diagnostic>) -> Result<()> {
        self.lineage_issues_for(issues, None, &vault_store::CancelToken::new())
    }
    pub(crate) fn lineage_issues_for(
        &self,
        issues: &mut Vec<Diagnostic>,
        source: Option<&crate::SourceRoot>,
        cancel: &vault_store::CancelToken,
    ) -> Result<()> {
        let filter = source.map(|s| (s.harness.to_string(), s.root.to_string_lossy().into_owned()));
        let token = cancel.clone();
        let unresolved = self.store.read(Db::AgentHistoryReadModel, move |tx| {
            let mut after = String::new();
            let mut issues = Vec::new();
            loop {
                token.check()?;
                let sql="SELECT conversation_id,relative_path FROM ah_sessions WHERE conversation_current=1 AND lineage_base_native_id IS NOT NULL AND conversation_id>?1";
                let read=|r:&vault_store::Row|Ok((r.get::<String>(0)?,r.get::<String>(1)?));
                let rows=if let Some((h,p))=&filter{
                    tx.query(&format!("{sql} AND harness=?2 AND source_root=?3 ORDER BY conversation_id LIMIT 128"),vault_store::params![after.clone(),h.clone(),p.clone()],read)?
                }else{
                    tx.query(&format!("{sql} ORDER BY conversation_id LIMIT 128"),[after.as_str()],read)?
                };
                if rows.is_empty() {
                    return Ok(issues);
                }
                for (id, path) in rows {
                    let status = super::line::describe(tx, &id)
                        .map_err(super::operation)?
                        .expect("published conversation");
                    if let Some(issue) = status.issue {
                        crate::adapters::common::push_diagnostic(
                            &mut issues,
                            Diagnostic {
                                omitted_warnings: Vec::new(),
                                code: "lineage_unresolved".into(),
                                path: Some(path),
                                ordinal: None,
                                detail: match issue {
                                    super::line::LineageIssue::Cycle => Some("cycle".into()),
                                    super::line::LineageIssue::Unresolved => None,
                                },
                            },
                        );
                    }
                    after = id;
                }
            }
        });
        cancel.check().map_err(|_| crate::Error::Cancelled)?;
        for diagnostic in unresolved? {
            crate::adapters::common::push_diagnostic(issues, diagnostic);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::Archive;
    use vault_store::Db;

    /// Failure modes: a search after a write answers from before it; a search with
    /// nothing written walks every lineage again.
    #[test]
    fn coverage_is_read_again_only_after_the_read_model_changes() {
        let temp = tempfile::tempdir().unwrap();
        let archive = Archive::create_unencrypted(temp.path()).unwrap();
        archive.store.capture_query_plans(Db::AgentHistoryReadModel, true).unwrap();
        let reads = |archive: &Archive| {
            let plans = archive.store.take_query_plans(Db::AgentHistoryReadModel).unwrap();
            plans.iter().filter(|plan| plan.sql.contains("FROM ah_coverage c")).count()
        };
        assert!(archive.normalization_complete().unwrap());
        assert_eq!(reads(&archive), 1);
        assert!(archive.normalization_complete().unwrap());
        assert_eq!(reads(&archive), 0, "nothing was written, so the answer stands");

        archive.set_coverage("missing", false).unwrap();
        assert!(!archive.normalization_complete().unwrap(), "answered from before the write");
        assert_eq!(reads(&archive), 1);
        archive.set_coverage("missing", true).unwrap();
        assert!(archive.normalization_complete().unwrap());
    }
}
