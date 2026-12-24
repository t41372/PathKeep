//! Page the selected root summaries in activity order. A commit epoch binds every source
//! and child lookup. SQL transactions end before text matching or consumer backpressure.
use super::{schema::EventSource, stream::ScreenQuery};
use crate::chats::tool::TOOL;
use crate::{
    Archive, Error, Result,
    chats::{
        Flag,
        list::{Filter, project_chip},
    },
};
use serde_json::{Value, json};
use std::collections::HashMap;
use vault_store::{Db, Session, Value as Sql};
const DB: Db = Db::AgentHistoryReadModel;
pub(super) struct Card {
    pub id: String,
    pub title: Option<String>,
    key: String,
    harness: String,
    tool: String,
    project: Value,
    active: Option<i64>,
    missing: bool,
    archived: bool,
}
impl Card {
    pub fn fields(&self) -> Value {
        json!({"id":self.id,"title":self.title,"harness":self.harness,"tool":self.tool,"project":self.project,
            "lastActivityAt":self.active,"onlyInPathKeep":self.missing,"archived":self.archived})
    }
}
#[derive(Default)]
pub(super) struct Batch {
    pub roots: Vec<Card>,
    pub children: HashMap<String, Vec<(String, Option<String>)>>,
    pub sources: HashMap<String, Vec<EventSource>>,
}
#[derive(Clone)]
pub(super) struct Catalog {
    epoch: i64,
    /// The conversations the search covers: its filters at its epoch. The total, the lag and
    /// what it could not read count these, whatever the words narrow the walk to.
    predicate: String,
    args: Vec<Sql>,
    /// The roots whose read parts hold the words, when that set is small (`restrict`).
    candidates: Option<Vec<String>>,
    after: Option<String>,
    done: bool,
    include_trashed: bool,
    pub total: i64,
    pub lag: i64,
}
fn selected(alias: &str, epoch: i64) -> String {
    format!("{alias}.born<={epoch} AND ({alias}.retired IS NULL OR {alias}.retired>{epoch})")
}
fn card_fields() -> String {
    format!(
        "SELECT h.id,coalesce(u.title,s.title),s.harness,(SELECT json_object('id',p.project,'label',p.label,'kind',p.kind) FROM ah_project_folder p WHERE p.path=s.folder),s.last_activity,s.missing,coalesce(u.put_away,0),h.recent_key,{TOOL}"
    )
}
const ROOTS: &str = "FROM ah_search_card h JOIN ah_chat_summary s ON s.publication=h.publication
    LEFT JOIN ah_user_state u ON u.conversation_id=h.id";
