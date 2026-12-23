//! Strict-current record pages for CLI, Ask, verification and MCP. Selection
//! uses the screen plan, but a page is a set of records, not root cards.
#[cfg(test)]
#[path = "state_tests.rs"]
mod state_tests;

use super::{
    ScreenQuery, SearchHit, SearchPage, SearchQuery, candidates,
    expression::{Expression, Match},
    index,
    schema::EventDocument,
};
use crate::{Archive, Error, Result, chats::passages::PASSAGE_CHARS};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet},
};
use vault_store::Db;

struct Source {
    id: String,
    conversation: String,
    version: String,
    put_away: bool,
}
struct Scope {
    sources: HashMap<i64, Source>,
    titles: HashMap<String, String>,
}

/// Keep only the requested score prefix, but count the full eligible universe.
#[derive(Default)]
struct Page {
    top: BinaryHeap<Reverse<(u64, i64, i64)>>,
    total: u64,
    keep: usize,
}
impl Page {
    fn note(&mut self, projection: i64, ordinal: i64, hits: u64) {
        self.total += 1;
        self.top.push(Reverse((hits, projection, ordinal)));
        if self.top.len() > self.keep {
            self.top.pop();
        }
    }
}
impl Archive {
    /// A bounded page never truncates the searched corpus.
    pub fn search(&self, query: &SearchQuery) -> Result<SearchPage> {
        self.search_page(query, 0)
    }
    /// Offsets are relative to the current visible projections.
    pub fn search_page(&self, query: &SearchQuery, offset: usize) -> Result<SearchPage> {
        self.search_page_in_zone(query, offset, None)
    }

    /// Desktop callers use the list's configured day boundaries. Standalone
    /// archives default to UTC, just like the list.
    pub fn search_page_in_zone(
        &self,
        query: &SearchQuery,
        offset: usize,
        zone: Option<String>,
    ) -> Result<SearchPage> {
        self.initial_search.wait_for_stream(&Default::default(), || Ok(()))?;
        let _job = self.jobs.enter(None)?;
        let expr = Expression::parse(&query.text, &[])?;
        let mut screen = ScreenQuery::all(query.text.clone());
        screen.filters.time_zone = zone;
        loop {
            let state = self.state_visibility()?;
            let page = self.search_current(query, offset, &expr, &screen)?;
            if self.state_visibility()? == state {
                return Ok(page);
            }
        }
    }
    fn search_current(
        &self,
        query: &SearchQuery,
        offset: usize,
        expr: &Expression,
        q: &ScreenQuery,
    ) -> Result<SearchPage> {
        if !(1..=100).contains(&query.limit) {
            return Err(Error::InvalidInput("search limit must be between 1 and 100".into()));
        }
        let target = self.projection_generation()?;
        let _read = self.search_reads.read().unwrap();
        let opened = index::open(self)?;
        if opened.watermark != target {
            return Err(Error::IndexBehind);
        }
        let cancel = Default::default();
        let title_only = expr.body.empty();
        let Scope { sources, titles } = self.record_scope(query, q, target, expr)?;
        #[cfg(test)]
        state_tests::after_filter();
        let mut page = Page { keep: offset.saturating_add(query.limit), ..Default::default() };
        let read = |record: &EventDocument| {
            expr.body.matches(
                &record
                    .parts
                    .iter()
                    .enumerate()
                    .map(|(i, p)| (i, p.text.as_str()))
                    .collect::<Vec<_>>(),
                &cancel,
            )
        };
        if title_only {
            for (&projection, source) in &sources {
                if titles.contains_key(&source.conversation) {
                    page.note(projection, 0, 1);
                }
            }
        } else if expr.body.is_regex() || expr.body.plan.needs_source() {
            for (&projection, source) in &sources {
                self.visit_search_records(&source.version, None, &Default::default(), |record| {
                    let hits = read(&record)?;
                    if !hits.is_empty() {
                        page.note(projection, record.ordinal, hits.len() as u64);
                    }
                    Ok(())
                })?;
            }
        } else {
            let reader: tantivy::IndexReader = index::checked(
                opened
                    .index
                    .reader_builder()
                    .reload_policy(tantivy::ReloadPolicy::Manual)
                    .try_into(),
                &opened.directory,
            )?;
            candidates::records(
                &opened,
                &reader.searcher(),
                &expr.body,
                &q.roles,
                &cancel,
                || Ok(()),
                |projection, p| {
                    if sources.contains_key(&projection) {
                        page.note(projection, p.ordinal, p.hits);
                    }
                    Ok(())
                },
            )?;
        }
        let _pin = self.jobs.pin_publication()?;
        let mut items = vec![];
        for Reverse((hits, projection, ordinal)) in
            page.top.into_sorted_vec().into_iter().skip(offset)
        {
            let source = &sources[&projection];
            let mut push = |text, chunk| {
                items.push(SearchHit {
                    session_id: source.id.clone(),
                    conversation_id: source.conversation.clone(),
                    projection_id: projection,
                    ordinal: ordinal as u64,
                    put_away: source.put_away,
                    text,
                    chunk,
                    score: hits as f32,
                    title_hit: title_only,
                })
            };
            if title_only {
                push(titles[&source.conversation].clone(), 0);
                continue;
            }
            self.visit_search_records(
                &source.version,
                Some(&[ordinal]),
                &Default::default(),
                |record| {
                    let matches = read(&record)?;
                    debug_assert_eq!(matches.len() as u64, hits);
                    if let Some(hit) = matches.iter().find(|h| h.exact).or_else(|| matches.first())
                    {
                        let preceding = record.parts[..hit.part]
                            .iter()
                            .map(|p| p.text.chars().count().div_ceil(PASSAGE_CHARS))
                            .sum::<usize>();
                        let (text, chunk) = excerpt(&record.parts[hit.part].text, hit);
                        push(text, (preceding + chunk) as u32);
                    }
                    Ok(())
                },
            )?;
        }
        let complete = self.search_coverage()?;
        if self.projection_generation()? != target {
            return Err(Error::IndexBehind);
        }
        Ok(SearchPage { items, next_cursor: None, total: page.total, complete })
    }

