//! Classify current native heads once per root. The producer lease keeps the two
//! roles stable between these reads. A source touched through a reference loses
//! its planned shortcut before its ordered turn.
use super::{BackupOptions, files, projection};
use crate::{Archive, Artifact, ArtifactKind, Harness, Result, SourceRoot, adapters::adapter};
use std::collections::{HashMap, HashSet};
use vault_store::{Db, Priority, params};

struct Head {
    notes: Vec<crate::Diagnostic>,
    revision: i64,
    bytes: u64,
    kind: String,
    digest: String,
    facts: Option<String>,
}

pub(super) struct RootFiles<'a> {
    root_id: String,
    discovery: Option<&'a super::Discovery<'static>>,
    ready: HashMap<String, Head>,
    observed: Vec<(String, i64, Option<String>)>,
    counted: usize,
    notes: Vec<(String, i64, u64, String, Vec<crate::Diagnostic>)>,
    pub last_notes: Vec<crate::Diagnostic>,
    pub note_counts: (u64, u64),
}

impl<'a> RootFiles<'a> {
    pub fn load(
        archive: &Archive,
        root: &SourceRoot,
        root_id: &str,
        options: &BackupOptions,
        discovery: Option<&'a super::Discovery<'static>>,
    ) -> Result<Self> {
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
            let [limit, unknown, invalid] = crate::Diagnostic::BATCH_CODES;
            s.query(
                &format!("SELECT src.id,src.kind,r.id,f.facts,m.conversation_id,r.byte_len,r.digest,coalesce(json_extract(p.report_json,'$.diagnostics'),'[]'),coalesce(json_extract(p.report_json,'$.complete'),0)
                FROM ah_sources src LEFT JOIN ah_file_facts f ON f.source_id=src.id
                    AND f.revision_id=src.latest_revision_id
                JOIN ah_revisions r ON r.id=src.latest_revision_id AND r.source_id=src.id
                LEFT JOIN ah_source_conversations m ON m.source_id=src.id
                LEFT JOIN ah_parse_reports p ON p.revision_id=r.id AND p.parser_version=?3
                WHERE src.root=?1 AND src.harness=?2 AND src.missing_since IS NULL
                    AND r.capture_format='native' AND r.state='complete' AND r.bytes_retained=1
                    AND ((src.kind<>'transcript' AND m.source_id IS NULL)
                      OR (src.kind='transcript' AND m.revision_id=r.id
                      AND {interpreted}
                      AND NOT EXISTS(SELECT 1 FROM json_each(p.report_json,'$.references') ref
                          WHERE ?4 OR json_extract(ref.value,'$.kind') IS NOT 'lineage')
                      AND NOT EXISTS(SELECT 1 FROM json_each(p.report_json,'$.diagnostics') d
                          WHERE coalesce(json_extract(d.value,'$.code'),'') NOT IN (?5,?6,?7))))", interpreted=super::projection::INTERPRETED_REPORT),
                params![directory, tool, version, i64::from(lineage_needs_capture),limit,unknown,invalid],
                |r| {
                    Ok((
                        r.get::<String>(0)?,
                        r.get::<String>(1)?,
                        r.get::<i64>(2)?,
                        r.get::<Option<String>>(3)?,
                        r.get::<Option<String>>(4)?,
                        r.get::<i64>(5)? as u64,
                        r.get::<String>(6)?,
                        r.get::<String>(7)?,r.get::<i64>(8)?!=0,
                    ))
                },
            )
        })?;
        let mut ready = HashMap::new();
        if !candidates.is_empty() {
            let published = archive.store.read(Db::AgentHistoryReadModel, move |s| {
                s.query("SELECT s.id,s.revision_id,s.conversation_id,s.complete FROM ah_sessions s
                    WHERE s.source_root=?1 AND s.harness=?2 AND s.parser_version=?3
                        AND s.raw_head_current=1 AND s.complete=(SELECT complete FROM ah_coverage WHERE source_id=s.id)
                        AND EXISTS(SELECT 1 FROM ah_reader_version v WHERE v.attempt=s.projection_id
                            AND v.source=s.id AND v.revision=s.revision_id
                            AND v.codec=?4 AND v.renderer=?5 AND v.state='published')
                        AND NOT EXISTS(SELECT 1 FROM ah_projection_work w WHERE w.session_id=s.id)
                        AND NOT EXISTS(SELECT 1 FROM ah_reader_dirty d WHERE d.conversation=s.conversation_id)",
                    params![path,tool,parser,crate::read_model::publication::CODEC,crate::read_model::publication::RENDERER],|r|Ok((r.get::<String>(0)?,r.get::<i64>(1)?,r.get::<String>(2)?,r.get::<i64>(3)?!=0)))
            })?.into_iter().collect::<HashSet<_>>();
            // A stop between E and R can leave an ancillary head without its
            // coverage switch or sibling refresh. Let that file finish normally.
            let ancillary: Vec<_> =
                candidates.iter().filter(|c| c.1 != "transcript").map(|c| &c.0).collect();
            let mut covered = HashSet::new();
            for page in ancillary.chunks(1024) {
                let ids = serde_json::to_string(page)?;
                covered.extend(archive.store.read(Db::AgentHistoryReadModel,move |s|
                    s.query("SELECT j.value FROM json_each(?1) j WHERE (SELECT complete=1 AND affects_conversations=0 FROM ah_coverage WHERE source_id=CAST(j.value AS TEXT))=1",[ids],|r|Ok(r.get::<String>(0)?)))?);
            }
            for (id, kind, revision, facts, conversation, bytes, digest, notes, complete) in
                candidates
            {
                if covered.contains(&id)
                    || conversation
                        .is_some_and(|c| published.contains(&(id.clone(), revision, c, complete)))
                {
                    ready.insert(
                        id,
                        Head {
                            kind,
                            facts,
                            bytes,
                            revision,
                            digest,
                            notes: serde_json::from_str(&notes)?,
                        },
                    );
                }
            }
        }
        Ok(Self {
            root_id: root_id.to_owned(),
            discovery,
            ready,
            counted: 0,
            observed: Vec::new(),
            notes: vec![],
            last_notes: vec![],
            note_counts: (0, 0),
        })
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
        prepared: &mut Option<super::preparation::Prepared>,
    ) -> Result<Option<u64>> {
        // Audit role and catalogue supplements depend on other files in this run.
        if root.harness == Harness::Antigravity
            || file.relative_path.ends_with("/audit.jsonl")
            || !file.current
            || file.kind == ArtifactKind::Sqlite
            || adapter(root.harness).sqlite_transcript(&file.relative_path).is_some()
        {
            return Ok(None);
        }
        let Some(head) = self.ready.remove(id) else { return Ok(None) };
        if head.kind != crate::archive::source_kind(file.kind)
            || archive.run_files.lock().expect("run files").file(run, id).visited
        {
            return Ok(None);
        }
        let directory = options.directory(&root.root)?;
        if !head.facts.as_ref().is_some_and(|facts| {
            self.discovery
                .and_then(|d| d.matches_pinned_facts(&file.path, facts))
                .unwrap_or_else(|| files::matches_facts(&file.path, &root.root, directory, facts))
        }) {
            let prior = prepared.take();
            let native = if let Some(super::preparation::Prepared::Native(native)) = prior {
                *native
            } else {
                let inspected =
                    archive.source_files.inspect_bound(&file.path, &root.root, directory, &|| {
                        options.cancel.check().is_err()
                    });
                let Ok(snapshot) = inspected else {
                    super::check_cancel(options)?;
                    return Ok(None);
                };
                super::preparation::PreparedFile {
                    launch_call: None,
                    prefix: None,
                    snapshot,
                    payloads: None,
                    parsed: None,
                }
            };
            let snapshot = &native.snapshot;
            if native.payloads.is_some()
                || snapshot.byte_len != head.bytes
                || snapshot.digest != head.digest
            {
                *prepared = Some(super::preparation::Prepared::Native(Box::new(native)));
                return Ok(None);
            }
            if snapshot.facts != head.facts {
                self.observed.push((id.to_owned(), head.revision, snapshot.facts.clone()));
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
        if !head.notes.is_empty() {
            self.notes.push((
                id.to_owned(),
                head.revision,
                head.bytes,
                file.relative_path.clone(),
                head.notes.clone(),
            ));
            self.last_notes = head.notes;
        }
        self.counted += 1;
        if self.counted >= 128 {
            self.flush(archive, root, run)?;
        }
        Ok(Some(head.bytes))
    }

    pub fn flush(&mut self, archive: &Archive, root: &SourceRoot, run: i64) -> Result<()> {
        let quantity = std::mem::take(&mut self.counted) as i64;
        if quantity == 0 {
            return Ok(());
        }
        let observed = std::mem::take(&mut self.observed);
        let path = root.root.to_string_lossy().into_owned();
        let tool = root.harness.as_str();
        let notes = std::mem::take(&mut self.notes);
        let root_id = self.root_id.clone();
        let harness = root.harness;
        let (seen, fresh) =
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
                let quantity = quantity - notes.len() as i64;
                for metric in ["filesVisited", "filesUnchanged"] {
                    if quantity == 0 {
                        break;
                    }
                    tx.execute(
                        "INSERT INTO ah_run_totals(run_id,harness,root,metric,quantity)
                    VALUES(?1,?2,?3,?4,?5) ON CONFLICT(run_id,harness,root,metric)
                    DO UPDATE SET quantity=quantity+excluded.quantity",
                        params![run, tool, path.as_str(), metric, quantity],
                    )?;
                }
                let mut counts = (0, 0);
                for (source, revision, bytes, file, notes) in notes {
                    crate::archive::classified_unchanged(tx, run, &source, revision, bytes)?;
                    let (seen, fresh) = crate::archive::record_notes(
                        tx,
                        run,
                        &root_id,
                        harness,
                        Some(&file),
                        notes,
                    )?;
                    counts.0 += seen;
                    counts.1 += fresh;
                }
                Ok(counts)
            })?;
        self.note_counts.0 += seen;
        self.note_counts.1 += fresh;
        Ok(())
    }
}
