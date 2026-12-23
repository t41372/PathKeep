//! Passage text comes from authored spans. Physical projection, ordinal and
//! record-local chunk identify the same text during indexing and retrieval.
use super::tool::TOOL;
use crate::{
    Archive, Error, Result,
    adapters::interpretation::AuthoredClass,
    query::parents::hidden_query,
    read_model::{
        JobControl, PartKind,
        publication::authored::{FindAddress, Span, assigned_input},
    },
    search::Role,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use vault_store::{Db, OptionalRow, params};
const DB: Db = Db::AgentHistoryReadModel;
/// Chunk length and offsets are measured in Unicode scalars.
pub const PASSAGE_CHARS: usize = 1024;

/// The immutable physical address stored beside a vector index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecordAddress {
    pub projection: i64,
    pub ordinal: u64,
}
/// Keyset cursor into the current projections and their sparse span pages: every version
/// semantic search covers (`default`), or chosen ones (`versions`).
#[derive(Default)]
pub struct EmbeddingCursor {
    projection: i64,
    rank: u64,
    /// The chosen versions still to read, ascending; `None` reads every covered version.
    chosen: Option<VecDeque<i64>>,
    /// Versions read to their end since the caller last took them, with or without passages.
    read: Vec<i64>,
}
impl EmbeddingCursor {
    /// Reads only these versions, by projection. One that is no longer published, or no
    /// longer covered by semantic search, is passed over: `take_read` leaves it out.
    pub fn versions(mut projections: Vec<i64>) -> Self {
        projections.sort_unstable();
        projections.dedup();
        Self { chosen: Some(projections.into()), ..Default::default() }
    }
    /// The versions read to their end since the last call. A semantic index records them as
    /// covered even when they had no passages, and only them: a version passed over was
    /// replaced or put in the trash while it waited, and is read again if it comes back.
    pub fn take_read(&mut self) -> Vec<i64> {
        std::mem::take(&mut self.read)
    }
}
/// A conversation version semantic search covers now.
pub struct EmbeddingVersion {
    pub projection: i64,
    pub conversation_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Passage {
    pub conversation_id: String,
    pub source_id: String,
    pub ordinal: u64,
    pub role: Role,
    pub text: String,
}
pub struct EmbeddingRow {
    pub record: RecordAddress,
    pub chunks: Vec<Chunk>,
}
pub struct Chunk {
    pub role: Option<Role>,
    pub part: usize,
    pub start: usize,
    pub text: String,
}

fn split(role: Option<Role>, part: usize, text: &str, out: &mut Vec<Chunk>) {
    let mut chars = text.chars().peekable();
    let mut start = 0;
    while chars.peek().is_some() {
        out.push(Chunk { role, part, start, text: chars.by_ref().take(PASSAGE_CHARS).collect() });
        start += PASSAGE_CHARS;
    }
}
fn authored(span: Span, out: &mut Vec<Chunk>) -> Result<()> {
    let role = match span.class {
        AuthoredClass::User => Role::User,
        AuthoredClass::Agent => Role::Agent,
        AuthoredClass::Thinking => Role::Thinking,
        _ => return Err(Error::ReaderRebuildRequired),
    };
    split(Some(role), span.position, &span.text, out);
    Ok(())
}
impl Archive {
    pub fn ensure_ai_visible(&self, id: &str) -> Result<()> {
        self.ensure_state_visible()?;
        let id = id.to_owned();
        let exists = self.store.read(DB, move |s| {
            s.query_one(&format!("SELECT EXISTS(SELECT 1 FROM ah_sessions WHERE conversation_id=?1 AND conversation_current=1 AND conversation_id NOT IN ({}))", hidden_query()), [id], |r| Ok(r.get::<i64>(0)? != 0))
        })?;
        if exists { Ok(()) } else { Err(Error::ConversationNotFound) }
    }

