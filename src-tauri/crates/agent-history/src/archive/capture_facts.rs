//! Record committed file and conversation units. File facts share the raw-head
//! transaction. Identity becomes countable only after a native parse publishes.
use crate::{Archive, Result};
use vault_store::{Db, OptionalRow, Priority, Session, params};

/// Replace the one local witness even when a digest reselects an older revision.
pub(crate) fn remember_facts(
    tx: &Session<'_>,
    source: &str,
    revision: i64,
    facts: Option<&str>,
) -> vault_store::Result<()> {
    if let Some(facts) = facts {
        tx.execute("INSERT INTO ah_file_facts(source_id,revision_id,facts) VALUES(?1,?2,?3)
            ON CONFLICT(source_id) DO UPDATE SET revision_id=excluded.revision_id,facts=excluded.facts",
            params![source,revision,facts])?;
    } else {
        tx.execute("DELETE FROM ah_file_facts WHERE source_id=?1", [source])?;
    }
    Ok(())
}

/// Collect deltas only within a single writer transaction and root. Admission
/// and raw capture calculate exactly the same transitions for either caller.
pub(super) enum FileTotals {
    Immediate,
    Group(std::collections::BTreeMap<&'static str, i64>),
}
impl FileTotals {
    fn add(
        &mut self,
        tx: &Session<'_>,
        run: i64,
        source: &str,
        metric: &'static str,
        n: i64,
    ) -> vault_store::Result<()> {
        match self {
            Self::Immediate => tally(tx, run, source, metric, n),
            Self::Group(totals) => {
                *totals.entry(metric).or_default() += n;
                Ok(())
            }
        }
    }

    pub fn flush(
        self,
        tx: &Session<'_>,
        run: i64,
        scope: (String, String),
    ) -> vault_store::Result<()> {
        if let Self::Group(totals) = self {
            let (tool, root) = scope;
            for (metric, n) in totals {
                tx.execute(
                    "INSERT INTO ah_run_totals(run_id,harness,root,metric,quantity)
                    VALUES(?1,?2,?3,?4,?5) ON CONFLICT(run_id,harness,root,metric)
                    DO UPDATE SET quantity=quantity+excluded.quantity",
                    params![run, tool.as_str(), root.as_str(), metric, n],
                )?;
            }
        }
        Ok(())
    }
}

pub(super) fn file_commit(
    tx: &Session<'_>,
    run: i64,
    source: &str,
    revision: i64,
    bytes: u64,
    unchanged: bool,
    file: &mut super::run_files::File,
    totals: &mut FileTotals,
) -> vault_store::Result<()> {
    if file.saved.is_none() {
        totals.add(
            tx,
            run,
            source,
            if unchanged { "filesUnchanged" } else { "filesCaptured" },
            1,
        )?;
        let kind: String =
            tx.query_one("SELECT kind FROM ah_sources WHERE id=?1", [source], |r| Ok(r.get(0)?))?;
        // Only a file counted in the pending transcript bucket may leave it,
        // even if a later discovery promotes a reference in this same run.
        file.classified = kind != "transcript";
        if !file.classified {
            totals.add(tx, run, source, "unclassified", 1)?;
        }
        if !unchanged {
            totals.add(tx, run, source, "sourceBytes", bytes as i64)?;
            if kind == "attachment" {
                totals.add(tx, run, source, "attachmentsChanged", 1)?;
            }
        }
    } else if let Some((previous_bytes, was_changed)) = file.saved
        && !unchanged
    {
        if !was_changed {
            totals.add(tx, run, source, "filesCaptured", 1)?;
            totals.add(tx, run, source, "filesUnchanged", -1)?;
            totals.add(tx, run, source, "sourceBytes", bytes as i64)?;
        } else {
            totals.add(tx, run, source, "sourceBytes", bytes as i64 - previous_bytes)?;
        }
    }
    let captured = !unchanged || file.saved.is_some_and(|(_, changed)| changed);
    file.saved = Some((bytes as i64, captured));
    if unchanged
        && !captured
        && !tx.query_one(
            "SELECT EXISTS(SELECT 1 FROM ah_source_observations
        WHERE run_id=?1 AND source_id=?2)",
            params![run, source],
            |r| Ok(r.get::<i64>(0)? != 0),
        )?
    {
        return Ok(());
    }
    tx.execute("INSERT INTO ah_run_files(run_id,source_id,revision_id,bytes,outcome,classified)
        VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(run_id,source_id) DO UPDATE SET
        revision_id=excluded.revision_id,bytes=excluded.bytes,classified=excluded.classified,
        outcome=CASE WHEN ah_run_files.outcome='captured' THEN 'captured' ELSE excluded.outcome END",
        params![run,source,revision,bytes as i64,if unchanged {"unchanged"} else {"captured"}, i64::from(file.classified)])?;
    Ok(())
}

