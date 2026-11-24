//! Verify Records candidates against authored spans and find occurrences against displayed
//! evidence parts. Delivery owns previews and frame batching for both streams.
use super::{
    candidates::{self, Selection, Selections},
    catalog::{Batch, Card},
    delivery::{Delivery, Group as Hits},
    expression::Expression,
    index,
    schema::EventSource,
};
use crate::{
    Archive, Error, Result,
    chats::{Group, ListQuery, Sort},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use vault_store::CancelToken;

/// A Records search scope. Titles participate in every selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Agent,
    Thinking,
}
fn all_roles() -> Vec<Role> {
    vec![Role::User, Role::Agent, Role::Thinking]
}
#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SearchMode {
    #[default]
    Lexical,
    Semantic,
}

/// Expression and scope shared by the Records box and reader find.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScreenQuery {
    pub cursor: Option<String>,
    #[serde(skip)]
    pub find_leaf: Option<u64>,
    #[serde(default)]
    pub mode: SearchMode,
    pub query: String,
    #[serde(default = "all_roles")]
    pub roles: Vec<Role>,
    #[serde(default)]
    pub filters: ListQuery,
}
impl ScreenQuery {
    pub fn all(query: String) -> Self {
        Self {
            cursor: None,
            find_leaf: None,
            mode: SearchMode::Lexical,
            query,
            roles: all_roles(),
            filters: ListQuery::default(),
        }
    }
    pub fn validate(&self) -> Result<()> {
        self.expression().map(drop)
    }
    fn expression(&self) -> Result<Expression> {
        if self.roles.is_empty() {
            return Err(Error::InvalidInput("choose at least one role".into()));
        }
        let q = &self.filters;
        if q.cursor.is_some()
            || q.limit.is_some()
            || q.sort != Sort::LastActivity
            || q.group == Group::Project
        {
            return Err(Error::InvalidInput("search streams in last activity order".into()));
        }
        if self.cursor.is_some() {
            return Err(Error::InvalidInput("cursor requires semantic search".into()));
        }
        Expression::parse(&self.query)
    }
    fn filtered(&self) -> bool {
        let q = &self.filters;
        !all_roles().iter().all(|r| self.roles.contains(r))
            || !q.flags.is_empty()
            || !q.harnesses.is_empty()
            || q.project_id.is_some()
            || q.day.is_some()
            || q.range.as_deref().is_some_and(|r| r != "all")
    }
}

impl Archive {
    /// Stream the entire eligible corpus, or a conversation and its descendants. Offsets are
    /// half-open bytes in a readable part. A consumer discards its view on a terminal error.
    pub fn stream_conversations(
        &self,
        scope: Option<&str>,
        q: &ScreenQuery,
        cancel: &CancelToken,
        mut send: impl FnMut(&str, Value) -> Result<()>,
    ) -> Result<()> {
        let expr = q.expression()?;
        let check = || cancel.check().map_err(|_| Error::Cancelled);
        send("progress", json!({"scanned":0,"total":null,"conversations":0,"hits":0}))?;
        self.ensure_state_visible()?;
        let _worker = self.jobs.enter_window(cancel)?;
        check()?;
        self.ensure_projects()?;
        let marks = self.search_marks_generation()?;
        let mut deliver = |ty: &str, p: Value| {
            check()?;
            if self.search_marks_generation()? != marks {
                return Err(Error::StaleCursor);
            }
            send(ty, p)
        };
        let scan = Scan { archive: self, expr: &expr, roles: &q.roles, cancel };
        if let Some(id) = scope {
            let _publication = self.jobs.pin_publication()?;
            let (tree, complete) = self.find_tree(id)?;
            deliver(
                "started",
                json!({"total":1,"indexedThrough":null,"indexLag":0,"filtered":q.filtered()}),
            )?;
            let mut early = Delivery::new(true, 1, &mut deliver);
            scan.group(&tree.roots[0], &tree, None, true, q.find_leaf, &mut early)?;
            early.end_authored_pass()?;
            let mut out = Delivery::new(true, 1, &mut deliver);
            scan.group(&tree.roots[0], &tree, None, false, q.find_leaf, &mut out)?;
            return out.end(q.filtered(), 0, complete);
        }
        let _pin = self.search_reads.read().unwrap();
        let (opened, searcher, mut catalog) = {
            let _switch = self.search_switch.lock().unwrap();
            let opened = index::open(self)?;
            let reader: tantivy::IndexReader = index::checked(
                opened
                    .index
                    .reader_builder()
                    .reload_policy(tantivy::ReloadPolicy::Manual)
                    .try_into(),
                &opened.directory,
            )?;
            let catalog = self.search_catalog(q, opened.watermark)?;
            (opened, reader.searcher(), catalog)
        };
        let total = catalog.total;

        deliver(
            "started",
            json!({"total":total,"indexLag":catalog.lag,"indexedThrough":opened.watermark,"filtered":q.filtered()}),
        )?;
        let required = candidates::RequiredWord::choose(&searcher, &opened, &expr, &q.roles)?;
        let selective = required
            .as_ref()
            .filter(|word| !word.common())
            .map(|word| word.postings(&searcher, &opened, cancel))
            .transpose()?;
        if let Some(map) = &selective
            && map.len() <= 128
            && let Some(titles) = candidates::titles(&searcher, &opened, &expr)?
        {
            catalog.restrict(self, map.keys().copied().collect(), titles)?;
        }
        let mut delivery = Delivery::new(false, total, &mut deliver);
        while let Some(batch) = catalog.next(self)? {
            for root in &batch.roots {
                scan.group(root, &batch, selective.as_ref(), false, None, &mut delivery)?;
            }
        }
        delivery.end(q.filtered(), catalog.lag, catalog.lag == 0 && self.normalization_complete()?)
    }
}