    /// Resume at the first unconsumed span, finishing a record across page boundaries.
    /// The published versions semantic search covers, ascending by projection: the current
    /// session where a conversation counts only that one, and none in the trash.
    pub fn embedding_versions(&self) -> Result<Vec<EmbeddingVersion>> {
        Ok(self.store.read(DB, |s| {
            let sql = format!(
                "SELECT v.attempt,m.conversation_id
                    FROM ah_reader_version v JOIN ah_sessions m ON m.projection_id=v.attempt AND m.id=v.source
                    WHERE v.state='published' AND v.span_count>0
                      AND (m.current_only=0 OR m.conversation_current=1)
                      AND m.conversation_id NOT IN ({})
                    ORDER BY v.attempt",
                hidden_query()
            );
            let mut out = Vec::new();
            s.for_each(&sql, (), |r| {
                out.push(EmbeddingVersion {
                    projection: r.get::<i64>(0)?,
                    conversation_id: r.get::<String>(1)?,
                });
                Ok(())
            })?;
            Ok(out)
        })?)
    }

    pub fn embedding_rows(&self, cursor: &mut EmbeddingCursor) -> Result<Vec<EmbeddingRow>> {
        let _pin = self.jobs.pin_publication()?;
        loop {
            let (p, rank) = (cursor.projection, cursor.rank);
            let wanted = match &cursor.chosen {
                None => None,
                Some(chosen) => match chosen.front() {
                    Some(&front) => Some(front),
                    None => return Ok(vec![]),
                },
            };
            let next = self.store.read(DB, move |s| {
                let covered = format!(
                    "(m.current_only=0 OR m.conversation_current=1)
                      AND m.conversation_id NOT IN ({})",
                    hidden_query()
                );
                let map = |r: &vault_store::Row| {
                    Ok((r.get::<i64>(0)?, r.get::<String>(1)?, r.get::<i64>(2)? as u64))
                };
                let row = match wanted {
                    Some(projection) => s.query_one(&format!("SELECT v.attempt,v.token,v.span_count
                        FROM ah_reader_version v JOIN ah_sessions m ON m.projection_id=v.attempt AND m.id=v.source
                        WHERE v.state='published' AND v.span_count>0 AND v.attempt=?1 AND {covered}"),
                        params![projection], map),
                    None => s.query_one(&format!("SELECT v.attempt,v.token,v.span_count
                        FROM ah_reader_version v JOIN ah_sessions m ON m.projection_id=v.attempt AND m.id=v.source
                        WHERE v.state='published' AND v.span_count>0 AND v.attempt>=?1
                          AND (v.attempt>?1 OR v.span_count>?2) AND {covered}
                        ORDER BY v.attempt LIMIT 1"),
                        params![p, rank as i64], map),
                }
                .optional()?;
                let Some((projection, owner, count)) = row else { return Ok(None) };
                crate::read_model::publication::verify_version(s, &owner)?;
                let assigned = assigned_input(s, &owner)?;
                Ok(Some((projection, owner, count, assigned)))
            })?;
            let Some((projection, owner, count, assigned)) = next else {
                match cursor.chosen.as_mut() {
                    // Replaced or put in the trash since it was chosen.
                    Some(chosen) => {
                        chosen.pop_front();
                        continue;
                    }
                    None => return Ok(vec![]),
                }
            };
            let mut rank = if projection == p { rank } else { 0 };
            let mut rows = Vec::<EmbeddingRow>::new();
            let mut bytes = 0;
            let job = JobControl::default();
            'pages: while rank < count {
                for mut span in self.span_batch(&owner, rank, &job)? {
                    // A subagent's assignment is not embedded, the same as everywhere else
                    // authored text is read.
                    if assigned && span.class == AuthoredClass::User {
                        rank += 1;
                        continue;
                    }
                    if rows.last().is_none_or(|r| r.record.ordinal != span.ordinal) {
                        if rows.len() >= 512 || bytes >= 1024 * 1024 {
                            break 'pages;
                        }
                        rows.push(EmbeddingRow {
                            record: RecordAddress { projection, ordinal: span.ordinal },
                            chunks: vec![],
                        });
                    }
                    self.complete_span(&owner, &mut span, &job)?;
                    bytes += span.text.len();
                    rank += 1;
                    authored(span, &mut rows.last_mut().unwrap().chunks)?;
                }
            }
            cursor.projection = projection;
            cursor.rank = rank;
            if rank >= count {
                cursor.read.push(projection);
                if let Some(chosen) = cursor.chosen.as_mut() {
                    chosen.pop_front();
                }
            }
            // An empty page means the end, so a version whose spans were all left out goes
            // on to the next one.
            if !rows.is_empty() {
                return Ok(rows);
            }
        }
    }
    fn authored_chunks(&self, version: &str, ordinal: u64) -> Result<Vec<Chunk>> {
        let mut parts = vec![];
        self.visit_authored_spans(
            version,
            Some(&[i64::try_from(ordinal).map_err(|_| Error::InvalidInput("ordinal".into()))?]),
            &Default::default(),
            |s| authored(s, &mut parts),
        )?;
        Ok(parts)
    }
    pub fn ai_passage(&self, id: RecordAddress, chunk: u32) -> Result<Option<Passage>> {
        let _pin = self.jobs.pin_publication()?;
        let row = self.store.read(DB, move |s| {
            s.query_one(&format!("SELECT m.conversation_id,m.id,v.token FROM ah_sessions m JOIN ah_reader_version v ON v.attempt=m.projection_id AND v.source=m.id AND v.state='published'
             WHERE m.projection_id=?1 AND (m.current_only=0 OR m.conversation_current=1) AND m.conversation_id NOT IN ({})", hidden_query()), [id.projection], |r| {
                Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<String>(2)?))
            })
            .optional()
        })?;
        let Some((conversation_id, source_id, version)) = row else { return Ok(None) };
        let result = self.authored_chunks(&version, id.ordinal)?.into_iter().nth(chunk as usize);
        self.ensure_ai_visible(&conversation_id)?;
        Ok(result.map(|p| Passage {
            conversation_id,
            source_id,
            ordinal: id.ordinal,
            role: p.role.unwrap(),
            text: p.text,
        }))
    }