pub(super) fn tally(
    tx: &Session<'_>,
    run: i64,
    source: &str,
    metric: &str,
    delta: i64,
) -> vault_store::Result<()> {
    tx.execute(
        "INSERT INTO ah_run_totals(run_id,harness,root,metric,quantity)
        SELECT ?1,harness,root,?3,?4 FROM ah_sources WHERE id=?2
        ON CONFLICT(run_id,harness,root,metric) DO UPDATE SET quantity=quantity+excluded.quantity",
        params![run, source, metric, delta],
    )?;
    Ok(())
}

fn classify_file(
    tx: &Session<'_>,
    run: i64,
    source: &str,
    file: &mut super::run_files::File,
) -> vault_store::Result<()> {
    if file.saved.is_some() && !file.classified {
        tally(tx, run, source, "unclassified", -1)?;
        tx.execute(
            "UPDATE ah_run_files SET classified=1 WHERE run_id=?1 AND source_id=?2",
            params![run, source],
        )?;
        file.classified = true;
    }
    Ok(())
}

pub(super) fn visit_file(
    tx: &Session<'_>,
    run: i64,
    source: &str,
    file: &mut super::run_files::File,
    totals: &mut FileTotals,
) -> vault_store::Result<()> {
    if !file.visited {
        totals.add(tx, run, source, "filesVisited", 1)?;
        file.visited = true;
    }
    Ok(())
}

impl Archive {
    pub(crate) fn file_problem(&self, run: i64, source: &str, metric: &str) -> Result<()> {
        let files = self.run_files.clone();
        let (source, metric) = (source.to_owned(), metric.to_owned());
        self.store.write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
            let added = tx.execute(
                "INSERT OR IGNORE INTO ah_run_file_problems(run_id,source_id,metric)
                 VALUES(?1,?2,?3)",
                params![run, source.as_str(), metric.as_str()],
            )?;
            if added > 0 {
                tally(tx, run, &source, &metric, 1)?;
            }
            if metric == "unknownFormat" {
                classify_file(
                    tx,
                    run,
                    &source,
                    files.lock().expect("run files").file(run, &source),
                )?;
            }
            Ok(())
        })?;
        Ok(())
    }

    /// Retain an observation even when a reviewed directory could not be opened.
    pub fn root_outcome(
        &self,
        run: i64,
        id: &str,
        source: &crate::SourceRoot,
        state: &str,
    ) -> Result<()> {
        let (id, state) = (id.to_owned(), state.to_owned());
        let (tool, path) = (source.harness.to_string(), source.root.to_string_lossy().into_owned());
        self.store.write(Db::AgentHistoryEvidence,Priority::Batch,move |s|{
            s.execute("INSERT OR REPLACE INTO ah_run_roots(run_id,root_id,tool,state) VALUES(?1,?2,?3,?4)",params![run,id,tool.clone(),state.clone()])?;
            s.execute("INSERT INTO ah_root_state(harness,root,state,run_id) VALUES(?1,?2,?3,?4) ON CONFLICT(harness,root) DO UPDATE SET state=excluded.state,run_id=excluded.run_id",params![tool,path,state,run])?;
            Ok(())
        })?;
        Ok(())
    }
    pub(crate) fn unchanged_file(
        &self,
        run: i64,
        source: &str,
        revision: i64,
        bytes: u64,
    ) -> Result<()> {
        self.checked_unchanged_file(run, source, revision, bytes, None)
    }

    /// A full read supplies an observation, clearing the previous witness when
    /// its timestamps were racy. A metadata hit reuses the existing witness.
    pub(crate) fn checked_unchanged_file(
        &self,
        run: i64,
        source: &str,
        revision: i64,
        bytes: u64,
        observed: Option<Option<String>>,
    ) -> Result<()> {
        let source = source.to_owned();
        let files = self.run_files.clone();
        Ok(self.store.write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
            let current = tx.query_one(
                "SELECT latest_revision_id FROM ah_sources WHERE id=?1",
                [source.as_str()],
                |r| Ok(r.get::<Option<i64>>(0)?),
            )?;
            if current != Some(revision) {
                return Err(crate::query::operation(crate::Error::SourceChanged(
                    "source head changed during inspection".into(),
                )));
            }
            if let Some(observed) = observed {
                remember_facts(tx, &source, revision, observed.as_deref())?;
            }
            file_commit(
                tx,
                run,
                &source,
                revision,
                bytes,
                true,
                files.lock().expect("run files").file(run, &source),
                &mut FileTotals::Immediate,
            )
        })?)
    }
    /// An archive from before desktop receipts can already serve this identity.
    pub(crate) fn published_identity(&self, source: &str) -> Result<Option<String>> {
        let source = source.to_owned();
        Ok(self.store.read(Db::AgentHistoryReadModel, move |s| {
            s.query_one(
                "SELECT conversation_id FROM ah_sessions WHERE id=?1 AND native_id<>''",
                [source],
                |r| Ok(r.get::<String>(0)?),
            )
            .optional()
        })?)
    }
    pub(crate) fn interpreted_identity(
        &self,
        source: &str,
        revision: i64,
    ) -> Result<Option<(String, bool)>> {
        let src = source.to_owned();
        Ok(self.store.read(Db::AgentHistoryReadModel, move |tx| {
            tx.query_one(
                "SELECT conversation_id,parent_session_id IS NOT NULL OR parent_path IS NOT NULL
                 FROM ah_sessions WHERE id=?1 AND revision_id=?2 AND native_id<>''",
                params![src, revision],
                |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)? != 0)),
            )
            .optional()
        })?)
    }
}

