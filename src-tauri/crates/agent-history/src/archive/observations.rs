//! Responsibilities: append source sightings and changed folder facts beside raw evidence.
//! Not responsible for: source discovery, git reads or inferring deletion from unreadable roots.
use super::Archive;
use crate::{Result, SourceRoot};
use serde::Serialize;
use vault_store::{Db, OptionalRow, Priority, params};

/// Folder history remains readable after its native working directory disappears.
#[derive(Debug, Serialize)]
pub struct FolderObservation {
    pub path: String,
    pub exists: bool,
    pub observed_at: i64,
    pub git: Option<crate::capture::git::GitObservation>,
}

pub(super) fn record_sighting(
    tx: &vault_store::Session<'_>,
    run: i64,
    id: &str,
    seen: bool,
    now: i64,
) -> vault_store::Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO ah_source_observations(run_id,source_id,seen,observed_at)
        VALUES(?1,?2,?3,?4)",
        params![run, id, i64::from(seen), now],
    )?;
    Ok(())
}

pub(super) fn observation(
    tx: &vault_store::Session<'_>,
    run: i64,
    id: &str,
    seen: bool,
    now: i64,
    file: &mut super::run_files::File,
) -> vault_store::Result<bool> {
    let (missing, first) = tx.query_one(
        "SELECT missing_since IS NOT NULL,last_seen_at IS NULL OR awaiting_local_sighting=1
        FROM ah_sources WHERE id=?1",
        [id],
        |r| Ok((r.get::<i64>(0)? != 0, r.get::<i64>(1)? != 0)),
    )?;
    file.seen |= seen;
    if !seen && !file.absent {
        super::capture_facts::tally(tx, run, id, "filesAbsent", 1)?;
        file.absent = true;
    }
    if (seen && !missing && !first) || (!seen && missing) {
        return Ok(false);
    }
    record_sighting(tx, run, id, seen, now)?;
    if seen {
        tx.execute(
            "
                UPDATE ah_sources SET last_seen_at=?1, missing_since=NULL,awaiting_local_sighting=0 WHERE id=?2",
            params![now, id],
        )?;
    } else {
        tx.execute(
            concat!("UPDATE ah_sources SET last_seen_at=(SELECT ", super::effective_last_seen!(),
                " FROM ah_sources s WHERE s.id=?2), missing_since=?1 WHERE id=?2 AND missing_since IS NULL"),
            params![now, id],
        )?;
    }
    Ok(missing == seen)
}