fn slots(count: usize) -> String {
    vec!["?"; count].join(",")
}
impl Archive {
    pub(super) fn search_catalog(
        &self,
        request: &ScreenQuery,
        watermark: i64,
        understood: &super::plan::Understood,
    ) -> Result<Catalog> {
        let filters = request.filters.clone();
        let dates = crate::chats::list::search_dates(
            &filters,
            understood.after.as_deref(),
            understood.before.as_deref(),
        )?;
        let partly = crate::chats::list::partly_read(self, &filters)?;
        self.store
            .read(DB, move |tx| {
                let epoch = tx.query_one("SELECT CAST(value AS INTEGER) FROM ah_meta WHERE key='search_epoch'", (), |r| {
                    Ok(r.get(0)?)
                })?;
                let Filter{mut sql,mut args}=Filter::search(&filters,epoch,partly).map_err(crate::query::operation)?;
                if let Some(start)=dates.0{sql.push_str(" AND s.last_activity>=?");args.push(Sql::Integer(start));}
                if let Some(end)=dates.1{sql.push_str(" AND s.last_activity<?");args.push(Sql::Integer(end));}
                let unrestricted=args.is_empty() && filters.flags.is_empty();
                let include_trashed=filters.flags.contains(&Flag::Trash);
                let predicate=format!("{} AND h.root=1 AND {sql}",selected("h",epoch));
                let total = if unrestricted {
                    tx.query_one(
                        "SELECT coalesce((SELECT CAST(value AS INTEGER) FROM ah_meta WHERE key='search_roots'),0)
                    -(SELECT count(*) FROM ah_user_state u WHERE u.trashed_at IS NOT NULL AND EXISTS(
                    SELECT 1 FROM ah_search_card h WHERE h.id=u.conversation_id AND h.root=1 AND h.retired IS NULL))",
                        (),
                        |r| Ok(r.get(0)?),
                    )?
                } else {
                    tx.query_one(&format!("SELECT count(*) {ROOTS} WHERE {predicate}"), args.clone(), |r| {
                        Ok(r.get(0)?)
                    })?
                };
                let lag = tx.query_one(
                    "SELECT count(*) FROM (SELECT id FROM ah_search_dirty UNION
                SELECT coalesce(s.conversation_id,i.conversation,o.session_id) FROM ah_outbox o
                LEFT JOIN ah_sessions s ON s.id=o.session_id LEFT JOIN ah_search_source i ON i.source=o.session_id AND i.retired IS NULL WHERE o.seq>?1 UNION SELECT coalesce(s.conversation_id,w.session_id) FROM ah_projection_work w LEFT JOIN ah_sessions s ON s.id=w.session_id
                UNION SELECT conversation FROM ah_reader_head WHERE awaiting_rebuild=1)",
                    [watermark],
                    |r| Ok(r.get(0)?),
                )?;
                Ok(Catalog { epoch, predicate, args, candidates: None, after: None, done: false, include_trashed, total, lag })
            })
            .map_err(Into::into)
    }
    /// What this search could not read: the conversations it covers (its filters, the trash
    /// left out unless searched) with a part not read, and the folders whose last backup was not
    /// read in full. A conversation without a listed one to point at counts as unread too, so
    /// the search never says it read everything when it did not.
    pub(super) fn partly_read_in(&self, catalog: &Catalog) -> Result<(u64, u64, bool)> {
        let partly = self.partly_read()?;
        let mut covered = 0;
        if !partly.conversations.is_empty() {
            let sql = format!(
                "SELECT count(*) {ROOTS} WHERE {} AND h.id IN (SELECT CAST(j.value AS TEXT) FROM json_each(?) j)",
                catalog.predicate
            );
            let mut args = catalog.args.clone();
            args.push(Sql::Text(serde_json::to_string(&partly.conversations)?));
            covered = self
                .store
                .read(DB, move |tx| tx.query_one(&sql, args, |r| Ok(r.get::<i64>(0)?)))?;
        }
        Ok((u64::try_from(covered).unwrap_or(0), partly.folders, partly.unlisted))
    }
    pub fn search_marks_generation(&self) -> Result<i64> {
        self.ensure_state_visible()?;
        Ok(self.store.read(DB, |s| {
            s.query_one("SELECT generation+(SELECT CAST(value AS INTEGER) FROM ah_meta WHERE key='project_epoch') FROM ah_state_generation WHERE id=1", (), |r| {
                Ok(r.get(0)?)
            })
        })?)
    }
}
impl Catalog {
    /// Narrow selective searches to the ancestors of body/title candidates. A live user title
    /// always participates, even when edited after the serving index commit.
    pub fn restrict(
        &mut self,
        archive: &Archive,
        projections: Vec<i64>,
        titles: Vec<String>,
    ) -> Result<()> {
        let epoch = self.epoch;
        let ids = archive.store.read(DB, move |tx| {
            let anchors = format!(
                "SELECT conversation FROM ah_search_source i WHERE {} AND projection IN ({})
                UNION SELECT conversation_id FROM ah_user_state WHERE title IS NOT NULL
                UNION SELECT id FROM ah_search_card WHERE id IN ({})",
                selected("i", epoch),
                slots(projections.len()),
                slots(titles.len())
            );
            let sql = format!(
                "WITH RECURSIVE ancestors(id) AS ({anchors} UNION
                SELECT h.parent FROM ancestors a JOIN ah_search_card h ON h.id=a.id WHERE h.parent IS NOT NULL AND {})
                SELECT DISTINCT id FROM ancestors LIMIT 257",
                selected("h", epoch)
            );
            let args = projections.into_iter().map(Sql::Integer).chain(titles.into_iter().map(Sql::Text)).collect::<Vec<_>>();
            tx.query(&sql, args, |r| Ok(r.get::<String>(0)?))
        })?;
        if ids.len() <= 256 {
            self.done = ids.is_empty();
            self.candidates = Some(ids);
        }
        Ok(())
    }
    /// Hydrate a page of already eligible IDs in final order. The ranking
    /// pass stores no previews or source text, even for a universal word.
    pub fn page(&self, archive: &Archive, ids: &[String]) -> Result<Batch> {
        let epoch = self.epoch;
        let include_trashed = self.include_trashed;
        let epoch_filter = selected("h", epoch);
        let ids = ids.to_owned();
        archive
            .store
            .read(DB, move |tx| {
                let sql = format!(
                    "{} {ROOTS} WHERE {epoch_filter} AND h.id IN ({})",
                    card_fields(),
                    slots(ids.len())
                );
                let mut roots = tx.query(&sql, ids.clone(), card_row)?;
                let order =
                    ids.into_iter().enumerate().map(|(i, id)| (id, i)).collect::<HashMap<_, _>>();
                roots.sort_by_key(|root| order[&root.id]);
                let mut batch = Batch { roots, ..Default::default() };
                if !batch.roots.is_empty() {
                    load_members(tx, &mut batch, epoch, include_trashed)?;
                }
                Ok(batch)
            })
            .map_err(Into::into)
    }
    pub fn next(&mut self, archive: &Archive) -> Result<Option<Batch>> {
        if self.done {
            return Ok(None);
        }
        let mut predicate = self.predicate.clone();
        let mut args = self.args.clone();
        if let Some(ids) = &self.candidates {
            predicate.push_str(&format!(" AND h.id IN ({})", slots(ids.len())));
            args.extend(ids.iter().cloned().map(Sql::Text));
        }
        if let Some(after) = self.after.take() {
            predicate.push_str(" AND h.recent_key<?");
            args.push(Sql::Text(after));
        }
        let epoch = self.epoch;
        let include_trashed = self.include_trashed;
        let batch = archive.store.read(DB, move |tx| {
            let sql = format!(
                "{}
                {ROOTS} WHERE {predicate} ORDER BY h.recent_key DESC LIMIT 96",
                card_fields()
            );
            let roots = tx.query(&sql, args, card_row)?;
            let mut batch = Batch { roots, ..Default::default() };
            if !batch.roots.is_empty() {
                load_members(tx, &mut batch, epoch, include_trashed)?
            }
            Ok(batch)
        })?;
        self.done = batch.roots.len() < 96;
        self.after = batch.roots.last().map(|r| r.key.clone());
        Ok((!batch.roots.is_empty()).then_some(batch))
    }
}
fn load_members(
    tx: &Session<'_>,
    batch: &mut Batch,
    epoch: i64,
    include_trashed: bool,
) -> vault_store::Result<()> {
    let args = batch.roots.iter().map(|r| Sql::Text(r.id.clone())).collect::<Vec<_>>();
    let starts = vec!["(?)"; args.len()].join(",");
    let allowed = if include_trashed {
        ""
    } else {
        " AND NOT EXISTS(SELECT 1 FROM ah_user_state u WHERE u.conversation_id=c.id AND u.trashed_at IS NOT NULL)"
    };
    let tree = format!(
        "WITH RECURSIVE tree(id) AS (VALUES {starts} UNION SELECT c.id FROM tree JOIN ah_search_card c ON c.parent=tree.id WHERE {}{allowed})",
        selected("c", epoch)
    );
    tx.for_each(
        &format!(
            "{tree} SELECT c.parent,c.id,coalesce(u.title,s.title) FROM tree t JOIN ah_search_card c ON c.id=t.id
        JOIN ah_chat_summary s ON s.publication=c.publication LEFT JOIN ah_user_state u ON u.conversation_id=c.id
        WHERE c.parent IS NOT NULL AND {} ORDER BY s.started,c.id",
            selected("c", epoch)
        ),
        args.clone(),
        |r| {
            batch.children.entry(r.get(0)?).or_default().push((r.get(1)?, r.get(2)?));
            Ok(())
        },
    )?;
    // Keep the tree outside the source lookups. Starting at reader members restarts the
    // recursive coroutine for each qualifying member, even when only one root was selected.
    tx.for_each(
        &format!(
            "{tree} SELECT i.conversation,i.source,i.projection,i.harness,i.format,c.publication,m.version
             FROM tree
             CROSS JOIN ah_search_source i INDEXED BY ah_search_conversation ON i.conversation=tree.id
             CROSS JOIN ah_search_card c ON c.id=tree.id AND {cards}
             CROSS JOIN ah_reader_member m ON m.publication=c.publication AND m.source=i.source
             CROSS JOIN ah_reader_version v ON v.token=m.version AND v.source=i.source AND v.attempt=i.projection
             WHERE {} AND json_extract(m.descriptor,'$.copy_of') IS NULL
             ORDER BY i.conversation,i.source",
            selected("i", epoch),
            cards = selected("c", epoch)
        ),
        args,
        |r| {
            batch.sources.entry(r.get(0)?).or_default().push(EventSource {
                version:r.get(6)?,end:None,session_id: r.get(1)?,
                projection_id: r.get(2)?,
                harness: r.get(3)?,
                format: r.get(4)?,
                publication: r.get(5)?,
                project: String::new(),
            });
            Ok(())
        },
    )
}

