//! Strict-current record pages for CLI, Ask, verification and MCP. Selection
//! uses the screen plan, but a page is a set of records, not root cards.
#[cfg(test)]
#[path = "state_tests.rs"]
mod state_tests;

use super::{
    ScreenQuery, SearchHit, SearchPage, SearchQuery, candidates,
    expression::{Expression, Match},
    index,
    rank::{Proof, Rank},
    schema::EventDocument,
    spelling::Retries,
};
use crate::{Archive, Error, Result, chats::passages::PASSAGE_CHARS};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
    sync::Arc,
};
use vault_store::Db;

struct Source {
    id: String,
    conversation: String,
    version: String,
    put_away: bool,
    activity: Option<i64>,
    constraint: Option<Arc<Proof>>,
    title: Option<String>,
}
struct Scope {
    sources: HashMap<i64, Source>,
    titles: HashMap<String, (String, Proof)>,
}

/// Total order, independent of segment order and the number of repetitions.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    rank: Rank,
    activity: Option<i64>,
    ordinal: i64,
    projection: i64,
}

/// Only the page prefix needs storage. Spelling evidence covers the whole
/// eligible result, including records on later pages.
#[derive(Default)]
struct Page {
    top: BinaryHeap<Reverse<Place>>,
    total: u64,
    keep: usize,
    proof: Proof,
}
impl Page {
    fn note(&mut self, projection: i64, source: &Source, ordinal: i64, proof: &Proof, title: bool) {
        self.total += 1;
        self.proof.include(proof);
        if let Some(condition) = &source.constraint {
            self.proof.used.extend(condition.used.iter().cloned());
        }
        let rank = Rank {
            exact: proof.exact && source.constraint.as_ref().is_none_or(|c| c.exact),
            title,
        };
        self.top.push(Reverse(Place { rank, activity: source.activity, ordinal, projection }));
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
        let reader: tantivy::IndexReader = index::checked(
            opened.index.reader_builder().reload_policy(tantivy::ReloadPolicy::Manual).try_into(),
            &opened.directory,
        )?;
        let searcher = reader.searcher();
        let attempt =
            |expr: &Expression| self.record_page(query, offset, expr, q, &opened, &searcher);
        let (mut page, mut title_matched) = attempt(expr)?;
        if page.total == 0
            && !title_matched
            && let Some(mut retries) = Retries::new(self, expr)?
        {
            for distance in 1..=2 {
                let Some(changes) =
                    retries.expand(&opened, &searcher, &q.roles, distance, || Ok(()))?
                else {
                    continue;
                };
                let retry = Expression::parse(&query.text, changes)?;
                (page, title_matched) = attempt(&retry)?;
                if page.total > 0 || title_matched {
                    break;
                }
            }
        }
        if self.projection_generation()? != target {
            return Err(Error::IndexBehind);
        }
        Ok(page)
    }