impl Archive {
    pub(crate) fn observe_source(&self, run: i64, id: &str, seen: bool) -> Result<()> {
        let source = id.to_owned();
        let id = id.to_owned();
        let now = chrono::Utc::now().timestamp_millis();
        let files = self.run_files.clone();
        let changed = self.store.write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
            let mut files = files.lock().expect("run files");
            let changed = observation(tx, run, &id, seen, now, files.file(run, &id))?;
            if seen {
                let (tool, root) = tx.query_one(
                    "SELECT harness,root FROM ah_sources WHERE id=?1",
                    [id.as_str()],
                    |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?)),
                )?;
                files.sighting(&tool, &root, &id, now);
            }
            Ok(changed)
        })?;
        if changed {
            let _gate = self
                .publication_gate
                .lock()
                .map_err(|_| crate::Error::Integrity("publication lock".into()))?;
            self.refresh_presence_locked(source)?;
        }
        Ok(())
    }

    /// Counts in the run's totals the files an earlier backup already recorded as gone. Every
    /// backup finds them gone again, and nothing else about them is written.
    fn count_still_absent(&self, run: i64, ids: Vec<String>) -> Result<()> {
        let files = self.run_files.clone();
        self.store.write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
            let mut files = files.lock().expect("run files");
            let uncounted: Vec<_> = ids.iter().filter(|id| !files.file(run, id).absent).collect();
            // One folder's files, so any of them names the folder the total belongs to.
            if let Some(any) = uncounted.first() {
                super::capture_facts::tally(tx, run, any, "filesAbsent", uncounted.len() as i64)?;
            }
            for id in uncounted {
                files.file(run, id).absent = true;
            }
            Ok(())
        })?;
        Ok(())
    }

    pub(super) fn refresh_presence_locked(&self, source: String) -> Result<()> {
        self.store.write(Db::AgentHistoryReadModel, Priority::Batch, move |tx| {
            crate::read_model::publication::refresh(tx, &source, None)
        })?;
        self.flush_reader_heads()?;
        Ok(())
    }

    pub(crate) fn observe_missing(
        &self,
        run: i64,
        root: &SourceRoot,
        discovery: &crate::capture::Discovery,
    ) -> Result<bool> {
        let Ok(metadata) = discovery.metadata(&root.root) else { return Ok(false) };
        let single_file = metadata.is_file();
        let tool = root.harness.as_str();
        let path = root.root.to_string_lossy();
        let mut after = String::new();
        let mut fully_listed = true;
        let mut still_absent = Vec::new();
        loop {
            discovery.check()?;
            if !discovery.still_selected() {
                return Ok(false);
            }
            let folder = path.to_string();
            let receipts = self.run_files.clone();
            let (page, next) = self.store.read(Db::AgentHistoryEvidence, move |tx| {
                // Stream witnessed IDs past the cursor. Only unknown paths need a
                // filesystem check; return those in bounded batches.
                let mut statement = tx.prepare(
                    "SELECT id,relative_path,missing_since IS NOT NULL FROM ah_sources
                    WHERE root=?1 AND harness=?2 AND id>?3 ORDER BY id LIMIT 8192",
                )?;
                let mut rows = statement.query(params![folder, tool, after])?;
                let receipts = receipts.lock().expect("run files");
                let mut unknown = Vec::new();
                let mut scanned = 0;
                while let Some(row) = rows.next()? {
                    let id: String = row.get(0)?;
                    if !receipts.seen(run, &id) {
                        let known_absent = row.get::<i64>(2)? != 0;
                        unknown.push((id.clone(), row.get::<String>(1)?, known_absent));
                    }
                    scanned += 1;
                    if scanned == 8192 || unknown.len() == 128 {
                        return Ok((unknown, Some(id)));
                    }
                }
                Ok((unknown, None))
            })?;
            for (id, relative, known_absent) in page {
                discovery.check()?;
                // Container membership is observable only inside its producer's completed census.
                if !self.run_files.lock().expect("run files").seen(run, &id) {
                    if crate::adapters::adapter(root.harness).virtual_member(&relative) {
                        fully_listed = false;
                        continue;
                    }
                    let path =
                        if single_file { root.root.clone() } else { root.root.join(relative) };
                    match discovery.metadata(&path) {
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                            if !discovery.still_selected() {
                                return Ok(false);
                            }
                            if known_absent {
                                still_absent.push(id);
                            } else {
                                self.observe_source(run, &id, false)?;
                            }
                        }
                        Ok(metadata) if metadata.is_file() => {
                            self.observe_source(run, &id, true)?
                        }
                        _ => fully_listed = false,
                    }
                }
            }
            if let Some(cursor) = next {
                after = cursor;
            } else {
                if !discovery.still_selected() {
                    return Ok(false);
                }
                if !still_absent.is_empty() {
                    self.count_still_absent(run, still_absent)?;
                }
                if fully_listed {
                    self.finish_listing(run, tool, &path)?;
                }
                return Ok(true);
            }
        }
    }

    fn finish_listing(&self, run: i64, tool: &'static str, path: &str) -> Result<()> {
        let listed_at = chrono::Utc::now().timestamp_millis();
        let key = path.to_owned();
        self.store.write(Db::AgentHistoryEvidence,Priority::Batch,move |tx|
            tx.execute("INSERT INTO ah_root_state(harness,root,state,run_id,listed_at) VALUES(?1,?2,'available',?3,?4)
                ON CONFLICT(harness,root) DO UPDATE SET listed_at=excluded.listed_at",params![tool,key,run,listed_at]))?;
        self.run_files.lock().expect("run files").listed(tool, path);
        Ok(())
    }

    pub(crate) fn observe_folder(
        &self,
        path: &str,
        exists: bool,
        checked_git: bool,
        git: Option<crate::capture::git::GitObservation>,
    ) -> Result<()> {
        let path = path.to_owned();
        let git = git.map(|g| serde_json::to_string(&g)).transpose()?;
        let now = chrono::Utc::now().timestamp_millis();
        self.store.write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
            let previous = tx
                .query_one(
                    "
                SELECT exists_on_disk, git_json FROM ah_folder_observations WHERE path=?1 ORDER BY
                id DESC LIMIT 1",
                    [path.as_str()],
                    |r| Ok((r.get::<i64>(0)? != 0, r.get::<Option<String>>(1)?)),
                )
                .optional()?;
            // A backup with git disabled can update existence. An unchanged directory's
            // last observed repository is still the last time we actually looked.
            if !checked_git
                && previous.as_ref().is_some_and(|(was_present, _)| *was_present == exists)
            {
                return Ok(());
            }
            if previous != Some((exists, git.clone())) {
                tx.execute(
                    "
                INSERT INTO ah_folder_observations(path, exists_on_disk, observed_at, git_json)
                VALUES(?1, ?2, ?3, ?4)",
                    params![path, i64::from(exists), now, git],
                )?;
            }
            Ok(())
        })?;
        Ok(())
    }

    /// Provides bounded pages of irreplaceable folder observations, newest first.
    pub fn folders(
        &self,
        path: Option<&str>,
        before: Option<i64>,
        limit: usize,
    ) -> Result<crate::query::Page<FolderObservation>> {
        let _job = self.jobs.enter(None)?;
        let count = crate::query::page_limit(limit)?;
        let path = path.map(str::to_owned);
        let mut rows = self.store.read(Db::AgentHistoryEvidence, move |tx| {
            tx.query(
                "
            SELECT id, path, exists_on_disk, observed_at, git_json FROM ah_folder_observations
            WHERE (?1 IS NULL OR path=?1) AND id<?2 ORDER BY id DESC LIMIT ?3",
                params![path, before.unwrap_or(i64::MAX), count + 1],
                |r| {
                    Ok((
                        r.get::<i64>(0)?,
                        FolderObservation {
                            path: r.get(1)?,
                            exists: r.get::<i64>(2)? != 0,
                            observed_at: r.get(3)?,
                            git: r
                                .get::<Option<String>>(4)?
                                .map(|s| serde_json::from_str(&s))
                                .transpose()
                                .map_err(crate::query::operation)?,
                        },
                    ))
                },
            )
        })?;
        let more = rows.len() > limit;
        rows.truncate(limit);
        let next_cursor = more.then(|| rows.last().unwrap().0.to_string());
        Ok(crate::query::Page {
            items: rows.into_iter().map(|(_, item)| item).collect(),
            next_cursor,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pinned_observation_refuses_recorded_git_descendant() {
        let temp = tempfile::tempdir().unwrap();
        let a = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
        let root = SourceRoot { harness: crate::Harness::Pi, root: temp.path().join("pi") };
        let path = root.root.join("project/.GiT/private.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"private").unwrap();
        let artifact = crate::Artifact {
            kind: crate::ArtifactKind::Transcript,
            path,
            relative_path: "project/.GiT/private.jsonl".into(),
            generation: None,
            current: true,
            project_hint: None,
        };
        a.begin_revision("recorded", &root, &artifact).unwrap();
        let pin = crate::capture::directory_handle(&root.root).unwrap();
        let discovery = crate::capture::Discovery::new(
            &Default::default(),
            Some((root.root.clone(), std::sync::Arc::new(pin))),
        );
        assert!(a.observe_missing(1, &root, &discovery).unwrap());
        assert!(a.source("recorded").unwrap().last_seen_at.is_none());
    }
}
