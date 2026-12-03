//! Track unprocessed transcript names while admitted capture streams its source projections.
//! Only the existing durable dirty tickets participate in crash and cancellation recovery.
use super::*;
use crate::Harness;
use std::collections::HashMap;
use vault_store::{Db, params};

pub(super) struct Inventory {
    pub discovery: Option<Discovery<'static>>,
    pub files: Vec<super::preparation::PlannedFile>,
    pub issues: Vec<Diagnostic>,
    pub complete: bool,
    pub state: RootOutcome,
    pub tickets: Vec<String>,
}

pub(super) fn inventory(source: &SourceRoot, options: &BackupOptions) -> Result<Inventory> {
    let mut discovery_issues = Vec::new();
    let expected = options.directory(&source.root)?;
    let is_directory = expected.is_some() || source.root.is_dir();
    let handle = is_directory.then(|| directory_handle(&source.root).ok()).flatten();
    let same_grant = expected.is_none_or(|id| {
        handle.as_ref().is_some_and(|h| directory_identity(h).is_ok_and(|now| now == id))
    });
    let pinned = handle.is_some();
    let discovery =
        Discovery::new(&options.cancel, handle.map(|h| (source.root.clone(), Arc::new(h))));
    let readable = if is_directory {
        pinned && discovery.reread_dir(&source.root).is_ok()
    } else {
        files::root_readable(&source.root)
    };
    if !same_grant || !readable {
        issue(
            &mut discovery_issues,
            if same_grant { "root_unreadable" } else { "root_changed" },
            source.root.to_str(),
        );
        return Ok(Inventory {
            discovery: None,
            files: vec![],
            issues: discovery_issues,
            complete: false,
            state: RootOutcome::default(),
            tickets: vec![],
        });
    }
    let mut files = Vec::new();
    let discovered = adapter(source.harness).discover_cancellable(
        &discovery,
        source,
        &mut |file| {
            files.push(super::preparation::PlannedFile { artifact: file, fresh: false });
            Ok(())
        },
        &mut discovery_issues,
    );
    check_cancel(options)?;
    let complete = discovered.is_ok() && !discovery.root_enumeration_failed.get();
    Ok(Inventory {
        discovery: Some(discovery),
        files,
        issues: discovery_issues,
        complete,
        state: RootOutcome::default(),
        tickets: vec![],
    })
}

// Claude's adapter binds identity to the owned layout. Other JSONL adapters
// use the native header. A new file can be a copy under a different filename.
// Read only a bounded header for scheduling; capture still verifies the whole file.
fn native_name(
    archive: &Archive,
    root: &SourceRoot,
    file: &Artifact,
    options: &BackupOptions,
) -> Option<String> {
    use std::io::{BufRead, Read};
    let tool = adapter(root.harness);
    let first = if root.harness == crate::Harness::ClaudeCode {
        serde_json::Value::Null
    } else {
        let directory = options.directory(&root.root).ok()?;
        let handle = archive.source_files.open_header(&file.path, &root.root, directory).ok()?;
        let input = common::decoded_reader(Box::new(handle), &file.relative_path).ok()?;
        let mut line = Vec::new();
        let limit = options.max_decoded_bytes.min(options.max_record_bytes as u64).min(64 * 1024);
        input.take(limit).read_until(b'\n', &mut line).ok()?;
        if line.last() != Some(&b'\n') {
            return None;
        }
        serde_json::from_slice(&line).ok()?
    };
    let id =
        tool.conversation_key(&Default::default(), "", &file.relative_path, "", &first).native_id;
    (!id.is_empty()).then_some(id)
}

pub(super) fn subagent_transcript(harness: Harness, file: &Artifact) -> Option<Artifact> {
    if harness != Harness::ClaudeCode || !file.relative_path.contains("/subagents/") {
        return None;
    }
    let stem = file.relative_path.strip_suffix(".meta.json")?;
    Some(Artifact { relative_path: format!("{stem}.jsonl"), ..file.clone() })
}

