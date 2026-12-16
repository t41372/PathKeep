//! Reconcile a changed interpretation across every physical source of a conversation.
//! The producer slot owns the staging rows. Until the final evidence transaction,
//! a cancelled reinterpretation leaves its prior membership available for a retry.
use super::{Archive, capture_facts::record_identity};
use crate::{Error, Result};
use std::collections::BTreeMap;
use vault_store::{CancelToken, Db, OptionalRow, Priority, Session, params};

const E: Db = Db::AgentHistoryEvidence;

/// Only an ordinary capture reports new identities. An explicit reparse can
/// report a proven rename with new bytes. A rebuild never creates a receipt.
#[derive(Clone, Copy)]
pub(crate) enum MembershipRun {
    Capture(i64),
    Reparse(i64),
    Rebuild,
}

/// A fresh projection switch already read the identity in its writer transaction.
pub(crate) enum MembershipInput {
    Lookup(Option<String>),
    Published { prior: Option<String>, current: Option<(String, bool)> },
}

impl Archive {
    pub(crate) fn begin_identity_batch(&self) -> Result<()> {
        Ok(self.store.write(E, Priority::Batch, |tx| {
            tx.execute("DELETE FROM ah_identity_changes", ())?;
            Ok(())
        })?)
    }

    pub(crate) fn stage_unpublished_membership(&self, src: &str) -> Result<()> {
        let source = src.to_owned();
        self.store.write(E, Priority::Batch, move |tx|  {
            tx.execute("INSERT OR REPLACE INTO ah_identity_changes(src,old_id,new_id,revision,child,changed,continuation)
                SELECT source_id,conversation_id,NULL,revision_id,is_child,0,0 FROM ah_source_conversations WHERE source_id=?1",
                [source])?;
            Ok(())
        })?;
        Ok(())
    }

    /// A new parser found no identity in the revision that formerly published a
    /// conversation. An unreadable replacement still has its last readable revision.
    pub(crate) fn retire_unidentified_revision(&self, src: &str, rev: i64) -> Result<bool> {
        let source = src.to_owned();
        let same = self.store.read(E, move |s| { s.query_one(
            "SELECT EXISTS(SELECT 1 FROM ah_source_conversations WHERE source_id=?1 AND revision_id=?2)",
            params![source, rev], |r| Ok(r.get::<i64>(0)? != 0),
        ) })?;
        if same {
            self.retire_source_view(src, false)?;
        }
        Ok(same)
    }

    /// Unchanged identities and first captures keep their normal live progress.
    /// A change to an established membership waits for its siblings.
    pub(crate) fn observe_membership(
        &self,
        run: Option<i64>,
        src: &str,
        revision: i64,
        changed: bool,
        input: MembershipInput,
        cancel: &CancelToken,
    ) -> Result<Option<&'static str>> {
        let (prior, identity) = match input {
            MembershipInput::Lookup(prior) => (prior, self.interpreted_identity(src, revision)?),
            MembershipInput::Published { prior, current } => (prior, current),
        };
        let source = src.to_owned();
        let files = self.run_files.clone();
        let current = identity.clone();
        let decision = self.store.write(E, Priority::Batch, move |tx| {
            membership(tx, run, &source, revision, changed, current, prior.as_deref(), &files)
        })?;
        let (old_id, old_revision) = match decision {
            Observation::Recorded(event) => return Ok(event),
            Observation::Reassigned(id, rev) => (id, rev),
        };
        let source = src.to_owned();
        let previous = self.revision(old_revision)?;
        let current = self.revision(revision)?;
        if previous.source_id != src || current.source_id != src {
            return Err(Error::Integrity(
                "conversation membership names a revision of another source".into(),
            ));
        }
        let continuation = identity.is_some()
            && ((previous.digest == current.digest && previous.byte_len == current.byte_len)
                || (previous.byte_len < current.byte_len
                    && previous.bytes_retained
                    && current.bytes_retained
                    && self.revision_prefix_cancellable(&previous, &current, cancel)?.0));
        let (id, child) = identity.map_or((None, false), |(id, child)| (Some(id), child));
        self.store.write(E, Priority::Batch, move |tx| {
            tx.execute("INSERT OR REPLACE INTO ah_identity_changes(src,old_id,new_id,revision,child,changed,continuation)
                VALUES(?1,?2,?3,?4,?5,?6,?7)", params![source, old_id, id, revision, i64::from(child), i64::from(changed), i64::from(continuation)])?;
            Ok(())
        })?;
        Ok(None)
    }

    pub(crate) fn finish_identity_batch(
        &self,
        run: MembershipRun,
        cancel: &CancelToken,
    ) -> Result<BTreeMap<(&'static str, String), u64>> {
        let cancel = cancel.clone();
        let files = self.run_files.clone();
        let (events, copied) = self
            .store
            .write(E, Priority::Batch, move |tx| apply_batch(tx, run, &cancel, &files))?;
        if copied {
            self.state_mirror_pending.store(true, std::sync::atomic::Ordering::Release);
            self.synchronize_user_state()?;
        }
        Ok(events)
    }
}