    pub fn semantic_page(
        &self,
        addresses: &[(RecordAddress, u32)],
        q: &crate::search::ScreenQuery,
    ) -> Result<Vec<(usize, Value)>> {
        if addresses.is_empty() {
            return Ok(vec![]);
        }
        let _pin = self.jobs.pin_publication()?;
        let wanted = addresses
            .iter()
            .enumerate()
            .map(|(i, (r, c))| format!("({i},{},{},{c})", r.projection, r.ordinal))
            .collect::<Vec<_>>()
            .join(",");
        let filters = q.filters.clone();
        let partly = super::list::partly_read(self, &filters)?;
        let rows=self.store.read(DB,move|s|{
            let epoch=s.query_one("SELECT CAST(value AS INTEGER) FROM ah_meta WHERE key='search_epoch'",(),|r|Ok(r.get::<i64>(0)?))?;
            let filter=super::list::Filter::search(&filters,epoch,partly).map_err(crate::query::operation)?;
            let sql=format!("WITH RECURSIVE wanted(pos,projection,ordinal,chunk) AS (VALUES {wanted}),
            messages AS (SELECT w.*,m.conversation_id,m.id AS source,v.token FROM wanted w JOIN ah_sessions m ON m.projection_id=w.projection JOIN ah_reader_version v ON v.attempt=m.projection_id AND v.source=m.id AND v.state='published' WHERE (m.current_only=0 OR m.conversation_current=1) AND m.conversation_id NOT IN ({})),
            ancestors(pos,id) AS (SELECT pos,conversation_id FROM messages UNION SELECT a.pos,c.parent FROM ancestors a JOIN ah_chat_summary c ON c.id=a.id AND c.live=1 WHERE c.parent IS NOT NULL)
            SELECT m.pos,m.token,m.ordinal,m.chunk,s.id,coalesce(u.title,s.title),s.harness,m.conversation_id,m.source,c.publication,s.last_activity,coalesce(u.put_away,0),s.missing,{TOOL}
            FROM ancestors a JOIN ah_chat_summary s ON s.id=a.id AND s.live=1 AND s.root=1 JOIN messages m ON m.pos=a.pos JOIN ah_chat_summary c ON c.id=m.conversation_id AND c.live=1
            LEFT JOIN ah_user_state u ON u.conversation_id=s.id WHERE {} ORDER BY m.token,m.ordinal,m.pos",hidden_query(),filter.sql);
            s.query(&sql,filter.args,|r|Ok((r.get::<i64>(0)? as usize,r.get::<String>(1)?,r.get::<i64>(2)? as u64,r.get::<i64>(3)? as usize,json!({
                "id":r.get::<String>(4)?,"title":r.get::<Option<String>>(5)?,"harness":r.get::<String>(6)?,"tool":r.get::<String>(13)?,
                "address":{"conversationId":r.get::<String>(7)?,"sourceId":r.get::<String>(8)?,"ordinal":r.get::<i64>(2)?,"publication":r.get::<String>(9)?},
                "lastActivityAt":r.get::<Option<i64>>(10)?,"archived":r.get::<i64>(11)?!=0,"onlyInPathKeep":r.get::<i64>(12)?!=0}))))
        })?;
        let mut groups = BTreeMap::<String, BTreeMap<u64, Vec<_>>>::new();
        for (pos, v, n, c, item) in rows {
            groups.entry(v).or_default().entry(n).or_default().push((pos, c, item));
        }
        let mut out = vec![];
        let job = JobControl::default();
        for (version, records) in groups {
            let wanted = records.keys().map(|n| *n as i64).collect::<Vec<_>>();
            let mut ids = FindAddress::default();
            let mut previous = None;
            let mut first = 0;
            self.visit_authored_spans(&version, Some(&wanted), &job, |span| {
                let n = span.ordinal;
                if previous != Some(n) {
                    previous = Some(n);
                    first = 0;
                }
                let mut parts = Vec::new();
                authored(span, &mut parts)?;
                for (pos, chunk, item) in &records[&n] {
                    let Some(p) = chunk.checked_sub(first).and_then(|i| parts.get(i)) else {
                        continue;
                    };
                    if !p.role.is_some_and(|r| q.roles.contains(&r)) {
                        continue;
                    }
                    let (id, _) = ids.at(self, &version, n, false, &job)?;
                    let mut item = item.clone();
                    item["address"]["nativeId"] = json!(id);
                    item["role"] = json!(p.role);
                    item["part"] = json!(p.part);
                    item["start"] = json!(p.start);
                    item["text"] = json!(p.text);
                    out.push((*pos, item));
                }
                first += parts.len();
                Ok(())
            })?;
        }
        out.sort_by_key(|(pos, _)| *pos);
        Ok(out)
    }

    pub fn ai_record_chunks(
        &self,
        id: &str,
        publication: Option<&str>,
        source: &str,
        ordinal: u64,
        first: usize,
        limit: usize,
    ) -> Result<Value> {
        self.record_chunks(id, publication, source, ordinal, first, limit, false)
    }
    pub fn evidence_record_chunks(
        &self,
        id: &str,
        publication: Option<&str>,
        source: &str,
        ordinal: u64,
        first: usize,
        limit: usize,
    ) -> Result<Value> {
        self.record_chunks(id, publication, source, ordinal, first, limit, true)
    }
    fn record_chunks(
        &self,
        id: &str,
        publication: Option<&str>,
        source: &str,
        ordinal: u64,
        first: usize,
        limit: usize,
        evidence: bool,
    ) -> Result<Value> {
        self.ensure_ai_visible(id)?;
        let head = self.screen_head(id, publication)?;
        self.at_head(&head,||{
            let (version,end)=self.member_version(&head,source)?;
            if ordinal>=end{return Err(Error::NotFound("record".into()))}
            let chunks=if evidence{
                let row=self.evidence_record(&version,ordinal,&Default::default())?;
                let mut chunks=vec![];
                for (i,p) in row.parts.into_iter().enumerate(){
                    let role=match p.kind{PartKind::Thinking=>Some(Role::Thinking),PartKind::Text if row.event.role.as_deref()==Some("user")=>Some(Role::User),PartKind::Text=>Some(Role::Agent),_=>None};
                    split(role,i,&p.text,&mut chunks);
                }
                chunks
            }else{self.authored_chunks(&version,ordinal)?};
            let total=chunks.len();
            let first=first.min(total);
            let items=chunks.into_iter().skip(first).take(limit).map(|p|json!({"role":p.role.map_or_else(||json!("tool"),|r|json!(r)),"part":p.part,"start":p.start,"text":p.text})).collect::<Vec<_>>();
            let end=first+items.len();
            self.ensure_ai_visible(id)?;
            Ok(json!({"id":id,"publication":head.publication,"sourceId":source,"ordinal":ordinal,"chunks":items,"nextChunk":(end<total).then_some(end),"totalChunks":total}))
        })
    }
}
