//! Classify current native heads once per root. The producer lease keeps the two
//! roles stable between these reads. A source touched through a reference loses
//! its planned shortcut before its ordered turn.
use super::{BackupOptions, files, projection};
use crate::{Archive, Artifact, ArtifactKind, Harness, Result, SourceRoot, adapters::adapter};
use std::collections::{HashMap, HashSet};
use vault_store::{Db, Priority, params};

struct Head {
    revision: i64,
    bytes: u64,
    kind: String,
    digest: String,
    facts: Option<String>,
}

pub(super) struct RootFiles {
    ready: HashMap<String, Head>,
    observed: Vec<(String, i64, Option<String>)>,
    counted: usize,
}

impl RootFiles {
    pub fn load(archive: &Archive, root: &SourceRoot, options: &BackupOptions) -> Result<Self> {
        let tool = root.harness.as_str();
        let path = root.root.to_string_lossy().into_owned();
        let parser = projection::parser_version(
            root.harness,
            options.max_record_bytes as u64,
            options.max_decoded_bytes,
            None,
        );
        let version = parser.clone();
        let directory = path.clone();
        let lineage_needs_capture = adapter(root.harness).lineage_is_path();
        let candidates = archive.store.read(Db::AgentHistoryEvidence, move |s| {
            s.query(
                "SELECT src.id,src.kind,r.id,f.facts,m.conversation_id,r.byte_len,r.digest
                FROM ah_sources src LEFT JOIN ah_file_facts f ON f.source_id=src.id
                    AND f.revision_id=src.latest_revision_id
                JOIN ah_revisions r ON r.id=src.latest_revision_id AND r.source_id=src.id
                LEFT JOIN ah_source_conversations m ON m.source_id=src.id
                LEFT JOIN ah_parse_reports p ON p.revision_id=r.id AND p.parser_version=?3
                WHERE src.root=?1 AND src.harness=?2 AND src.missing_since IS NULL
                    AND r.capture_format='native' AND r.state='complete' AND r.bytes_retained=1
                    AND ((src.kind<>'transcript' AND m.source_id IS NULL)
                      OR (src.kind='transcript' AND m.revision_id=r.id
                      AND json_extract(p.report_json,'$.complete')=1
                      AND NOT EXISTS(SELECT 1 FROM json_each(p.report_json,'$.references') ref
                          WHERE ?4 OR json_extract(ref.value,'$.kind') IS NOT 'lineage')
                      AND json_array_length(p.report_json,'$.diagnostics')=0))",
                params![directory, tool, version, i64::from(lineage_needs_capture)],
                |r| {
                    Ok((
                        r.get::<String>(0)?,
                        r.get::<String>(1)?,
                        r.get::<i64>(2)?,
                        r.get::<Option<String>>(3)?,
                        r.get::<Option<String>>(4)?,
                        r.get::<i64>(5)? as u64,
                        r.get::<String>(6)?,
                    ))
                },
            )
        })?;
        let mut ready = HashMap::new();
        if !candidates.is_empty() {
            let published = archive.store.read(Db::AgentHistoryReadModel, move |s| {
                s.query("SELECT s.id,s.revision_id,s.conversation_id FROM ah_sessions s
                    JOIN ah_coverage c ON c.source_id=s.id AND c.complete=1
                    WHERE s.source_root=?1 AND s.harness=?2 AND s.parser_version=?3
                        AND s.raw_head_current=1 AND s.complete=1
                        AND EXISTS(SELECT 1 FROM ah_reader_version v WHERE v.attempt=s.projection_id
                            AND v.source=s.id AND v.revision=s.revision_id
                            AND v.codec=?4 AND v.renderer=?5 AND v.state='published')
                        AND NOT EXISTS(SELECT 1 FROM ah_projection_work w WHERE w.session_id=s.id)
                        AND NOT EXISTS(SELECT 1 FROM ah_reader_dirty d WHERE d.conversation=s.conversation_id)",
                    params![path,tool,parser,crate::read_model::publication::CODEC,crate::read_model::publication::RENDERER],|r|Ok((r.get::<String>(0)?,r.get::<i64>(1)?,r.get::<String>(2)?)))
            })?.into_iter().collect::<HashSet<_>>();
            for (id, kind, revision, facts, conversation, bytes, digest) in candidates {
                if kind != "transcript"
                    || conversation.is_some_and(|c| published.contains(&(id.clone(), revision, c)))
                {
                    ready.insert(id, Head { kind, facts, bytes, revision, digest });
                }
            }
        }
        Ok(Self { ready, counted: 0, observed: Vec::new() })
    }

