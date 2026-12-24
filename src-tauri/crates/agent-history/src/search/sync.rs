//! Responsibilities: replay canonical publication into bounded index batches.
//! Not responsible for: publishing source revisions, background scheduling or user queries.
//! A commit acknowledges only a checked canonical generation; interruption leaves the
//! prior commit or an explicitly incomplete new index, never a false current watermark.

use super::queue::{Queue, Queued};
use super::{SearchSyncReport, index, schema};
use crate::{Archive, Error, Result};
use tantivy::{IndexWriter, Term};
use vault_crypto::EncryptedDirectory;
use vault_store::{Db, params};

const WRITER_MEMORY_BYTES: usize = 32 * 1024 * 1024;

impl Archive {
    /// Explicitly brings searchable events to the current canonical generation.
    /// Missing or incompatible metadata starts a rebuild. Use `rebuild_search`
    /// to repair segment corruption whose commit metadata still appears current.
    pub fn synchronize_search(&self) -> Result<SearchSyncReport> {
        self.synchronize_search_with_cancel(&|| false)
    }

    /// Recreates the derived index explicitly, including damaged segment files
    /// that cannot be detected by a cheap commit-watermark check.
    pub fn rebuild_search(&self) -> Result<SearchSyncReport> {
        self.synchronize_search_inner(true, &|| false, None)
    }

    /// Cancellation before the final commit leaves the last complete searcher in service.
    pub fn synchronize_search_with_cancel(
        &self,
        cancel: &dyn Fn() -> bool,
    ) -> Result<SearchSyncReport> {
        self.synchronize_search_inner(false, cancel, None)
    }

    pub(crate) fn index_backup(
        &self,
        cancel: &dyn Fn() -> bool,
        progress: &dyn Fn(u64),
    ) -> Result<SearchSyncReport> {
        self.synchronize_search_inner(false, cancel, Some(progress))
    }

    fn synchronize_search_inner(
        &self,
        force_rebuild: bool,
        cancel: &dyn Fn() -> bool,
        progress: Option<&dyn Fn(u64)>,
    ) -> Result<SearchSyncReport> {
        let _job = self.jobs.enter(None)?;
        let cancel = &|| cancel() || self.jobs.stopping();
        let _guard = self
            .search_gate
            .lock()
            .map_err(|_| Error::Integrity("search synchronization owner was interrupted".into()))?;
        if cancel() {
            return Err(Error::Cancelled);
        }
        let _pin = self.jobs.pin_publication()?;
        let target = self.projection_generation()?;
        let (opened, rebuilt) = match index::open(self) {
            Ok(index) => {
                let reset = force_rebuild || index.watermark > target;
                (index, reset)
            }
            Err(Error::IndexBehind) => {
                self.save_search_intent()?;
                (index::recreate(self)?, true)
            }
            Err(err) => return Err(err),
        };
        if !rebuilt && opened.watermark == target && !self.search_cards_dirty()? {
            self.collect_search_selectors()?;
            return Ok(SearchSyncReport { indexed_events: 0, watermark: target, rebuilt });
        }
        let mut writer: IndexWriter<Queued> = index::checked(
            opened.index.writer_with_num_threads(1, WRITER_MEMORY_BYTES),
            &opened.directory,
        )?;
        if rebuilt {
            index::checked(writer.delete_all_documents(), &opened.directory)?;
        }
        let result = self
            .index_changes(&opened, &mut writer, target, rebuilt, cancel, progress)
            .and_then(|(count, watermark)| {
                if cancel() {
                    return Err(Error::Cancelled);
                }
                if self.projection_generation()? != target {
                    return Err(Error::IndexBehind);
                }
                self.index_titles(&opened, &writer, rebuilt, cancel)?;
                let _switch = self.search_switch.lock().unwrap();
                commit(&mut writer, &opened.directory, watermark, self.reader_instance())?;
                self.publish_search_sources(opened.watermark, target, rebuilt)?;
                Ok((count, watermark))
            });
        // Wait for background segment merges before releasing the archive lease.
        let joined = index::checked(writer.wait_merging_threads(), &opened.directory);
        let (indexed_events, watermark) = result?;
        joined?;
        if rebuilt {
            self.clear_search_intent()?;
        }
        self.collect_search_selectors()?;
        Ok(SearchSyncReport { indexed_events, watermark, rebuilt })
    }