pub(super) struct Scan<'a> {
    pub(super) archive: &'a Archive,
    pub(super) expr: &'a Expression,
    pub(super) roles: &'a [Role],
    pub(super) cancel: &'a CancelToken,
}
impl Scan<'_> {
    fn group(
        &self,
        root: &Card,
        batch: &Batch,
        selections: Option<&Selections>,
        authored: bool,
        leaf: Option<u64>,
        out: &mut Delivery,
    ) -> Result<()> {
        let mut group = Hits::new(root);
        let mut members = vec![(root.id.as_str(), root.title.as_deref(), Vec::new())];
        let mut next_member = 0;
        while let Some((id, title, path)) = members.pop() {
            self.cancel.check().map_err(|_| Error::Cancelled)?;
            group.member = next_member;
            next_member += 1;
            if let Some(title) = title.filter(|_| !out.find || id != root.id) {
                self.expr.visit(&[(0, title)], self.cancel, |_, range| {
                    out.title(&mut group, id, &path, range)
                })?;
            }
            for (index, source) in batch.sources.get(id).into_iter().flatten().enumerate() {
                group.source = index as u64;
                let leaf = leaf.filter(|_| path.is_empty());
                let selection = selections.and_then(|map| map.get(&source.projection_id));
                if selections.is_none() || selection.is_some() {
                    if authored {
                        self.authored_source(source, leaf, &mut group, &path, out)?;
                    } else {
                        self.source(&path, source, selection, leaf, &mut group, out)?;
                    }
                }
            }
            if let Some(children) = batch.children.get(id) {
                for (child, title) in children.iter().rev() {
                    let mut next = path.clone();
                    next.push(child.as_str());
                    members.push((child, title.as_deref(), next));
                }
            }
        }
        out.end_group(group)
    }
    fn source(
        &self,
        path: &[&str],
        source: &EventSource,
        selection: Option<&Selection>,
        leaf: Option<u64>,
        group: &mut Hits,
        out: &mut Delivery,
    ) -> Result<()> {
        let job =
            crate::read_model::JobControl { cancel: self.cancel.clone(), ..Default::default() };
        let mut consume = |record: super::schema::EventDocument| {
            self.cancel.check().map_err(|_| Error::Cancelled)?;
            let parts: Vec<_> = record
                .parts
                .iter()
                .enumerate()
                .filter(|(_, p)| p.role.map_or(out.find, |r| self.roles.contains(&r)))
                .map(|(i, p)| (i, p.text.as_str()))
                .collect();
            self.expr.visit(&parts, self.cancel, |i, range| {
                out.record(
                    group,
                    source,
                    path,
                    super::delivery::RecordHit {
                        ordinal: record.ordinal,
                        native_id: record.native_id.as_deref(),
                        part: &record.parts[i],
                        index: i,
                        offset: 0,
                        range,
                    },
                )
            })?;
            out.progress(Some(group))
        };
        if source.end.is_some() {
            self.archive.visit_find_records(source, leaf, &job, consume)
        } else {
            self.archive.visit_search_records(
                &source.version,
                selection.map(|s| s.ordinals.as_slice()),
                &job,
                &mut consume,
            )
        }
    }
}
