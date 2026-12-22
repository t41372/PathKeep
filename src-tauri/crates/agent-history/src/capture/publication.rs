//! Track unprocessed transcript names while admitted capture streams its source projections.
//! Only the existing durable dirty tickets participate in crash and cancellation recovery.
use super::*;
use crate::Harness;
use std::collections::HashMap;
use vault_store::{Db, params};

pub(super) struct Inventory {
    pub root_id: String,
    pub discovery: Option<Discovery<'static>>,
    pub files: Vec<super::preparation::PlannedFile>,
    pub issues: Vec<Diagnostic>,
    pub complete: bool,
    pub state: RootOutcome,
    pub tickets: Vec<String>,
}

pub(super) fn inventory(source: &SourceRoot, options: &BackupOptions) -> Result<Inventory> {
    let identity_root = plan::normalized_root(&source.root)?;
    let root_id = plan::stored_root_identity(source.harness, &identity_root)?;
    let mut discovery_issues = Vec::new();
    let expected = options.directory(&source.root)?;
    let is_directory = expected.is_some() || source.root.is_dir();
    let handle = is_directory.then(|| directory_handle(&source.root).ok()).flatten();
    let same_grant = expected.is_none_or(|id| {
        handle.as_ref().is_some_and(|h| directory_identity(h).is_ok_and(|now| now == *id))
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
            root_id,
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
            files.push(super::preparation::PlannedFile {
                id: plan::stored_source_identity(source.harness, &identity_root, &file).ok(),
                artifact: file,
                work: super::preparation::Work::Skip,
                prior_facts: None,
            });
            Ok(())
        },
        &mut discovery_issues,
    );
    check_cancel(options)?;
    let complete = discovered.is_ok() && !discovery.root_enumeration_failed.get();
    Ok(Inventory {
        root_id,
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
            let parser = super::projection::parser_version(
                root.harness,
                options.max_record_bytes as u64,
                options.max_decoded_bytes,
                None,
            );
            let mut current = std::collections::HashSet::new();
            // Missing files can change an election at the root's absence check.
            loop {
                check_cancel(options)?;
                let path = root.root.to_string_lossy().into_owned();
                let harness = root.harness.as_str();
                let expected = parser.clone();
                let rows = archive.store.read(Db::AgentHistoryReadModel, move |tx| {
                    tx.query(
                        "SELECT id,native_id,rollout_native_id,revision_id,parser_version=?4 FROM ah_sessions
                         INDEXED BY ah_sessions_root_project WHERE harness=?1 AND source_root=?2 AND id>?3 ORDER BY id LIMIT 128",
                        params![harness, path, after,expected],
                        |r| {
                            Ok((
                                r.get::<String>(0)?,
                                r.get::<String>(1)?,
                                r.get::<Option<String>>(2)?,
                                r.get::<i64>(3)?,r.get::<i64>(4)?!=0,
                            ))
                        },
                    )
                })?;
                let Some(last) = rows.last() else { break };
                after = last.0.clone();
                for (source, native, rollout, revision, up_to_date) in rows {
                    if up_to_date {
                        current.insert(revision);
                    }
                    inventory.tickets.push(source.clone());
                    pending.add(harness, &source, native);
                    if let Some(id) = rollout {
                        pending.add(harness, &source, id);
                    }
                }
            }
            let root_path = root.root.to_string_lossy().into_owned();
            let tool = root.harness.as_str();
            let (recorded, mut media) = archive.store.read(Db::AgentHistoryEvidence, move |tx| {
                let mut recorded = HashMap::new();
                let mut media = HashMap::new();
                tx.for_each(&format!("SELECT s.id,r.id,f.facts,r.byte_len,m.conversation_id,
                    CASE WHEN m.source_id IS NOT NULL AND s.harness IN ('codex','claude-code')
                        AND s.kind='transcript' AND s.missing_since IS NULL AND r.bytes_retained=1
                        AND r.capture_format='native' AND json_array_length(p.report_json,'$.references')>0
                        AND {interpreted} THEN p.report_json END
                    FROM ah_sources s JOIN ah_revisions r ON r.id=s.latest_revision_id
                    LEFT JOIN ah_file_facts f ON f.source_id=s.id AND f.revision_id=r.id
                    LEFT JOIN ah_source_conversations m ON m.source_id=s.id AND m.revision_id=r.id
                    LEFT JOIN ah_parse_reports p ON p.revision_id=r.id AND p.parser_version=?3
                    WHERE s.harness=?1 AND s.root=?2", interpreted=super::projection::INTERPRETED_REPORT),
                    params![tool,root_path,parser], |r| {
                        let revision: i64 = r.get(1)?;
                        if let Some(report) = r.get::<Option<String>>(5)? {
                            media.insert(revision,(r.get::<String>(4)?,report));
                        }
                        recorded.insert(r.get::<String>(0)?,(revision,r.get::<Option<String>>(2)?,r.get::<i64>(3)? as u64));
                        Ok(())
                    })?;
                Ok((recorded,media))
            })?;
            for planned in &mut inventory.files {
                let file = &planned.artifact;
                check_cancel(options)?;
                // A child and its launch metadata contribute to the same reader head.
                // Keep its native name pending until both inventory entries settle.
                if let Some(transcript) = subagent_transcript(root.harness, file)
                    && let Some(sidecar) = &planned.id
                    && let Some(name) = native_name(archive, root, &transcript, options)
                {
                    pending.add(root.harness.as_str(), sidecar, name);
                    inventory.tickets.push(sidecar.clone());
                }
                let Some(source) = &planned.id else { continue };
                if matches!(root.harness, Harness::ClaudeCode | Harness::Codex)
                    && (file.current
                        || !adapter(root.harness).publishes_transcript(&file.relative_path))
                    && file.kind != ArtifactKind::Sqlite
                    && !file.relative_path.ends_with("/audit.jsonl")
                    && crate::adapters::state::StateFormat::candidate(root, file).is_none()
                {
                    planned.work = match recorded.get(source) {
                        None => super::preparation::Work::Native(None),
                        Some((id, facts, len)) => {
                            // This witness only schedules CPU work. The ordered capture
                            // still authenticates the file or rechecks its granted path.
                            let matches = facts.as_ref().is_some_and(|expect| {
                                files::facts::Facts::at(&file.path)
                                    .is_ok_and(|f| f.matches_saved(expect))
                            });
                            if !matches {
                                super::preparation::Work::Native(Some((*id, *len)))
                            } else if !file.current
                                && !adapter(root.harness).publishes_transcript(&file.relative_path)
                            {
                                planned.prior_facts.clone_from(facts);
                                super::preparation::Work::RawRetained(*id)
                            } else if file.kind == ArtifactKind::Transcript && !current.contains(id)
                            {
                                planned.prior_facts.clone_from(facts);
                                super::preparation::Work::Retained(*id)
                            } else if current.contains(id)
                                && let Some((conversation, report)) = media.remove(id)
                            {
                                let report: crate::ParseReport = serde_json::from_str(&report)?;
                                if report.references.iter().any(|r| r.kind != "lineage")
                                    && report
                                        .diagnostics
                                        .iter()
                                        .all(|d| !d.save_warning() && !d.omission())
                                {
                                    planned.prior_facts.clone_from(facts);
                                    super::preparation::Work::Refresh {
                                        revision: *id,
                                        conversation,
                                        report: Box::new(report),
                                    }
                                } else {
                                    super::preparation::Work::Skip
                                }
                            } else {
                                super::preparation::Work::Skip
                            }
                        }
                    };
                }
                if file.kind != ArtifactKind::Transcript {
                    continue;
                }
                if !pending.sources.contains_key(source) {
                    inventory.tickets.push(source.clone());
                    let name = if adapter(root.harness).needs_first_line_end() {
                        if recorded.contains_key(source) {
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
                    pending.add(root.harness.as_str(), source, name);
                }
                if let Some(rollout) = adapter(root.harness).physical_source_id(&file.relative_path)
                {
                    pending.add(root.harness.as_str(), source, rollout);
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

    pub fn release_points(
        &self,
        harness: Harness,
        files: &[super::preparation::PlannedFile],
    ) -> std::collections::HashSet<usize> {
        let names: std::collections::HashSet<_> = self
            .waiting
            .values()
            .filter_map(|(_, reason)| match reason {
                Wait::Name(tool, name) if tool == harness.as_str() => Some(name),
                _ => None,
            })
            .collect();
        files
            .iter()
            .enumerate()
            .filter_map(|(i, f)| {
                let keys = self.sources.get(f.id.as_ref()?)?;
                keys.iter().any(|k| names.contains(k)).then_some(i)
            })
            .collect()
    }

    pub fn ready_in(
        &self,
        harness: crate::Harness,
        files: &[super::preparation::PlannedFile],
        names: &[Option<Vec<String>>],
        groups: &[std::ops::Range<usize>],
    ) -> Vec<bool> {
        let pending = self.names.get(harness.as_str());
        let mut released = HashMap::<&str, usize>::new();
        let mut ready = Vec::with_capacity(files.len());
        for group in groups {
            for index in group.clone() {
                if names[index].is_none() {
                    continue;
                }
                let file = &files[index];
                if let Some(keys) = file.id.as_ref().and_then(|id| self.sources.get(id)) {
                    for key in keys {
                        *released.entry(key).or_default() += 1;
                    }
                }
            }
            for keys in &names[group.clone()] {
                let Some(keys) = keys else {
                    ready.push(false);
                    continue;
                };
                ready.push(std::iter::once("").chain(keys.iter().map(String::as_str)).all(|key| {
                    pending.and_then(|p| p.get(key)).copied().unwrap_or(0)
                        <= released.get(key).copied().unwrap_or(0)
                }));
            }
        }
        ready
    }

    pub fn finish(&mut self, harness: crate::Harness, source: &str) {
        let Some(keys) = self.sources.remove(source) else { return };
        let counts = self.names.get_mut(harness.as_str()).expect("registered tool");
        for key in keys {
            let n = counts.get_mut(&key).expect("registered name");
            *n -= 1;
            if *n == 0 {
                counts.remove(&key);
            }
        }
    }

    pub fn publish(
        pending: &std::sync::Mutex<Self>,
        archive: &Archive,
        options: &BackupOptions,
    ) -> Result<()> {
        let _gate = archive
            .publication_gate
            .lock()
            .map_err(|_| Error::Integrity("publication lock".into()))?;
        archive.reader_publication_time.measure(|| {
            archive.publish_settled_reader_heads(&options.cancel, &mut |tickets| {
                Self::settled(pending, archive, tickets)
            })
        })
    }

    fn settled(
        pending: &std::sync::Mutex<Self>,
        archive: &Archive,
        tickets: Vec<(String, String)>,
    ) -> Result<Vec<(String, String)>> {
        let state = pending.lock().expect("pending families");
        let tickets: Vec<_> = tickets
            .into_iter()
            .filter(|(id, ticket)| {
                state.waiting.get(id).is_none_or(|(previous, reason)| {
                    previous != ticket
                        || !match reason {
                            Wait::Source(source) => state.sources.contains_key(source),
                            Wait::Name(tool, name) => {
                                state.names.get(tool).is_some_and(|names| names.contains_key(name))
                            }
                            Wait::EndOfRun => true,
                        }
                })
            })
            .collect();
        drop(state);
        if tickets.is_empty() {
            return Ok(tickets);
        }
        let parent = crate::query::parents::native_link("parent_session_id", "parent_path");
        let fork = crate::query::parents::native_link("forked_from_native_id", "fork_path");
        let ids = serde_json::to_string(&tickets.iter().map(|(id, _)| id).collect::<Vec<_>>())?;
        let select = format!(
            "SELECT s.conversation_id,s.id,s.harness,s.native_id,s.parent_session_id,
                s.forked_from_native_id,s.lineage_base_native_id,
                (s.parent_session_id IS NOT NULL AND {parent} IS NULL)
                OR (s.forked_from_native_id IS NOT NULL AND {fork} IS NULL)
                OR (s.lineage_base_native_id IS NOT NULL AND NOT EXISTS(
                    SELECT 1 FROM ah_sessions base WHERE base.harness=s.harness
                    AND base.rollout_native_id=s.lineage_base_native_id))
                FROM json_each(?1) j CROSS JOIN ah_sessions s ON s.conversation_id=CAST(j.value AS TEXT)"
        );
        let members = archive.store.read(Db::AgentHistoryReadModel, move |tx| {
            tx.query(&select, [ids], |r| {
                let keys = [r.get::<Option<String>>(3)?, r.get(4)?, r.get(5)?, r.get(6)?];
                Ok((
                    r.get::<String>(0)?,
                    r.get::<String>(1)?,
                    r.get::<String>(2)?,
                    keys,
                    r.get::<i64>(7)? != 0,
                ))
            })
        })?;
        let mut state = pending.lock().expect("pending families");
        let mut held = HashMap::new();
        for (id, source, harness, keys, unresolved) in members {
            let reason = if state.sources.contains_key(&source) {
                Wait::Source(source)
            } else if let Some(names) = state.names.get(&harness)
                && let Some(key) = std::iter::once(String::new())
                    .chain(keys.into_iter().flatten())
                    .find(|name| names.contains_key(name))
            {
                Wait::Name(harness, key)
            } else if unresolved {
                Wait::EndOfRun
            } else {
                continue;
            };
            held.entry(id).or_insert(reason);
        }
        Ok(tickets
            .into_iter()
            .filter(|(id, ticket)| {
                if let Some(reason) = held.remove(id) {
                    state.waiting.insert(id.clone(), (ticket.clone(), reason));
                    false
                } else {
                    state.waiting.remove(id);
                    true
                }
            })
            .collect())
    }
}