    /// A title can prevent a spelling retry without adding a duplicate
    /// passage. Only explicit title-only searches count titles as results.
    fn record_page(
        &self,
        query: &SearchQuery,
        offset: usize,
        expr: &Expression,
        q: &ScreenQuery,
        opened: &index::Opened,
        searcher: &tantivy::Searcher,
    ) -> Result<(SearchPage, bool)> {
        let cancel = Default::default();
        let Scope { sources, mut titles } = self.record_scope(query, q, opened.watermark, expr)?;
        let title_only = expr.body.empty();
        if !title_only {
            for source in sources.values() {
                if let Some(text) = source.title.as_deref() {
                    let (matches, proof) = expr.body.evaluate(&[(0, text)], &cancel)?;
                    if let Some(hit) = matches.first() {
                        titles.insert(source.conversation.clone(), (excerpt(text, hit).0, proof));
                    }
                }
            }
        }
        #[cfg(test)]
        state_tests::after_filter();
        let mut page = Page { keep: offset.saturating_add(query.limit), ..Default::default() };
        let read = |record: &EventDocument| {
            expr.body.evaluate(
                &record
                    .parts
                    .iter()
                    .enumerate()
                    .map(|(i, p)| (i, p.text.as_str()))
                    .collect::<Vec<_>>(),
                &cancel,
            )
        };
        if !title_only {
            let mut note = |projection: i64, ordinal: i64, proof: &Proof| {
                if let Some(source) = sources.get(&projection) {
                    let title = titles.get(&source.conversation);
                    page.note(projection, source, ordinal, proof, title.is_some());
                    if let Some((_, matched)) = title {
                        page.proof.used.extend(matched.used.iter().cloned());
                    }
                }
            };
            if expr.body.is_regex() || expr.body.plan.needs_source() {
                for (&projection, source) in &sources {
                    self.visit_search_records(
                        &source.version,
                        None,
                        &Default::default(),
                        |record| {
                            let (hits, proof) = read(&record)?;
                            if !hits.is_empty() {
                                note(projection, record.ordinal, &proof);
                            }
                            Ok(())
                        },
                    )?;
                }
            } else {
                candidates::records(
                    opened,
                    searcher,
                    &expr.body,
                    &q.roles,
                    &cancel,
                    || Ok(()),
                    |projection, p, proof| {
                        note(projection, p.ordinal, proof);
                        Ok(())
                    },
                )?;
            }
        }
        if title_only {
            for (&projection, source) in &sources {
                if source.title.is_some()
                    && let Some((_, proof)) = titles.get(&source.conversation)
                {
                    page.note(projection, source, 0, proof, true);
                }
            }
        }
        let _pin = self.jobs.pin_publication()?;
        let mut items = vec![];
        for Reverse(Place { rank, projection, ordinal, .. }) in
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
                    score: rank.score(),
                    title_hit: title_only,
                })
            };
            if title_only {
                push(titles[&source.conversation].0.clone(), 0);
                continue;
            }
            self.visit_search_records(
                &source.version,
                Some(&[ordinal]),
                &Default::default(),
                |record| {
                    let (matches, proof) = read(&record)?;
                    debug_assert_eq!(
                        proof.exact && source.constraint.as_ref().is_none_or(|c| c.exact),
                        rank.exact
                    );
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
        Ok((
            SearchPage {
                items,
                next_cursor: None,
                total: page.total,
                complete,
                spellings: page.proof.changes(),
            },
            !titles.is_empty(),
        ))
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
        let mut eligible = HashMap::new();
        let mut titles = HashMap::new();
        let cancel = Default::default();
        if root_filter {
            let mut catalog = self.search_catalog(q, target, &expr.understood)?;
            while let Some(batch) = catalog.next(self)? {
                for root in batch.roots {
                    let text = root.title.as_deref().unwrap_or_default();
                    let (hits, proof) = expr.title.evaluate(&[(0, text)], &cancel)?;
                    if !expr.title.empty() && hits.is_empty() {
                        continue;
                    }
                    let condition = if expr.body.empty()
                        && let Some(hit) = hits.first()
                    {
                        titles.insert(root.id.clone(), (excerpt(text, hit).0, proof));
                        None
                    } else if !hits.is_empty() {
                        Some(Arc::new(proof))
                    } else {
                        None
                    };
                    let mut family = vec![root.id.as_str()];
                    while let Some(id) = family.pop() {
                        eligible.insert(id.to_string(), condition.clone());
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
            "SELECT m.projection_id,m.id,m.conversation_id,v.token,coalesce(u.put_away,0),s.last_activity,
                CASE WHEN m.conversation_current=1 THEN coalesce(u.title,s.title) END
            FROM ah_sessions m JOIN ah_reader_version v ON v.attempt=m.projection_id
                AND v.source=m.id AND v.state='published'
            LEFT JOIN ah_chat_summary s ON s.id=m.conversation_id AND s.live=1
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
                if !root_filter || eligible.contains_key(&conversation) {
                    let source = Source {
                        id: r.get(1)?,
                        constraint: eligible.get(&conversation).cloned().flatten(),
                        conversation,
                        version: r.get(3)?,
                        put_away: r.get::<i64>(4)? != 0,
                        activity: r.get(5)?,
                        title: r.get(6)?,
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
