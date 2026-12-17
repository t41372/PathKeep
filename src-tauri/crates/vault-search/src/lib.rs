//! Responsibilities: Expose the search engine contract.
//! Not responsible for: Canonical data, normalization, UI, and cryptography.
//! Failure modes: Integration can accidentally depend on vault-core; the manifest and
//! workspace gates guard the boundary.

mod analyzer;
mod collector;
mod error;
mod filter;
mod index;
mod model;
mod near;
mod progress;
mod query;
mod schema;
mod statistics;

pub use collector::{Hit, RankCollector};
pub use error::{Error, Result};
pub use filter::{FilterPlan, Filters, ProfileScope, SortOrder};
pub use index::{RebuildProgress, SearchIndex};
pub use model::{Batch, Config, PageDocument, ProfileVisits, ReloadPolicy, TextField};
pub use progress::{
    Candidate, CountHandle, CountStep, Cursor, MatchHandle, MatchStep, PageHandle, PageStep,
    Progress, SearchSession, Summary,
};
pub use query::{Ast, PhraseTerm};
