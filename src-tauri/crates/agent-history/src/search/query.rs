//! Responsibilities: execute literal term queries and fetch bounded canonical excerpts.
//! Not responsible for: index creation, repairs, conversation flattening or UI rendering.
//! Both watermark checks are necessary: publication can change while Tantivy is reading.

#[cfg(test)]
#[path = "state_tests.rs"]
mod state_tests;

use super::{SearchHit, SearchPage, SearchQuery, index, schema, tokenizer};
use crate::{Archive, Error, Result};
use tantivy::collector::{Count, TopDocs};
use tantivy::query::{BooleanQuery, Occur, Query, TermQuery};
use tantivy::schema::{IndexRecordOption, Value};
use tantivy::{IndexReader, TantivyDocument, Term};
use vault_store::{Db, OptionalRow};

impl Archive {
    /// Searches the whole synchronized corpus. Terms are literal, case-insensitive
    /// and conjunctive; filters retain exact harness/project identity.
    pub fn search(&self, query: &SearchQuery) -> Result<SearchPage> {
        self.search_page(query, 0)
    }
    pub fn search_page(&self, query: &SearchQuery, offset: usize) -> Result<SearchPage> {
        self.initial_search.wait();
        let _job = self.jobs.enter(None)?;
        loop {
            let state = self.state_visibility()?;
            let page = self.search_current(query, offset)?;
            if self.state_visibility()? == state {
                return Ok(page);
            }
        }
    }

    fn search_current(&self, query: &SearchQuery, offset: usize) -> Result<SearchPage> {
        if query.limit == 0 || query.limit > 100 {
            return Err(Error::InvalidInput("search limit must be between 1 and 100".into()));
        }
        if query.text.len() > 4096 {
            return Err(Error::InvalidInput("search text must be at most 4096 bytes".into()));
        }
        let terms = tokenizer::query_terms(&query.text);
        if terms.is_empty() || terms.len() > 64 {
            return Err(Error::InvalidInput(
                "search requires between 1 and 64 distinct terms".into(),
            ));
        }
        let target = self.projection_generation()?;
        let opened = index::open(self)?;
        if opened.watermark != target {
            return Err(Error::IndexBehind);
        }
        let mut clauses: Vec<(Occur, Box<dyn Query>)> = terms
            .iter()
            .map(|term| {
                let fields = opened
                    .fields
                    .readable
                    .iter()
                    .map(|&field| {
                        let term = TermQuery::new(
                            Term::from_field_text(field, term),
                            IndexRecordOption::WithFreqs,
                        );
                        (Occur::Should, Box::new(term) as Box<dyn Query>)
                    })
                    .collect();
                (Occur::Must, Box::new(BooleanQuery::new(fields)) as Box<dyn Query>)
            })
            .collect();
        if let Some(harness) = query.harness {
            clauses.push(exact(opened.fields.harness, &harness.to_string()));
        }
        if let Some(project) = &query.project_path {
            clauses.push(exact(opened.fields.project, project));
        }
        let hidden_query = crate::query::parents::hidden_query();
        let hidden = self.store.read(Db::AgentHistoryReadModel, move |tx| {
            tx.query(
                &format!("SELECT id FROM ah_sessions WHERE conversation_id IN ({hidden_query})"),
                (),
                |row| Ok(row.get::<String>(0)?),
            )
        })?;
        if !hidden.is_empty() {
            let terms = hidden.into_iter().map(|id| {
                Term::from_field_text(opened.fields.session_id, &schema::exact_term(&id))
            });
            clauses.push((Occur::MustNot, Box::new(tantivy::query::TermSetQuery::new(terms))));
        }
        #[cfg(test)]
        state_tests::after_filter();
        let reader: IndexReader = index::checked(
            opened.index.reader_builder().reload_policy(tantivy::ReloadPolicy::Manual).try_into(),
            &opened.directory,
        )?;
        let searcher = reader.searcher();
        let expression = BooleanQuery::new(clauses);
        let (top, total) = if offset as u64 >= searcher.num_docs() {
            (Vec::new(), index::checked(searcher.search(&expression, &Count), &opened.directory)?)
        } else {
            index::checked(
                searcher.search(
                    &expression,
                    &(TopDocs::with_limit(query.limit).and_offset(offset).order_by_score(), Count),
                ),
                &opened.directory,
            )?
        };
        let _pin = self.jobs.pin_publication()?;
        let mut groups = std::collections::BTreeMap::<i64, Vec<(i64, usize, f32)>>::new();
        let mut items = vec![None; top.len()];
        for (i, (score, address)) in top.into_iter().enumerate() {
            let doc: TantivyDocument = index::checked(searcher.doc(address), &opened.directory)?;
            let number = |field| {
                doc.get_first(field)
                    .and_then(|v| v.as_u64())
                    .and_then(|v| i64::try_from(v).ok())
                    .ok_or(Error::IndexBehind)
            };
            groups.entry(number(opened.fields.projection_id)?).or_default().push((
                number(opened.fields.ordinal)?,
                i,
                score,
            ));
        }
        for (projection, mut hits) in groups {
            let (id,conversation,version,put_away)=self.store.read(Db::AgentHistoryReadModel, move|s| {
                s.query_one(
                    "SELECT s.id,s.conversation_id,v.token,coalesce(u.put_away,0)
                     FROM ah_reader_version v JOIN ah_sessions s ON s.id=v.source AND s.projection_id=v.attempt
                     LEFT JOIN ah_user_state u ON u.conversation_id=s.conversation_id
                     WHERE v.attempt=?1 AND v.state='published'",
                    [projection],|r|Ok((r.get::<String>(0)?,r.get::<String>(1)?,r.get::<String>(2)?,r.get::<i64>(3)?!=0))
                ).optional()
            })?.ok_or(Error::IndexBehind)?;
            hits.sort_by_key(|h| h.0);
            let wanted = hits.iter().map(|h| h.0).collect::<Vec<_>>();
            self.visit_search_records(&version, Some(&wanted), &Default::default(), |record| {
                let at = wanted.binary_search(&record.ordinal).map_err(|_| Error::IndexBehind)?;
                let (_, slot, score) = hits[at];
                let (text, chunk) = excerpt(&record.parts, &terms).ok_or(Error::IndexBehind)?;
                items[slot] = Some(SearchHit {
                    chunk,
                    session_id: id.clone(),
                    conversation_id: conversation.clone(),
                    projection_id: projection,
                    ordinal: record.ordinal as u64,
                    text,
                    score,
                    put_away,
                });
                Ok(())
            })?;
        }
        let items = items.into_iter().collect::<Option<Vec<_>>>().ok_or(Error::IndexBehind)?;
        let complete = self.search_coverage()?;
        if self.projection_generation()? != target {
            return Err(Error::IndexBehind);
        }
        Ok(SearchPage { items, next_cursor: None, total: total as u64, complete })
    }

