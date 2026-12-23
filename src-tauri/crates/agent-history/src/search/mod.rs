//! Conversation index publication, strict CLI top results and cancellable screen streams.
//! Native interpretation belongs to the adapters. Search reads only archived content.

mod candidates;
mod catalog;
mod delivery;
mod evaluator;
mod evidence;
mod expression;
mod fast_find;
mod occurrences;
mod plan;
mod postings;
mod prune;
mod rank;
mod results;
pub use plan::Spelling;
mod publication;
mod queue;
mod spans;
mod spelling;
mod stream;
pub use stream::{Order, Role, ScreenQuery, SearchMode};
mod index;
mod initial;
pub(crate) use initial::InitialSearch;
mod query;
mod schema;
mod sync;
mod tokenizer;

use crate::Harness;
use serde::{Deserialize, Serialize};

/// The Records expression over authored events. Harness and project filters
/// are exact. A result limit bounds returned material, never the searched corpus.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchQuery {
    pub text: String,
    pub harness: Option<Harness>,
    pub project_path: Option<String>,
    pub limit: usize,
}

/// A matching native event, with a bounded plain-text excerpt from canonical data.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchHit {
    /// A title-only result targets the conversation header.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub title_hit: bool,
    #[serde(skip)]
    pub chunk: u32,
    pub session_id: String,
    #[serde(skip)]
    pub projection_id: i64,
    #[serde(skip)]
    pub conversation_id: String,
    pub ordinal: u64,
    pub text: String,
    pub score: f32,
    pub put_away: bool,
}

/// A page from the synchronized index. `total` counts all matches for the query.
/// `complete` reports archive-wide normalization coverage across current conversation
/// lines and their sources, independent of the query filters. An unread record can
/// make it false even when all indexed matches are returned. A stale index raises
/// `IndexBehind`. `next_cursor` is reserved and always absent.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchPage {
    /// Whole words that actually supplied a visible result, across all pages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spellings: Vec<Spelling>,
    pub items: Vec<SearchHit>,
    pub next_cursor: Option<String>,
    pub total: u64,
    pub complete: bool,
}

/// Reports durable synchronization, including whether derived state was rebuilt.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchSyncReport {
    pub indexed_events: u64,
    pub watermark: i64,
    pub rebuilt: bool,
}

impl crate::Archive {
    /// Observes the committed index watermark and current publication target for progress displays.
    /// Search performs its own currency checks before serving hits.
    pub fn index_lag(&self) -> crate::Result<crate::read_model::IndexLag> {
        let _job = self.jobs.enter(None)?;
        let indexed_through = match index::open(self) {
            Ok(opened) => Some(opened.watermark),
            Err(crate::Error::IndexBehind) => None,
            Err(error) => return Err(error),
        };
        Ok(crate::read_model::IndexLag { indexed_through, target: self.projection_generation()? })
    }
}

mod semantic_files;
pub use semantic_files::SemanticFiles;
