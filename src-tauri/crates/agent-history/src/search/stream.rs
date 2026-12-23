//! Verify Records candidates against authored spans and find occurrences against displayed
//! evidence parts. Delivery owns previews and frame batching for both streams.
use super::{
    candidates::Candidates,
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

/// Lexical order is independent of the list's grouping and sort.
#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Order {
    #[default]
    LastActivity,
    Relevance,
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
    #[serde(skip)]
    pub spellings: Vec<super::Spelling>,
    #[serde(default)]
    pub order: Order,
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
            spellings: vec![],
            order: Order::default(),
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
        let expr = Expression::parse(&self.query, &self.spellings)?;
        if expr.body.is_regex() && self.order == Order::Relevance {
            return Err(Error::InvalidInput("regular expressions require lastActivity".into()));
        }
        Ok(expr)
    }
    pub(super) fn filtered(&self) -> bool {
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
        if scope.is_none() {
            self.initial_search.wait_for_stream(cancel, || {
                send(
                    "progress",
                    json!({
                        "phase":"preparingIndex","scanned":0,"total":null,"conversations":0,"hits":0
                    }),
                )
            })?;
        }
        send(
            "progress",
            json!({"phase":"matching","scanned":0,"total":null,"conversations":0,"hits":0}),
        )?;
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
                json!({"understood":expr.understood,"total":1,"indexedThrough":null,"indexLag":0,"filtered":q.filtered()}),
            )?;
            let mut early = Delivery::new(true, 1, &mut deliver);
            scan.group(&tree.roots[0], &tree, &Candidates::All, true, q.find_leaf, &mut early)?;
            early.end_authored_pass()?;
            let occurrences = std::mem::take(&mut early.occurrences);
            let mut out = Delivery::new(true, 1, &mut deliver);
            out.occurrences = occurrences;
            scan.group(&tree.roots[0], &tree, &Candidates::All, false, q.find_leaf, &mut out)?;
            return out.end(q.filtered(), 0, complete, (0, 0));
        }
        let _pin = self.search_reads.read().unwrap();
        let (opened, searcher, catalog) = {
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
            let catalog = self.search_catalog(q, opened.watermark, &expr.understood)?;
            (opened, reader.searcher(), catalog)
        };
        let total = catalog.total;
        let filtered =
            q.filtered() || expr.understood.after.is_some() || expr.understood.before.is_some();

        deliver(
            "started",
            json!({"understood":expr.understood,"total":total,"indexLag":catalog.lag,"indexedThrough":opened.watermark,"filtered":filtered}),
        )?;
        super::results::Records {
            archive: self,
            q,
            cancel,
            opened: &opened,
            searcher: &searcher,
            catalog: &catalog,
        }
        .run(&expr, &mut deliver)
    }
}