    fn search_coverage(&self) -> Result<bool> {
        Ok(self.normalization_complete()? && !self.store.read(Db::AgentHistoryReadModel, |s|s.query_one(
            "SELECT EXISTS(SELECT 1 FROM ah_projection_work) OR EXISTS(SELECT 1 FROM ah_reader_head WHERE awaiting_rebuild=1)",(),|r|Ok(r.get::<i64>(0)?!=0)))?)
    }
}

fn exact(field: tantivy::schema::Field, value: &str) -> (Occur, Box<dyn Query>) {
    (
        Occur::Must,
        Box::new(TermQuery::new(
            Term::from_field_text(field, &schema::exact_term(value)),
            IndexRecordOption::Basic,
        )),
    )
}

fn excerpt(parts: &[super::expression::Part], terms: &[String]) -> Option<(String, u32)> {
    let mut chunks = 0;
    use tantivy::tokenizer::{TokenStream, Tokenizer};
    for part in parts {
        let mut analyzer = tokenizer::HistoryTokenizer;
        let mut tokens = analyzer.token_stream(&part.text);
        while tokens.advance() {
            let t = tokens.token();
            if terms.contains(&t.text) {
                let start =
                    part.text[..t.offset_from].char_indices().rev().nth(119).map_or(0, |(i, _)| i);
                return Some((
                    part.text[start..].chars().take(480).collect(),
                    (chunks
                        + part.text[..t.offset_from].chars().count()
                            / crate::chats::passages::PASSAGE_CHARS) as u32,
                ));
            }
        }
        chunks += part.text.chars().count().div_ceil(crate::chats::passages::PASSAGE_CHARS);
    }
    None
}