    pub fn invalidate(&mut self, id: &str) {
        self.ready.remove(id);
    }

    pub fn matches(
        &mut self,
        archive: &Archive,
        run: i64,
        id: &str,
        root: &SourceRoot,
        file: &Artifact,
        options: &BackupOptions,
        prepared: &mut Option<super::preparation::PreparedFile>,
    ) -> Result<bool> {
        // Audit role and catalogue supplements depend on other files in this run.
        if root.harness == Harness::Antigravity
            || file.relative_path.ends_with("/audit.jsonl")
            || !file.current
            || file.kind == ArtifactKind::Sqlite
            || adapter(root.harness).sqlite_transcript(&file.relative_path).is_some()
        {
            return Ok(false);
        }
        let Some(head) = self.ready.remove(id) else { return Ok(false) };
        if head.kind != crate::archive::source_kind(file.kind)
            || archive.run_files.lock().expect("run files").file(run, id).visited
        {
            return Ok(false);
        }
        let directory = options.directory(&root.root)?;
        if !head
            .facts
            .as_ref()
            .is_some_and(|facts| files::matches_facts(&file.path, &root.root, directory, facts))
        {
            let inspected =
                archive.source_files.inspect_bound(&file.path, &root.root, directory, &|| {
                    options.cancel.check().is_err()
                });
            let Ok(snapshot) = inspected else {
                super::check_cancel(options)?;
                return Ok(false);
            };
            if snapshot.byte_len != head.bytes || snapshot.digest != head.digest {
                *prepared = Some(super::preparation::PreparedFile {
                    snapshot,
                    payloads: None,
                    parsed: None,
                });
                return Ok(false);
            }
            if snapshot.facts != head.facts {
                self.observed.push((id.to_owned(), head.revision, snapshot.facts));
            }
        }
        let mut receipts = archive.run_files.lock().expect("run files");
        let receipt = receipts.file(run, id);
        receipt.visited = true;
        receipt.seen = true;
        receipt.saved = Some((head.bytes as i64, false));
        receipt.classified = true;
        receipts.sighting(
            root.harness.as_str(),
            &root.root.to_string_lossy(),
            id,
            chrono::Utc::now().timestamp_millis(),
        );
        drop(receipts);
        self.counted += 1;
        if self.counted >= 128 {
            self.flush(archive, root, run)?;
        }
        Ok(true)
    }

    pub fn flush(&mut self, archive: &Archive, root: &SourceRoot, run: i64) -> Result<()> {
        let quantity = std::mem::take(&mut self.counted) as i64;
        if quantity == 0 {
            return Ok(());
        }
        let observed = std::mem::take(&mut self.observed);
        let path = root.root.to_string_lossy().into_owned();
        let tool = root.harness.as_str();
        archive.store.write(Db::AgentHistoryEvidence, Priority::Batch, move |tx| {
            for (id, revision, facts) in observed {
                let head = tx.query_one(
                    "SELECT latest_revision_id FROM ah_sources WHERE id=?1",
                    [id.as_str()],
                    |r| Ok(r.get::<Option<i64>>(0)?),
                )?;
                if head == Some(revision) {
                    crate::archive::remember_facts(tx, &id, revision, facts.as_deref())?;
                }
            }
            for metric in ["filesVisited", "filesUnchanged"] {
                tx.execute(
                    "INSERT INTO ah_run_totals(run_id,harness,root,metric,quantity)
                    VALUES(?1,?2,?3,?4,?5) ON CONFLICT(run_id,harness,root,metric)
                    DO UPDATE SET quantity=quantity+excluded.quantity",
                    params![run, tool, path.as_str(), metric, quantity],
                )?;
            }
            Ok(())
        })?;
        Ok(())
    }
}