pub(super) struct Scan<'a> {
    pub(super) archive: &'a Archive,
    pub(super) expr: &'a Expression,
    pub(super) roles: &'a [Role],
    pub(super) cancel: &'a CancelToken,
}
impl Scan<'_> {
    pub(super) fn group(
        &self,
        root: &Card,
        batch: &Batch,
        candidates: &Candidates,
        authored: bool,
        leaf: Option<u64>,
        out: &mut Delivery,
    ) -> Result<()> {
        let mut group = Hits::new(root);
        let mut title_exact = true;
        if !out.find && !self.expr.title.empty() {
            let title = root.title.as_deref().unwrap_or_default();
            let (matches, proof) = self.expr.title.evaluate(&[(0, title)], self.cancel)?;
            title_exact = proof.exact;
            group.proof.used.extend(proof.used);
            if matches.is_empty() {
                return out.end_group(group);
            }
            if self.expr.body.empty() {
                group.proof.exact = proof.exact;
                for (i, m) in matches.into_iter().enumerate() {
                    out.title(&mut group, &root.id, title, &[], m.range, i)?;
                }
                return out.end_group(group);
            }
        }
        if self.expr.body.empty() {
            return out.end_group(group);
        }
        let mut members = vec![(root.id.as_str(), root.title.as_deref(), Vec::new())];
        let mut next_member = 0;
        while let Some((id, title, path)) = members.pop() {
            self.cancel.check().map_err(|_| Error::Cancelled)?;
            group.member = next_member;
            next_member += 1;
            if let Some(title) = title.filter(|_| !out.find || id != root.id) {
                let (matches, proof) = self.expr.body.evaluate(&[(0, title)], self.cancel)?;
                if !matches.is_empty() {
                    group.proof.include(&proof);
                }
                for (i, m) in matches.into_iter().enumerate() {
                    out.title(&mut group, id, title, &path, m.range, i)?;
                }
            }
            for (index, source) in batch.sources.get(id).into_iter().flatten().enumerate() {
                group.source = index as u64;
                let leaf = leaf.filter(|_| path.is_empty());
                if candidates.holds(source.projection_id) {
                    if authored {
                        self.authored_source(source, leaf, &mut group, &path, out)?;
                    } else {
                        self.source(&path, source, candidates, leaf, &mut group, out)?;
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
        group.proof.exact &= title_exact;
        out.end_group(group)
    }
    fn source(
        &self,
        path: &[&str],
        source: &EventSource,
        candidates: &Candidates,
        leaf: Option<u64>,
        group: &mut Hits,
        out: &mut Delivery,
    ) -> Result<()> {
        let job =
            crate::read_model::JobControl { cancel: self.cancel.clone(), ..Default::default() };
        let counted = match candidates {
            Candidates::Counted(map) => map.get(&source.projection_id),
            Candidates::All => None,
        };
        if out.ranking.is_some()
            && let Some(c) = counted
        {
            group.proof.include(&c.proof);
            group.hits += c.hits;
            return Ok(());
        }
        let before = group.hits;
        let wanted = counted.map(|c| group.wanted(&c.first));
        if let Some(c) = counted
            && wanted.as_ref().is_some_and(Vec::is_empty)
        {
            group.hits += c.hits;
            return Ok(());
        }
        let mut consume = |record: super::schema::EventDocument| {
            self.cancel.check().map_err(|_| Error::Cancelled)?;
            let parts = record
                .parts
                .iter()
                .enumerate()
                .filter(|(_, p)| p.role.map_or(out.find, |r| self.roles.contains(&r)))
                .map(|(i, p)| (i, p.text.as_str()))
                .collect::<Vec<_>>();
            let (matches, proof) = self.expr.body.evaluate(&parts, self.cancel)?;
            if out.ranking.is_some() {
                if !matches.is_empty() {
                    group.proof.include(&proof);
                    group.hits += matches.len() as u64;
                }
                return out.matching();
            }
            if let Some(expected) =
                counted.and_then(|c| c.first.iter().find(|p| p.ordinal == record.ordinal))
            {
                debug_assert_eq!(expected.hits, matches.len() as u64, "preview and index disagree");
                group.hits = before + expected.before;
            }
            let best = matches.iter().position(|m| m.exact).unwrap_or(0);
            // Filters choose what to show. Find opens with every role enabled,
            // so the preview's navigation key must also count preceding hits
            // in the same record's hidden roles.
            let preview_number =
                if !out.find && record.parts.len() != parts.len() && !matches.is_empty() {
                    let all = record
                        .parts
                        .iter()
                        .enumerate()
                        .map(|(i, p)| (i, p.text.as_str()))
                        .collect::<Vec<_>>();
                    self.expr.body.matches(&all, self.cancel)?.iter().position(|m| {
                        m.part == matches[best].part && m.range == matches[best].range
                    })
                } else {
                    None
                };
            let numbers = if out.find {
                out.occurrences.numbers(source.projection_id, record.ordinal, &matches)
            } else {
                None
            };
            for (occurrence, m) in matches.iter().enumerate() {
                if !out.find && occurrence != best {
                    continue;
                }
                out.record(
                    group,
                    source,
                    path,
                    super::delivery::RecordHit {
                        ordinal: record.ordinal,
                        native_id: record.native_id.as_deref(),
                        part: &record.parts[m.part],
                        index: m.part,
                        offset: 0,
                        range: m.range.clone(),
                        occurrence,
                        record_occurrence: preview_number.unwrap_or_else(|| {
                            numbers.as_ref().map_or(occurrence, |v| v[occurrence])
                        }),
                        exact: m.exact,
                        matches: &matches,
                    },
                )?;
            }
            if !out.find {
                group.hits += matches.len() as u64;
            }
            if counted.is_none() {
                out.progress(Some(group))?;
            }
            Ok(())
        };
        if source.end.is_some() {
            return self.archive.visit_find_records(source, leaf, &job, consume);
        }
        self.archive.visit_search_records(
            &source.version,
            wanted.as_deref(),
            &job,
            &mut consume,
        )?;
        if let Some(counted) = counted {
            group.hits = before + counted.hits;
        }
        Ok(())
    }
}
