//! Reinterpret stale retained transcripts in source-ID order. Each batch owns
//! the producer slot through publication and search. No native files are opened.
use super::{BackupOptions, check_cancel, projection, reparse};
use crate::{Archive, Error, Harness, Result, adapters::adapter, archive::PublishedRename};
use std::collections::{BTreeMap, BTreeSet};
use vault_store::{Db, Priority, params};

// This disposable per-source entry remembers a completed native refusal. A cached
// successful parse or an interrupted staging attempt never sets it.
const LIMITATION_PREFIX: &str = "retained-head-limitation/";

impl Archive {
    /// Give a newly opened archive one pass over its retained transcript heads.
    pub fn maintain_retained_heads(&self) -> Result<()> {
        for harness in Harness::ALL {
            let mut after = String::new();
            let mut interrupted = false;
            loop {
                let options = BackupOptions { read_git: false, ..Default::default() };
                let lease = self.jobs.maintenance_batch(&options.cancel)?;
                let batch = self.maintain_head_batch(harness, &after, &options, interrupted);
                drop(lease);
                match batch {
                    Ok(Some(last)) => {
                        after = last;
                        interrupted = false;
                    }
                    Ok(None) => break,
                    Err(Error::Cancelled | Error::Store(vault_store::Error::Cancelled { .. }))
                        if options.cancel.check().is_err() =>
                    {
                        interrupted = true;
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(())
    }

    fn maintain_head_batch(
        &self,
        harness: Harness,
        after: &str,
        options: &BackupOptions,
        interrupted: bool,
    ) -> Result<Option<String>> {
        let after = after.to_owned();
        let page = self.store.read(Db::AgentHistoryEvidence, move |tx| {
            tx.query(
                "SELECT s.id, s.latest_revision_id, s.relative_path, c.revision_id, c.conversation_id
                 FROM ah_sources s LEFT JOIN ah_source_conversations c ON c.source_id = s.id
                 WHERE s.harness = ?1 AND s.kind = 'transcript' AND s.id > ?2
                 ORDER BY s.id LIMIT 128",
                params![harness.as_str(), after],
                |row| {
                    Ok((
                        row.get::<String>(0)?,
                        row.get::<Option<i64>>(1)?,
                        row.get::<String>(2)?,
                        row.get::<Option<i64>>(3)?,
                        row.get::<Option<String>>(4)?,
                    ))
                },
            )
        })?;
        let Some(last) = page.last().map(|row| row.0.clone()) else { return Ok(None) };
        let ids = serde_json::to_string(&page.iter().map(|r| &r.0).collect::<Vec<_>>())?;
        let parser = projection::parser_version(
            harness,
            options.max_record_bytes as u64,
            options.max_decoded_bytes,
            None,
        );
        let (published, limitations) = self.store.read(Db::AgentHistoryReadModel, move |tx| {
            let rows = tx.query(
                // From the batch outward: left to choose, Turso walked every published
                // version and reparsed the batch for each.
                "SELECT DISTINCT v.source, v.revision, s.parser_version, v.record_limit, v.decoded_limit, s.conversation_id
                 FROM json_each(?1) wanted
                 CROSS JOIN ah_sessions s INDEXED BY sqlite_autoindex_ah_sessions_1
                      ON s.id = CAST(wanted.value AS TEXT)
                 CROSS JOIN ah_reader_version v INDEXED BY ah_reader_version_source
                      ON v.source = s.id AND v.state = 'published' AND v.attempt = s.projection_id
                 CROSS JOIN ah_reader_member m INDEXED BY ah_reader_member_source
                      ON m.source = s.id AND m.version = v.token
                 CROSS JOIN ah_reader_head h INDEXED BY sqlite_autoindex_ah_reader_head_2
                      ON h.publication = m.publication",
                [ids.as_str()],
                |row| Ok((
                    row.get::<String>(0)?,
                    row.get::<i64>(1)?,
                    row.get::<String>(2)?,
                    row.get::<i64>(3)? as u64,
                    row.get::<i64>(4)? as u64,
                    row.get::<String>(5)?,
                )),
            )?;
            let mut published = BTreeMap::new();
            for (source, revision, version, record, decoded, conversation) in rows {
                if projection::current_publication(harness, &version, record, decoded) {
                    let gap = super::unreadable::published_version(&version);
                    published.insert(source, (revision, gap, conversation));
                }
            }
            let limitations = tx.query(
                "SELECT wanted.value, m.value FROM json_each(?1) wanted
                 JOIN ah_meta m ON m.key = (?2 || wanted.value)",
                params![ids, LIMITATION_PREFIX],
                |row| Ok((row.get::<String>(0)?, row.get::<String>(1)?)),
            )?.into_iter().collect::<BTreeMap<_, _>>();
            Ok((published, limitations))
        })?;
        let mut work = false;
        let mut checked_renames = BTreeSet::new();
        let active: Vec<_> = page
            .iter()
            .map(|(id, head, path, membership, _)| {
                matches!(harness, Harness::ClaudeCode | Harness::Codex)
                    && head.is_some()
                    && adapter(harness).publishes_transcript(path)
                    && !published.get(id).is_some_and(|(ready, gap, _)| {
                        Some(*ready) == *head && (*gap || membership == head)
                    })
                    && !limitations.get(id).is_some_and(|stamp| {
                        stamp == &format!("{}:{parser}", head.unwrap_or_default())
                    })
            })
            .collect();
        super::lanes::ordered(
            &active,
            &options.cancel,
            |index, stop, budget| {
                let (id, head, path, _, _) = &page[index];
                let Some(revision) = *head else { return Ok(None) };
                let provenance = self.source(id)?;
                let root = crate::SourceRoot { harness, root: provenance.root.into() };
                let file = crate::Artifact {
                    path: root.root.join(path),
                    relative_path: path.clone(),
                    kind: crate::ArtifactKind::Transcript,
                    project_hint: self.retained_project_hint(revision)?,
                    generation: None,
                    current: true,
                };
                let limits = super::rebuild::budgets(self, revision, options)?;
                super::preparation::retained(
                    self, revision, &root, &file, &limits, stop, id, budget,
                )
            },
            |lanes| {
                for (index, (id, head, path, membership, conversation)) in
                    page.iter().cloned().enumerate()
                {
                    let prepared = lanes.take(index)?;
                    check_cancel(options)?;
                    let Some(revision) = head else { continue };
                    if !adapter(harness).publishes_transcript(&path) {
                        continue;
                    }
                    if let Some((ready, gap, published_id)) = published.get(&id)
                        && *ready == revision
                        && (*gap || membership == head)
                    {
                        // All sources of a rename must enter the same batch, including
                        // siblings outside this page. Their projections already serve.
                        if !gap
                            && conversation.as_ref() != Some(published_id)
                            && checked_renames.insert(published_id.clone())
                            && let Some(rename) =
                                PublishedRename::at_source(&self.store, &id, published_id)?
                        {
                            if !work {
                                self.begin_identity_batch()?;
                                work = true;
                            }
                            rename.observe(self, &options.cancel)?;
                        }
                        continue;
                    }
                    let stamp = format!("{revision}:{parser}");
                    if limitations.get(&id) == Some(&stamp) {
                        continue;
                    }
                    if path.ends_with("/audit.jsonl")
                        && self.retired_fallback(&self.source(&id)?)?
                    {
                        continue;
                    }
                    if !work {
                        self.begin_identity_batch()?;
                        work = true;
                    }
                    let limited = match self.reinterpret_prepared(
                        &id,
                        options,
                        reparse::Mode::Maintenance,
                        prepared,
                    ) {
                        Ok((_, observed)) => !observed,
                        Err(error) if reparse::native_limitation(&error) => true,
                        Err(error) => return Err(error),
                    };
                    if limited {
                        check_cancel(options)?;
                        self.set_coverage(&id, false)?;
                        self.store.write(Db::AgentHistoryReadModel, Priority::Batch, move |s| {
                            s.execute(
                                "INSERT OR REPLACE INTO ah_meta(key,value) VALUES(?1,?2)",
                                params![format!("{LIMITATION_PREFIX}{id}"), stamp],
                            )?;
                            Ok(())
                        })?;
                    }
                }
                if work {
                    self.finish_identity_batch(
                        crate::archive::MembershipRun::Rebuild,
                        &options.cancel,
                    )?;
                }
                Ok(())
            },
        )?;
        if work || interrupted {
            {
                let _gate = self
                    .publication_gate
                    .lock()
                    .map_err(|_| Error::Integrity("publication lock".into()))?;
                self.flush_reader_heads_controlled(&options.cancel)?;
            }
            self.synchronize_search_with_cancel(&|| options.cancel.check().is_err())?;
        }
        Ok(Some(last))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SourceRoot;
    use std::{
        fs,
        sync::{Arc, mpsc},
        time::Duration,
    };

    #[test]
    fn backup_and_move_drain_a_staged_maintenance_publication() {
        let dir = tempfile::tempdir().unwrap();
        let source = SourceRoot { harness: Harness::Pi, root: dir.path().join("pi") };
        fs::create_dir_all(source.root.join("sessions")).unwrap();
        let path = source.root.join("sessions/chat.jsonl");
        let head = b"{\"type\":\"session\",\"id\":\"chat\",\"version\":3}\n";
        fs::write(&path, head).unwrap();
        let archive = Arc::new(Archive::create_unencrypted(&dir.path().join("archive")).unwrap());
        archive.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
        let before = archive.list_sessions(&Default::default()).unwrap().items.remove(0);
        fs::write(&path,[head.as_slice(),b"{\"type\":\"message\",\"id\":\"u\",\"message\":{\"role\":\"user\",\"content\":\"new head\"}}\n"].concat()).unwrap();
        let cancel = vault_store::CancelToken::new();
        let stop = cancel.clone();
        assert!(
            archive
                .backup(
                    std::slice::from_ref(&source),
                    &BackupOptions {
                        cancel,
                        progress: Some(Arc::new(move |p| {
                            if p.phase == "raw_committed" {
                                stop.cancel();
                            }
                        })),
                        ..Default::default()
                    }
                )
                .is_err()
        );
        fs::remove_dir_all(&source.root).unwrap();
        for moving in [false, true] {
            let (staged, signal) = mpsc::sync_channel(0);
            let token = vault_store::CancelToken::new();
            let release = token.clone();
            let options = BackupOptions {
                cancel: token,
                progress: Some(Arc::new(move |p| {
                    if p.phase == "projection_staged" {
                        staged.send(()).unwrap();
                        while release.check().is_ok() {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                    }
                })),
                ..Default::default()
            };
            std::thread::scope(|scope| {
                let work = scope.spawn(|| {
                    let _batch = archive.jobs.maintenance_batch(&options.cancel)?;
                    archive.maintain_head_batch(Harness::Pi, "", &options, false)
                });
                signal.recv_timeout(Duration::from_secs(10)).unwrap();
                if moving {
                    drop(archive.pause_jobs());
                } else {
                    drop(archive.reserve_backup(Default::default()).unwrap());
                }
                assert!(matches!(work.join().unwrap(), Err(Error::Cancelled)));
                assert_eq!(archive.session(&before.id).unwrap().revision_id, before.revision_id);
            });
        }
        let pause = archive.pause_jobs();
        std::thread::scope(|scope| {
            let (done, reply) = mpsc::channel();
            let reader = &archive;
            scope.spawn(move || done.send(reader.maintain_retained_heads()).unwrap());
            assert!(matches!(
                reply.recv_timeout(Duration::from_millis(100)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ));
            drop(pause);
            reply.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        });
        assert_ne!(archive.session(&before.id).unwrap().revision_id, before.revision_id);
    }

    #[test]
    fn an_unpublishable_head_keeps_membership_and_is_only_tried_once() {
        use std::sync::atomic::Ordering;
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("archive");
        let source = SourceRoot { harness: Harness::Pi, root: temp.path().join("pi") };
        let file = source.root.join("sessions/chat.jsonl");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let header = b"{\"type\":\"session\",\"id\":\"chat\",\"version\":3}\n";
        fs::write(&file, header).unwrap();
        let archive = Archive::create_unencrypted(&folder).unwrap();
        archive.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
        let initial = archive.list_sessions(&Default::default()).unwrap().items.remove(0);
        fs::write(&file, b"{").unwrap();
        archive.backup(&[source], &Default::default()).unwrap();
        archive.retire_source_view(&initial.source_id, false).unwrap();
        archive.maintain_retained_heads().unwrap();
        drop(archive);
        let archive = Archive::open(&folder, b"").unwrap();
        let before = archive.jobs.evidence_bytes.load(Ordering::Relaxed);
        archive.maintain_retained_heads().unwrap();
        assert_eq!(archive.jobs.evidence_bytes.load(Ordering::Relaxed), before);
        let retained = archive
            .store
            .read(Db::AgentHistoryEvidence, move |s| {
                s.query_one(
                    "SELECT revision_id FROM ah_source_conversations WHERE source_id=?1",
                    [initial.source_id],
                    |r| Ok(r.get::<i64>(0)?),
                )
            })
            .unwrap();
        assert_eq!(retained, initial.revision_id);
    }
}