    /// Apply the same root constraints before resolving record-level hits.
    /// Keep the native CLI project path and harness filters on their sources.
    fn record_scope(
        &self,
        query: &SearchQuery,
        q: &ScreenQuery,
        target: i64,
        expr: &Expression,
    ) -> Result<Scope> {
        let root_filter = !expr.title.empty()
            || expr.understood.after.is_some()
            || expr.understood.before.is_some();
        let mut eligible = HashSet::new();
        let mut titles = HashMap::new();
        let cancel = Default::default();
        if root_filter {
            let mut catalog = self.search_catalog(q, target, &expr.understood)?;
            while let Some(batch) = catalog.next(self)? {
                for root in batch.roots {
                    let text = root.title.as_deref().unwrap_or_default();
                    let hits = expr.title.matches(&[(0, text)], &cancel)?;
                    if !expr.title.empty() && hits.is_empty() {
                        continue;
                    }
                    if let Some(hit) = hits.first() {
                        titles.insert(root.id.clone(), excerpt(text, hit).0);
                    }
                    let mut family = vec![root.id.as_str()];
                    while let Some(id) = family.pop() {
                        eligible.insert(id.to_string());
                        if let Some(children) = batch.children.get(id) {
                            family.extend(children.iter().map(|(child, _)| child.as_str()));
                        }
                    }
                }
            }
        }
        let title_only = expr.body.empty();
        let harness = query.harness.map(|h| h.to_string());
        let project = query.project_path.clone();
        let hidden = crate::query::parents::hidden_query();
        let sql = format!(
            "SELECT m.projection_id,m.id,m.conversation_id,v.token,coalesce(u.put_away,0)
            FROM ah_sessions m JOIN ah_reader_version v ON v.attempt=m.projection_id
                AND v.source=m.id AND v.state='published'
            LEFT JOIN ah_user_state u ON u.conversation_id=m.conversation_id
            WHERE (m.current_only=0 OR m.conversation_current=1) AND (?1 IS NULL OR m.harness=?1)
            AND (?2 IS NULL OR m.project_path=?2) AND (?3=0 OR m.conversation_current=1)
            AND m.conversation_id NOT IN ({hidden})"
        );
        let sources = self.store.read(Db::AgentHistoryReadModel, move |s| {
            let mut sources = HashMap::new();
            let args = vault_store::params![harness, project, i64::from(title_only)];
            s.for_each(&sql, args, |r| {
                let conversation = r.get::<String>(2)?;
                if !root_filter || eligible.contains(&conversation) {
                    let source = Source {
                        id: r.get(1)?,
                        conversation,
                        version: r.get(3)?,
                        put_away: r.get::<i64>(4)? != 0,
                    };
                    sources.insert(r.get::<i64>(0)?, source);
                }
                Ok(())
            })?;
            Ok(sources)
        })?;
        Ok(Scope { sources, titles })
    }

    fn search_coverage(&self) -> Result<bool> {
        Ok(self.normalization_complete()? && !self.store.read(Db::AgentHistoryReadModel, |s|s.query_one(
            "SELECT EXISTS(SELECT 1 FROM ah_projection_work) OR EXISTS(SELECT 1 FROM ah_reader_head WHERE awaiting_rebuild=1)",(),|r|Ok(r.get::<i64>(0)?!=0)))?)
    }
}

/// Keep the physical chunk for citations even when the text crosses a boundary.
fn excerpt(text: &str, hit: &Match) -> (String, usize) {
    let prefix = &text[..hit.range.start];
    let chunk = prefix.chars().count() / PASSAGE_CHARS;
    let length = text[hit.range.clone()].chars().count();
    let margin = PASSAGE_CHARS.saturating_sub(length) / 2;
    let start = prefix.char_indices().rev().take(margin).last().map_or(prefix.len(), |(i, _)| i);
    (text[start..].chars().take(PASSAGE_CHARS.max(length)).collect(), chunk)
}