enum Wait {
    Source(String),
    Name(String, String),
    EndOfRun,
}

#[derive(Default)]
pub(super) struct Pending {
    sources: HashMap<String, Vec<String>>,
    names: HashMap<String, HashMap<String, usize>>,
    waiting: HashMap<String, (String, Wait)>,
}

impl Pending {
    pub fn plan(
        archive: &Archive,
        roots: &[SourceRoot],
        inventories: &mut [Inventory],
        options: &BackupOptions,
    ) -> Result<Self> {
        let mut pending = Self::default();
        for (root, inventory) in roots.iter().zip(inventories) {
            let mut after = String::new();
            // Missing files can change an election at the root's absence check.
            loop {
                check_cancel(options)?;
                let path = root.root.to_string_lossy().into_owned();
                let harness = root.harness.as_str();
                let rows = archive.store.read(Db::AgentHistoryReadModel, move |tx| {
                    tx.query(
                        "SELECT id,native_id,rollout_native_id FROM ah_sessions
                         WHERE harness=?1 AND source_root=?2 AND id>?3 ORDER BY id LIMIT 128",
                        params![harness, path, after],
                        |r| {
                            Ok((
                                r.get::<String>(0)?,
                                r.get::<String>(1)?,
                                r.get::<Option<String>>(2)?,
                            ))
                        },
                    )
                })?;
                let Some(last) = rows.last() else { break };
                after = last.0.clone();
                for (source, native, rollout) in rows {
                    inventory.tickets.push(source.clone());
                    pending.add(harness, &source, native);
                    if let Some(id) = rollout {
                        pending.add(harness, &source, id);
                    }
                }
            }
            let root_path = root.root.to_string_lossy().into_owned();
            let tool = root.harness.as_str();
            let recorded=archive.store.read(Db::AgentHistoryEvidence,move |tx| {
                tx.query("SELECT id FROM ah_sources WHERE harness=?1 AND root=?2 AND latest_revision_id IS NOT NULL",
                    params![tool,root_path],|r|Ok(r.get::<String>(0)?))
            })?.into_iter().collect::<std::collections::HashSet<_>>();
            for planned in &mut inventory.files {
                let file = &planned.artifact;
                check_cancel(options)?;
                // A child and its launch metadata contribute to the same reader head.
                // Keep its native name pending until both inventory entries settle.
                if let Some(transcript) = subagent_transcript(root.harness, file)
                    && let Ok(sidecar) = source_identity(root, file)
                    && let Some(name) = native_name(archive, root, &transcript, options)
                {
                    pending.add(root.harness.as_str(), &sidecar, name);
                    inventory.tickets.push(sidecar);
                }
                if file.kind != ArtifactKind::Transcript {
                    continue;
                }
                let Ok(source) = source_identity(root, file) else { continue };
                if !pending.sources.contains_key(&source) {
                    planned.fresh = !recorded.contains(&source)
                        && file.current
                        && adapter(root.harness).publishes_transcript(&file.relative_path);
                    inventory.tickets.push(source.clone());
                    let name = if adapter(root.harness).needs_first_line_end() {
                        if recorded.contains(&source) {
                            // A pending interpretation can choose a different native ID. Hold its
                            // peers until capture resolves it without opening the native header.
                            String::new()
                        } else {
                            let _decoder = if root.harness == crate::Harness::ClaudeCode {
                                None
                            } else {
                                Some(archive.jobs.enter_scan(&options.cancel)?)
                            };
                            native_name(archive, root, file, options).unwrap_or_default()
                        }
                    } else {
                        source.clone()
                    };
                    pending.add(root.harness.as_str(), &source, name);
                }
                if let Some(rollout) = adapter(root.harness).physical_source_id(&file.relative_path)
                {
                    pending.add(root.harness.as_str(), &source, rollout);
                }
            }
        }
        Ok(pending)
    }