enum Observation {
    Recorded(Option<&'static str>),
    Reassigned(String, i64),
}

fn membership(
    tx: &Session<'_>,
    run: Option<i64>,
    source: &str,
    revision: i64,
    changed: bool,
    current: Option<(String, bool)>,
    prior: Option<&str>,
    files: &std::sync::Mutex<super::run_files::RunFiles>,
) -> vault_store::Result<Observation> {
    let old = tx
        .query_one(
            "SELECT conversation_id,revision_id FROM ah_source_conversations WHERE source_id=?1",
            [source],
            |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?)),
        )
        .optional()?;
    if let Some((id, child)) = current
        && old.as_ref().is_none_or(|(x, _)| x == &id)
    {
        if old.is_none() {
            tx.execute("INSERT OR IGNORE INTO ah_identity_changes(src,new_id,revision,child,changed,continuation)
                        SELECT ?1,?2,?3,?4,0,0 WHERE EXISTS(
                            SELECT 1 FROM ah_source_conversations WHERE conversation_id=?2)",params![source, id.as_str(), revision, i64::from(child)])?;
        }
        return record_identity(
            tx,
            run,
            source,
            revision,
            (&id, child),
            changed,
            prior == Some(id.as_str()) || old.is_some(),
            files,
        )
        .map(Observation::Recorded);
    }
    Ok(match old {
        Some((id, rev)) => Observation::Reassigned(id, rev),
        None => Observation::Recorded(None),
    })
}

#[derive(Clone, Copy, Default)]
pub(crate) struct MemberReceipt {
    pub unit: Option<&'static str>,
    pub notes: (u64, u64),
}
#[derive(Clone)]
pub(crate) struct MemberNotes {
    pub root: String,
    pub tool: crate::Harness,
    pub path: String,
    pub notes: Vec<crate::Diagnostic>,
}
#[derive(Clone)]
pub(crate) struct BatchMember {
    pub notes: Option<MemberNotes>,
    pub source: String,
    pub id: String,
    pub child: bool,
    pub changed: bool,
}

impl BatchMember {
    pub(super) fn record(
        self,
        tx: &Session<'_>,
        run: i64,
        revision: i64,
        files: &std::sync::Mutex<super::run_files::RunFiles>,
    ) -> vault_store::Result<MemberReceipt> {
        let Self { source, id, child, changed, notes } = self;
        let Observation::Recorded(unit) =
            membership(tx, Some(run), &source, revision, changed, Some((id, child)), None, files)?
        else {
            return Err(super::revisions::integrity("capture membership changed"));
        };
        let counts = match notes {
            Some(n) => super::capture_notes::record_notes(
                tx,
                run,
                &n.root,
                n.tool,
                Some(&n.path),
                n.notes,
            )?,
            None => (0, 0),
        };
        Ok(MemberReceipt { unit, notes: counts })
    }
}

pub(super) fn apply_batch(
    tx: &Session<'_>,
    run: MembershipRun,
    cancel: &CancelToken,
    files: &std::sync::Mutex<super::run_files::RunFiles>,
) -> vault_store::Result<(BTreeMap<(&'static str, String), u64>, bool)> {
    let copied = carry_state(tx, cancel)?;
    let known = tx.query(
        "SELECT d.rowid FROM ah_identity_changes d WHERE d.known=0 AND d.old_id IS NOT NULL
        AND EXISTS(SELECT 1 FROM ah_source_conversations c WHERE c.conversation_id=d.new_id)",
        (),
        |r| Ok(r.get::<i64>(0)?),
    )?;
    for row in known {
        tx.execute("UPDATE ah_identity_changes SET known=1 WHERE rowid=?1", [row])?;
    }
    let mut events = BTreeMap::new();
    let mut after = String::new();
    loop {
        cancel.check()?;
        let rows = tx.query(
            "SELECT d.src,new_id,revision,child,changed,s.harness,
                    d.known,d.renamed
                    FROM ah_identity_changes d JOIN ah_sources s ON s.id=d.src
                    WHERE d.old_id IS NOT NULL AND d.src>?1 ORDER BY d.src LIMIT 128",
            [after.as_str()],
            |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<Option<String>>(1)?,
                    r.get::<i64>(2)?,
                    r.get::<i64>(3)? != 0,
                    r.get::<i64>(4)? != 0,
                    r.get::<String>(5)?,
                    r.get::<i64>(6)? != 0,
                    r.get::<i64>(7)? != 0,
                ))
            },
        )?;
        let Some(last) = rows.last() else { break };
        after = last.0.clone();
        for (src, id, rev, child, changed, tool, known, renamed) in rows {
            let receipt = match run {
                MembershipRun::Capture(id) => Some(id),
                MembershipRun::Reparse(id) if renamed => Some(id),
                _ => None,
            };
            if let Some(id) = id {
                if let Some(outcome) = record_identity(
                    tx,
                    receipt,
                    &src,
                    rev,
                    (&id, child),
                    changed || renamed,
                    known,
                    files,
                )? {
                    *events.entry((outcome, tool)).or_default() += 1;
                }
            } else {
                tx.execute("DELETE FROM ah_source_conversations WHERE source_id=?1", [src])?;
            }
        }
    }
    tx.execute("DELETE FROM ah_identity_changes", ())?;
    Ok((events, copied))
}
// The group covers every departing source of X. An arrival with no old ID
// can never be part of that set. The two destination checks rule out a merge
// and an ID that another set of sources occupied before the run.
const ONE_TO_ONE:&str = "SELECT old_id,min(new_id) FROM ah_identity_changes d
    WHERE old_id>?1 GROUP BY old_id
    HAVING count(*)=count(new_id) AND min(new_id)=max(new_id) AND min(continuation)=1
    AND NOT EXISTS(SELECT 1 FROM ah_source_conversations c WHERE c.conversation_id=d.old_id
        AND NOT EXISTS(SELECT 1 FROM ah_identity_changes k WHERE k.src=c.source_id))
    AND NOT EXISTS(SELECT 1 FROM ah_source_conversations c WHERE c.conversation_id=d.new_id)
    AND NOT EXISTS(SELECT 1 FROM ah_identity_changes k WHERE k.old_id=d.new_id)
    AND NOT EXISTS(SELECT 1 FROM ah_identity_changes k WHERE k.new_id=d.new_id AND k.old_id IS NOT d.old_id)
    ORDER BY old_id LIMIT 128";