impl Archive {
    /// Reader find follows the publications visible in the open conversation. A backup can
    /// publish the conversation before it publishes its global search index.
    pub(super) fn find_tree(&self, id: &str) -> Result<(Batch, bool)> {
        use vault_store::OptionalRow;
        let root = self.reader_header(id)?;
        let publication = root.publication.0;
        let current = root.current_source;
        Ok(self.store.read(DB, move |tx| {
            let card = tx
                .query_one(
                    &format!("SELECT s.id,coalesce(u.title,s.title),s.harness,(SELECT json_object('id',p.project,'label',p.label,'kind',p.kind) FROM ah_project_folder p WHERE p.path=s.folder),s.last_activity,s.missing,coalesce(u.put_away,0),s.recent_key,{TOOL}
                FROM ah_chat_summary s LEFT JOIN ah_user_state u ON u.conversation_id=s.id WHERE s.publication=?1"),
                    [publication.as_str()],
                    card_row,
                )
                .optional()?
                .ok_or_else(|| crate::query::operation(Error::ReaderRebuildRequired))?;
            let mut batch = Batch { roots: vec![card], ..Default::default() };
            let tree = "WITH RECURSIVE tree(id,pub,branch) AS (
                SELECT id,publication,?2 FROM ah_chat_summary WHERE publication=?1
                UNION SELECT c.id,c.publication,h.current_source FROM tree JOIN ah_chat_summary c ON c.parent=tree.id AND c.live=1 JOIN ah_reader_head h ON h.publication=c.publication
                WHERE NOT EXISTS(SELECT 1 FROM ah_user_state u WHERE u.conversation_id=c.id AND u.trashed_at IS NOT NULL))";
            tx.for_each(
                &format!(
                    "{tree} SELECT s.parent,s.id,coalesce(u.title,s.title) FROM tree JOIN ah_chat_summary s ON s.publication=tree.pub
                LEFT JOIN ah_user_state u ON u.conversation_id=s.id WHERE s.publication<>?1 ORDER BY s.started,s.id"
                ),
                [publication.as_str(),current.as_str()],
                |r| {
                    batch.children.entry(r.get(0)?).or_default().push((r.get(1)?, r.get(2)?));
                    Ok(())
                },
            )?;
            let mut complete = root.complete;
            tx.for_each(
                &format!(
                    "{tree} SELECT l.branch,l.first_rank,l.version,l.source,l.records,l.first_visible,l.visible,l.stamp,
                        tree.pub,tree.id,s.harness,v.attempt,CAST(v.format_version AS INTEGER),m.complete
                     FROM tree JOIN ah_chat_summary s ON s.publication=tree.pub
                     JOIN ah_reader_member m ON m.publication=tree.pub AND m.source=tree.branch
                     LEFT JOIN ah_reader_line l ON l.publication=tree.pub AND l.branch=tree.branch
                     LEFT JOIN ah_reader_version v ON v.token=l.version AND v.source=l.source
                     ORDER BY tree.id,l.first_rank"
                ),
                [publication.as_str(), current.as_str()],
                |r| {
                    complete &= r.get::<i64>(13)? != 0;
                    if r.get::<Option<String>>(0)?.is_none() { return Ok(()); }
                    let publication:String=r.get(8)?;
                    let (_,_,version,source,records,_,_)=crate::read_model::publication::decode_line(r,&publication)?;
                    batch.sources.entry(r.get(9)?).or_default().push(EventSource {
                        session_id:source,
                        version,
                        end:Some(u64::try_from(records).map_err(|_|crate::query::operation(Error::ReaderRebuildRequired))?),
                        projection_id:r.get::<Option<i64>>(11)?.ok_or_else(||crate::query::operation(Error::ReaderRebuildRequired))?,
                        harness:r.get(10)?,
                        format:r.get(12)?,
                        publication:Some(publication),
                        project:String::new(),
                    });
                    Ok(())
                },
            )?;
            Ok((batch, complete))
        })?)
    }
}

fn card_row(r: &vault_store::Row) -> vault_store::Result<Card> {
    Ok(Card {
        id: r.get(0)?,
        title: r.get(1)?,
        harness: r.get(2)?,
        project: project_chip(r, 3)?,
        active: r.get(4)?,
        missing: r.get::<i64>(5)? != 0,
        archived: r.get::<i64>(6)? != 0,
        key: r.get(7)?,
        tool: r.get(8)?,
    })
}