    fn add(&mut self, harness: &str, source: &str, name: String) {
        let keys = self.sources.entry(source.to_owned()).or_default();
        if !keys.contains(&name) {
            *self.names.entry(harness.to_owned()).or_default().entry(name.clone()).or_default() +=
                1;
            keys.push(name);
        }
    }

    pub fn finish(&mut self, harness: crate::Harness, source: &str) {
        let Some(keys) = self.sources.remove(source) else {
            return;
        };
        let counts = self.names.get_mut(harness.as_str()).expect("registered tool");
        for key in keys {
            let n = counts.get_mut(&key).expect("registered name");
            *n -= 1;
            if *n == 0 {
                counts.remove(&key);
            }
        }
    }

    pub fn publish(&mut self, archive: &Archive, options: &BackupOptions) -> Result<()> {
        let _gate = archive
            .publication_gate
            .lock()
            .map_err(|_| Error::Integrity("publication lock".into()))?;
        archive.reader_publication_time.measure(|| {
            archive.publish_settled_reader_heads(&options.cancel, &mut |id, ticket| {
                self.settled(archive, id, ticket)
            })
        })
    }

    fn settled(&mut self, archive: &Archive, id: &str, ticket: &str) -> Result<bool> {
        // Orphans can span thousands of unrelated captures. Only resolve their
        // membership again when the ticket changes or its awaited source arrives.
        if let Some((previous, reason)) = self.waiting.get(id)
            && previous == ticket
        {
            let held = match reason {
                Wait::Source(source) => self.sources.contains_key(source),
                Wait::Name(tool, name) => {
                    self.names.get(tool).is_some_and(|names| names.contains_key(name))
                }
                Wait::EndOfRun => true,
            };
            if held {
                return Ok(false);
            }
        }
        let reason = self.wait_reason(archive, id)?;
        if let Some(reason) = reason {
            self.waiting.insert(id.into(), (ticket.into(), reason));
            return Ok(false);
        }
        self.waiting.remove(id);
        Ok(true)
    }

    fn wait_reason(&self, archive: &Archive, id: &str) -> Result<Option<Wait>> {
        let parent = crate::query::parents::native_link("parent_session_id", "parent_path");
        let fork = crate::query::parents::native_link("forked_from_native_id", "fork_path");
        let id = id.to_owned();
        let select = format!(
            "SELECT s.id,s.harness,s.native_id,s.parent_session_id,
                s.forked_from_native_id,s.lineage_base_native_id,
                (s.parent_session_id IS NOT NULL AND {parent} IS NULL)
                OR (s.forked_from_native_id IS NOT NULL AND {fork} IS NULL)
                OR (s.lineage_base_native_id IS NOT NULL AND NOT EXISTS(
                    SELECT 1 FROM ah_sessions base WHERE base.harness=s.harness
                    AND base.rollout_native_id=s.lineage_base_native_id))
                FROM ah_sessions s WHERE s.conversation_id=?1"
        );
        let members = archive.store.read(Db::AgentHistoryReadModel, move |tx| {
            tx.query(&select, [id], |r| {
                let keys = [r.get::<Option<String>>(2)?, r.get(3)?, r.get(4)?, r.get(5)?];
                Ok((r.get::<String>(0)?, r.get::<String>(1)?, keys, r.get::<i64>(6)? != 0))
            })
        })?;
        for (source, harness, keys, unresolved) in members {
            if self.sources.contains_key(&source) {
                return Ok(Some(Wait::Source(source)));
            }
            if let Some(names) = self.names.get(&harness)
                && let Some(key) = std::iter::once(String::new())
                    .chain(keys.into_iter().flatten())
                    .find(|name| names.contains_key(name))
            {
                return Ok(Some(Wait::Name(harness, key)));
            }
            if unresolved {
                return Ok(Some(Wait::EndOfRun));
            }
        }
        Ok(None)
    }
}