pub(super) fn record_identity(
    tx: &Session<'_>,
    run: Option<i64>,
    source: &str,
    revision: i64,
    identity: (&str, bool),
    changed: bool,
    previously_known: bool,
    files: &std::sync::Mutex<super::run_files::RunFiles>,
) -> vault_store::Result<Option<&'static str>> {
    let (id, child) = identity;
    let known = previously_known
        || tx.query_one(
            "SELECT EXISTS(SELECT 1 FROM ah_source_conversations WHERE conversation_id=?1)",
            [id],
            |r| Ok(r.get::<i64>(0)? != 0),
        )?;
    tx.execute("INSERT INTO ah_source_conversations(source_id,conversation_id,is_child,revision_id) VALUES(?1,?2,?3,?4)
        ON CONFLICT(source_id) DO UPDATE SET conversation_id=excluded.conversation_id,is_child=excluded.is_child,revision_id=excluded.revision_id
        WHERE conversation_id<>excluded.conversation_id OR is_child<>excluded.is_child OR revision_id<>excluded.revision_id",
        params![source,id,i64::from(child),revision])?;
    let (raw, decoded) = tx.query_one(
        "SELECT r.digest, CASE WHEN src.harness = 'codex' THEN (
             SELECT json_extract(p.report_json, '$.decoded_digest') FROM ah_parse_reports p
             WHERE p.revision_id = r.id AND json_type(p.report_json, '$.decoded_digest') = 'text'
             LIMIT 1
         ) END
         FROM ah_revisions r JOIN ah_sources src ON src.id = r.source_id
         WHERE r.id = ?1",
        [revision],
        |row| Ok((row.get::<String>(0)?, row.get::<Option<String>>(1)?)),
    )?;
    let decoded = decoded.as_deref().unwrap_or(&raw);
    let novel_digest = tx.query_one(
        "SELECT NOT EXISTS(SELECT 1 FROM ah_conversation_digests
            WHERE conversation_id=?1 AND digest IN (?2,?3))",
        params![id, raw.as_str(), decoded],
        |r| Ok(r.get::<i64>(0)? != 0),
    )?;
    tx.execute("INSERT OR IGNORE INTO ah_conversation_digests(conversation_id,digest) VALUES(?1,?2),(?1,?3)",
        params![id,raw.as_str(),decoded])?;
    if novel_digest {
        super::move_import::clear_eligibility(tx, id)?;
    }
    let Some(run) = run else { return Ok(None) };
    classify_file(tx, run, source, files.lock().expect("run files").file(run, source))?;
    let (outcome, metric) = match (known, changed && novel_digest, child) {
        (false, _, true) => ("new-child", "newChildren"),
        (false, _, false) => ("new-root", "newRoots"),
        (true, true, false) => ("updated-root", "updatedRoots"),
        _ => return Ok(None),
    };
    let inserted=tx.execute("INSERT OR IGNORE INTO ah_run_conversations(run_id,conversation_id,source_id,outcome) VALUES(?1,?2,?3,?4)",
        params![run,id,source,outcome])?;
    if inserted > 0 {
        tally(tx, run, source, metric, 1)?;
    }
    Ok((inserted > 0).then_some(outcome))
}

/// A stable partial parse replays the same classified receipt as a per-file visit.
pub(crate) fn classified_unchanged(
    tx: &Session<'_>,
    run: i64,
    source: &str,
    revision: i64,
    bytes: u64,
) -> vault_store::Result<()> {
    let mut file = super::run_files::File::default();
    visit_file(tx, run, source, &mut file, &mut FileTotals::Immediate)?;
    file_commit(tx, run, source, revision, bytes, true, &mut file, &mut FileTotals::Immediate)?;
    classify_file(tx, run, source, &mut file)
}
