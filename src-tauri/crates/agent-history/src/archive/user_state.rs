//! Responsibilities: keep user edits canonical and mirror only pending changed rows.
//! Not responsible for: native metadata, query locks or permanent deletion.
use super::Archive;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;
use vault_store::{Db, Priority, params};

/// Parser output cannot overwrite fields owned by the user.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ConversationMark {
    pub starred: Option<bool>,
    pub put_away: Option<bool>,
    pub trash: Option<bool>,
    /// None leaves the title unchanged; Some(None) clears the override.
    pub title: Option<Option<String>>,
}

impl Archive {
    /// Publishes one reversible edit without blocking readers or backup publication.
    ///
    /// Putting a conversation back also clears the trash marks of the subagents below it.
    /// A subagent is never trashed on its own from the app: it follows its parent into the
    /// trash without a mark of its own. Undoing an import is the exception, since it marks
    /// every conversation that import added, subagents included. Without this, a parent put
    /// back after that undo would leave its subagents hidden from search and Insights.
    pub fn mark_conversation(
        &self,
        id: &str,
        mark: &ConversationMark,
        execute: bool,
    ) -> Result<crate::query::SessionView> {
        let _job = self.jobs.enter(None)?;
        let lookup_error = |error| match error {
            Error::NotFound(_) => Error::ConversationNotFound,
            other => other,
        };
        if !execute {
            return self.session(id).map_err(lookup_error);
        }
        let _state = self
            .state_gate
            .lock()
            .map_err(|_| Error::Integrity("state writer was interrupted".into()))?;
        // A cleared override needs the projection's title even if the mirror is offline.
        let mut item = self.session_with_title(id, false).map_err(lookup_error)?;
        let below = if mark.trash == Some(false) { self.subagents_below(id)? } else { Vec::new() };
        let id = id.to_owned();
        let mark = mark.clone();
        let now = chrono::Utc::now().timestamp_millis();
        let updated =
            self.store.write(Db::AgentHistoryEvidence, Priority::Interactive, move |tx| {
                tx.execute(
                    "INSERT OR IGNORE INTO ah_user_state(conversation_id) VALUES(?1)",
                    [id.as_str()],
                )?;
                if let Some(value) = mark.starred {
                    tx.execute(
                        "UPDATE ah_user_state SET starred=?1 WHERE conversation_id=?2",
                        params![i64::from(value), id.clone()],
                    )?;
                }
                if let Some(value) = mark.put_away {
                    tx.execute(
                        "UPDATE ah_user_state SET put_away=?1 WHERE conversation_id=?2",
                        params![i64::from(value), id.clone()],
                    )?;
                }
                if let Some(value) = mark.trash {
                    tx.execute(
                        "UPDATE ah_user_state SET trashed_at=CASE WHEN ?1=1 THEN
                        coalesce(trashed_at, ?2) ELSE NULL END WHERE conversation_id=?3",
                        params![i64::from(value), now, id.clone()],
                    )?;
                }
                if let Some(value) = mark.title {
                    tx.execute(
                        "UPDATE ah_user_state SET title=?1 WHERE conversation_id=?2",
                        params![value, id.clone()],
                    )?;
                }
                tx.execute(
                    "UPDATE ah_state_generation SET generation=generation+1 WHERE id=1",
                    (),
                )?;
                tx.execute(
                    "INSERT INTO ah_user_state_pending(conversation_id, generation) SELECT ?1,
                    generation FROM ah_state_generation WHERE id=1 ON CONFLICT(conversation_id) DO
                    UPDATE SET generation=excluded.generation",
                    [id.as_str()],
                )?;
                for child in &below {
                    let cleared = tx.execute(
                        "UPDATE ah_user_state SET trashed_at=NULL
                        WHERE conversation_id=?1 AND trashed_at IS NOT NULL",
                        [child.as_str()],
                    )?;
                    if cleared > 0 {
                        tx.execute(
                            "INSERT INTO ah_user_state_pending(conversation_id, generation) SELECT
                            ?1, generation FROM ah_state_generation WHERE id=1 ON
                            CONFLICT(conversation_id) DO UPDATE SET generation=excluded.generation",
                            [child.as_str()],
                        )?;
                    }
                }
                tx.query_one(
                    "SELECT starred,put_away,trashed_at,title FROM ah_user_state
                    WHERE conversation_id=?1",
                    [id],
                    |row| {
                        Ok((
                            row.get::<i64>(0)? != 0,
                            row.get::<i64>(1)? != 0,
                            row.get::<Option<i64>>(2)?,
                            row.get::<Option<String>>(3)?,
                        ))
                    },
                )
            })?;
        // The canonical edit and replay queue committed together. Reads retry a failed mirror.
        let pending = self.replay_pending_state().is_err();
        self.state_mirror_pending.store(pending, Ordering::Release);
        let (starred, away, trashed_at, title) = updated;
        item.starred = starred;
        item.put_away = away;
        item.trashed = trashed_at.is_some();
        item.trashed_at = trashed_at;
        if title.is_some() {
            item.title = title;
            item.title_source = "user".into();
        }
        Ok(item)
    }