/// Copy canonical marks only once. A row of cleared marks is still the user's
/// decision. Keep the old marks and historical run receipts under their original IDs.
fn carry_state(tx: &Session<'_>, cancel: &CancelToken) -> vault_store::Result<bool> {
    let mut copied = false;
    let mut cursor = String::new();
    loop {
        cancel.check()?;
        let pairs = tx.query(ONE_TO_ONE, [cursor.as_str()], |r| {
            Ok((r.get::<String>(0)?, r.get::<String>(1)?))
        })?;
        let Some(last) = pairs.last() else { break };
        cursor = last.0.clone();
        for (x, y) in pairs {
            tx.execute(
                "UPDATE ah_identity_changes SET known=1,renamed=1 WHERE old_id=?1",
                [x.as_str()],
            )?;
            copied |= carry_conversation(tx, &x, &y)?;
        }
    }
    Ok(copied)
}

fn carry_conversation(tx: &Session<'_>, x: &str, y: &str) -> vault_store::Result<bool> {
    // A legacy membership can predate the digest ledger. Its published
    // revision still establishes that these bytes have been seen.
    tx.execute(
        "INSERT OR IGNORE INTO ah_conversation_digests(conversation_id,digest)
        SELECT ?2,r.digest FROM ah_source_conversations c JOIN ah_revisions r
        ON r.id=c.revision_id AND r.source_id=c.source_id WHERE c.conversation_id=?1",
        params![x, y],
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO ah_conversation_digests(conversation_id,digest)
                SELECT ?2,digest FROM ah_conversation_digests WHERE conversation_id=?1",
        params![x, y],
    )?;
    // Y now denotes X's sources. Retain earlier receipts for Y as history,
    // then transfer the eligibility each import actually held for X.
    super::move_import::clear_eligibility(tx, y)?;
    tx.execute(
        "INSERT INTO ah_import_conversations(import_id,conversation_id,eligible)
         SELECT import_id,?2,eligible FROM ah_import_conversations WHERE conversation_id=?1
         ON CONFLICT(import_id,conversation_id) DO UPDATE SET eligible=excluded.eligible",
        params![x, y],
    )?;
    tx.execute("DELETE FROM ah_import_conversations WHERE conversation_id=?1", [x])?;
    let copied = tx.execute("INSERT OR IGNORE INTO ah_user_state(conversation_id,starred,put_away,trashed_at,title)
                SELECT ?2,starred,put_away,trashed_at,title FROM ah_user_state WHERE conversation_id=?1
                AND NOT EXISTS(SELECT 1 FROM ah_identity_copies WHERE from_id=?1 AND to_id=?2)",
        params![x,y],
    )?;
    if copied > 0 {
        tx.execute("INSERT INTO ah_identity_copies(from_id,to_id) VALUES(?1,?2)", params![x, y])?;
        tx.execute("UPDATE ah_state_generation SET generation=generation+1 WHERE id=1", ())?;
        tx.execute(
            "INSERT OR REPLACE INTO ah_user_state_pending(conversation_id,generation)
                    SELECT ?1,generation FROM ah_state_generation WHERE id=1",
            [y],
        )?;
    }
    Ok(copied > 0)
}