    fn index_titles(
        &self,
        opened: &index::Opened,
        writer: &IndexWriter<Queued>,
        all: bool,
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        let queue = std::sync::Arc::new(Queue::default());
        let mut after = String::new();
        loop {
            if cancel() {
                return Err(Error::Cancelled);
            }
            let rows = self.store.read(Db::AgentHistoryReadModel, move |s| {
                let sql = if all { "SELECT id,title FROM ah_chat_summary WHERE live=1 AND id>?1 ORDER BY id LIMIT 256" } else { "SELECT d.id,s.title FROM ah_search_dirty d LEFT JOIN ah_chat_summary s ON s.id=d.id AND s.live=1 WHERE d.id>?1 ORDER BY d.id LIMIT 256" };
                s.query(sql, [after], |r| Ok((r.get::<String>(0)?, r.get::<Option<String>>(1)?)))
            })?;
            let Some((last, _)) = rows.last() else { return Ok(()) };
            after = last.clone();
            for (id, title) in rows {
                if !all {
                    writer.delete_term(Term::from_field_text(opened.fields.card_id, &id));
                }
                if let Some(title) = title {
                    let bytes = id.len() + title.len();
                    let mut doc = tantivy::TantivyDocument::default();
                    doc.add_text(opened.fields.card_id, id);
                    doc.add_text(opened.fields.title, title);
                    index::checked(writer.add_document(queue.wrap(doc, bytes)), &opened.directory)?;
                }
            }
        }
    }
    fn index_changes(
        &self,
        opened: &index::Opened,
        writer: &mut IndexWriter<Queued>,
        target: i64,
        rebuilt: bool,
        cancel: &dyn Fn() -> bool,
        progress: Option<&dyn Fn(u64)>,
    ) -> Result<(u64, i64)> {
        let mut acknowledged = target;
        let mut last_session = String::new();
        let mut count = 0;
        let mut indexed_bytes = 0;
        let mut last_report = std::time::Instant::now();
        let queue = std::sync::Arc::new(Queue::default());
        loop {
            if cancel() {
                return Err(Error::Cancelled);
            }
            let after = last_session.clone();
            let watermark = opened.watermark;
            let sessions =
                self.store.read(Db::AgentHistoryReadModel, move |database| {
                    let names: Vec<String> = if rebuilt {
                        database.query(
                            "SELECT id FROM ah_sessions WHERE id > ?1 ORDER BY id LIMIT 64",
                            [after],
                            |row| Ok(row.get(0)?),
                        )
                    } else {
                        database.query(
                            "SELECT DISTINCT session_id FROM ah_outbox WHERE seq>?1 AND seq<=?2 AND session_id>?3 ORDER BY session_id LIMIT 64",
                            params![watermark, target, after],
                            |row| Ok(row.get(0)?),
                        )
                     }?;
                    let mut remaining = crate::capture::WRITE_BYTES;
                    let mut group = Vec::new();
                    let start = std::time::Instant::now();
                    for name in names {
                        let source = index_source(database,&name)?;
                        let spans = match &source {
                            Some(s) if !s.version.is_empty() =>
                                Some(crate::read_model::publication::authored::index_spans(database,&s.version,&mut remaining)?),
                            _ => None,
                        };
                        group.push((name,source,spans));
                        if remaining < 256 << 10 || start.elapsed().as_millis() >= 80 { break; }
                    }
                    Ok(group)
                })?;
            if sessions.is_empty() {
                break;
            }
            for (session, source, spans) in sessions {
                if !rebuilt {
                    writer.delete_term(Term::from_field_text(
                        opened.fields.session_id,
                        &schema::exact_term(&session),
                    ));
                }
                let Some(source) = source else {
                    // A tombstone still deletes the prior indexed conversation.
                    last_session = session;
                    continue;
                };
                if source.version.is_empty() {
                    // A deferred reader has no spans yet. Keep these outbox entries
                    // replayable even if repair finishes while this index commits.
                    acknowledged = if rebuilt { 0 } else { watermark };
                    last_session = session;
                    continue;
                }
                let mut index_event = |event: schema::EventDocument| {
                    if cancel() {
                        return Err(Error::Cancelled);
                    }
                    let bytes = event.byte_len()
                        + source.session_id.len()
                        + source.harness.len()
                        + source.project.len();
                    index::checked(
                        writer.add_document(
                            queue.wrap(opened.fields.document(&source, event), bytes),
                        ),
                        &opened.directory,
                    )?;
                    count += 1;
                    indexed_bytes += bytes as u64;
                    if let Some(report) = progress
                        && last_report.elapsed() >= std::time::Duration::from_millis(150)
                    {
                        report(indexed_bytes);
                        last_report = std::time::Instant::now();
                    }
                    Ok(())
                };
                let spans = spans.expect("versioned search source");
                super::spans::records(
                    |emit| spans.visit(self, &source.version, cancel, emit),
                    &mut index_event,
                )?;
                last_session = session;
            }
            if self.projection_generation()? != target {
                return Err(Error::IndexBehind);
            }
        }
        Ok((count, acknowledged))
    }

    #[cfg(test)]
    pub(super) fn index_source(&self, session: &str) -> Result<Option<schema::EventSource>> {
        let session = session.to_owned();
        Ok(self.store.read(Db::AgentHistoryReadModel, move |tx| index_source(tx, &session))?)
    }
}

fn index_source(
    database: &vault_store::Session<'_>,
    session: &str,
) -> vault_store::Result<Option<schema::EventSource>> {
    let rows =
            database.query(
                "SELECT s.id,s.projection_id,s.harness,coalesce(s.project_path,''),CAST(v.format_version AS INTEGER),
                    (SELECT publication FROM ah_chat_summary c WHERE c.id=s.conversation_id AND c.live=1),coalesce(v.token,'')
                    FROM ah_sessions s LEFT JOIN ah_reader_version v ON v.attempt=s.projection_id AND v.state='published'
                    WHERE s.id=?1 AND (s.current_only=0 OR s.conversation_current=1) LIMIT 1",
                [session],
                |row| {
                    Ok(schema::EventSource {
                        version:row.get(6)?,end:None,
                        session_id: row.get(0)?,
                        projection_id: row.get(1)?,
                        harness: row.get(2)?,
                        project: row.get(3)?,
                        format: row.get(4)?,
                        publication: row.get(5)?,
                    })
                },
            )
    ?;
    Ok(rows.into_iter().next())
}

fn commit(
    writer: &mut IndexWriter<Queued>,
    directory: &Option<EncryptedDirectory>,
    watermark: i64,
    instance: &str,
) -> Result<()> {
    let payload = serde_json::to_string(&index::Commit {
        reader_instance: instance.to_owned(),
        version: schema::VERSION,
        watermark,
    })?;
    let mut prepared = index::checked(writer.prepare_commit(), directory)?;
    prepared.set_payload(&payload);
    index::checked(prepared.commit(), directory)?;
    Ok(())
}

#[cfg(test)]
mod tests;