    /// Every subagent below `id`, at any depth, by the parent links the reader shows.
    /// UNION stops a corrupt cycle in native parent evidence.
    fn subagents_below(&self, id: &str) -> Result<Vec<String>> {
        let id = id.to_owned();
        Ok(self.store.read(Db::AgentHistoryReadModel, move |tx| {
            tx.query(
                "WITH RECURSIVE tree(id) AS (SELECT ?1 UNION SELECT c.id FROM tree t
                JOIN ah_chat_summary c ON c.parent=t.id AND c.live=1)
                SELECT id FROM tree WHERE id<>?1",
                [id.as_str()],
                |row| Ok(row.get::<String>(0)?),
            )
        })?)
    }

    pub(crate) fn state_visibility(&self) -> Result<i64> {
        self.ensure_state_visible()?;
        Ok(self.store.read(Db::AgentHistoryReadModel, |tx| {
            tx.query_one("SELECT visibility FROM ah_state_generation WHERE id=1", (), |row| {
                Ok(row.get(0)?)
            })
        })?)
    }

    pub(crate) fn ensure_state_visible(&self) -> Result<()> {
        if self.state_mirror_pending.load(Ordering::Acquire) {
            self.synchronize_user_state()?;
        }
        Ok(())
    }

    pub(crate) fn synchronize_user_state(&self) -> Result<()> {
        let _state = self
            .state_gate
            .lock()
            .map_err(|_| Error::Integrity("state writer was interrupted".into()))?;
        self.replay_pending_state()?;
        self.state_mirror_pending.store(false, Ordering::Release);
        Ok(())
    }

    fn replay_pending_state(&self) -> Result<()> {
        let target = self
            .store
            .read(Db::AgentHistoryEvidence, |tx| {
                tx.query_one("SELECT generation FROM ah_state_generation WHERE id=1", (), |row| {
                    Ok(row.get::<i64>(0)?)
                })
            })
            .map_err(|e| {
                self.store.role_error(e, Db::AgentHistoryEvidence, vault_store::OpenStage::Recover)
            })?;
        let applied = self
            .store
            .read(Db::AgentHistoryReadModel, |tx| {
                tx.query_one("SELECT generation FROM ah_state_generation WHERE id=1", (), |row| {
                    Ok(row.get::<i64>(0)?)
                })
            })
            .map_err(|e| {
                self.store.role_error(e, Db::AgentHistoryReadModel, vault_store::OpenStage::Recover)
            })?;
        if applied != target {
            let mut after = String::new();
            loop {
                let cursor = after.clone();
                let rows = self
                    .store
                    .read(Db::AgentHistoryEvidence, move |tx| {
                        tx.query(
                            "SELECT u.conversation_id, u.starred, u.put_away, u.trashed_at, u.title
                            FROM ah_user_state_pending p JOIN ah_user_state u ON
                            u.conversation_id=p.conversation_id WHERE p.conversation_id>?1 AND
                            p.generation<=?2 ORDER BY p.conversation_id LIMIT 128",
                            params![cursor, target],
                            |row| {
                                Ok((
                                    row.get::<String>(0)?,
                                    row.get::<i64>(1)?,
                                    row.get::<i64>(2)?,
                                    row.get::<Option<i64>>(3)?,
                                    row.get::<Option<String>>(4)?,
                                ))
                            },
                        )
                    })
                    .map_err(|e| {
                        self.store.role_error(
                            e,
                            Db::AgentHistoryEvidence,
                            vault_store::OpenStage::Recover,
                        )
                    })?;
                if rows.is_empty() {
                    break;
                }
                after = rows.last().unwrap().0.clone();
                self.store
                    .write(Db::AgentHistoryReadModel, Priority::Interactive, move |tx| {
                        for (id, star, away, trash, title) in rows {
                            crate::insights::work::visibility(tx, &id, trash)?;
                            crate::projects::rollups::dirty_conversation(tx, &id)?;
                            tx.execute(
                                "INSERT INTO ah_user_state VALUES(?1, ?2, ?3, ?4, ?5) ON
                                CONFLICT(conversation_id) DO UPDATE SET starred=excluded.starred,
                                put_away=excluded.put_away, trashed_at=excluded.trashed_at,
                                title=excluded.title",
                                params![id, star, away, trash, title],
                            )?;
                        }
                        tx.execute(
                            "UPDATE ah_state_generation SET visibility=visibility+1 WHERE id=1",
                            (),
                        )?;
                        Ok(())
                    })
                    .map_err(|e| {
                        self.store.role_error(
                            e,
                            Db::AgentHistoryReadModel,
                            vault_store::OpenStage::Recover,
                        )
                    })?;
            }
            self.store
                .write(Db::AgentHistoryReadModel, Priority::Interactive, move |tx| {
                    tx.execute(
                        "UPDATE ah_state_generation SET generation=?1 WHERE id=1",
                        [target],
                    )?;
                    Ok(())
                })
                .map_err(|e| {
                    self.store.role_error(
                        e,
                        Db::AgentHistoryReadModel,
                        vault_store::OpenStage::Recover,
                    )
                })?;
        }
        // A crash before cleanup replays harmlessly. Never acknowledge changes
        // before their hot rows are committed, or skip a previously failed mirror.
        self.store
            .write(Db::AgentHistoryEvidence, Priority::Interactive, move |tx| {
                tx.execute("DELETE FROM ah_user_state_pending WHERE generation<=?1", [target])?;
                Ok(())
            })
            .map_err(|e| {
                self.store.role_error(e, Db::AgentHistoryEvidence, vault_store::OpenStage::Recover)
            })?;
        Ok(())
    }
}
