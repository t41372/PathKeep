//! Track unprocessed transcript names while admitted capture streams its source projections.
//! Only the existing durable dirty tickets participate in crash and cancellation recovery.
use super::*;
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
    let pin = match options.directory(&source.root)? {
        Some(expected) => match directory_handle(&source.root) {
            Ok(handle) if directory_identity(&handle).is_ok_and(|now| now == expected) => {
                Some((source.root.clone(), Arc::new(handle)))
            }
            _ => {
                issue(&mut discovery_issues, "root_changed", source.root.to_str());
                return Ok(Inventory {
                    discovery: None,
                    files: vec![],
                    issues: discovery_issues,
                    complete: false,
                    state: RootOutcome::default(),
                    tickets: vec![],
                });
            }
        },
        None => None,
    };
    if !files::root_readable(&source.root) {
        issue(&mut discovery_issues, "root_unreadable", source.root.to_str());
        return Ok(Inventory {
            discovery: None,
            files: vec![],
            issues: discovery_issues,
            complete: false,
            state: RootOutcome::default(),
            tickets: vec![],
        });
    }
    let discovery = Discovery::new(&options.cancel, pin);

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
    Ok(Inventory {
        discovery: Some(discovery),
        files,
        issues: discovery_issues,
        complete: discovered.is_ok(),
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
            for planned in &mut inventory.files {
                let file = &planned.artifact;
                check_cancel(options)?;
                if file.kind != ArtifactKind::Transcript {
                    continue;
                }
                let Ok(source) = source_identity(root, file) else { continue };
                if !pending.sources.contains_key(&source) {
                    planned.fresh = file.current
                        && adapter(root.harness).publishes_transcript(&file.relative_path);
                    inventory.tickets.push(source.clone());
                    let name = if adapter(root.harness).needs_first_line_end() {
                        let _decoder = if root.harness == crate::Harness::ClaudeCode {
                            None
                        } else {
                            Some(archive.jobs.enter_scan(&options.cancel)?)
                        };
                        native_name(archive, root, file, options).unwrap_or_default()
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
        archive.publish_settled_reader_heads(&options.cancel, &mut |id, ticket| {
            self.settled(archive, id, ticket)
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
