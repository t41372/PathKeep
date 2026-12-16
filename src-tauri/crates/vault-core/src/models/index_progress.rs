//! Responsibilities: where an index build is, as the job running it shows it: the phase, an
//! exact count of pages in it when it reads pages, and the vectors made so far.
//! Not responsible for: keeping it (the job queue) or estimating time across phases.
use serde::{Deserialize, Serialize};

/// What an index build is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IndexBuildPhase {
    /// Reading every page.
    Pages,
    /// Reading the pages that changed since the index last read them.
    Changes,
    /// Making vectors for keyword searches.
    Searches,
    /// Merging the index's pieces.
    Merging,
    /// Queued, or opening the index. A phase a newer version wrote reads as this one (serde
    /// takes it only on the last variant).
    #[default]
    #[serde(other)]
    Planning,
}

/// Both index screens show this: the count is of pages, and only the phases that read pages
/// have one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexBuildProgress {
    pub phase: IndexBuildPhase,
    /// Pages read in this phase.
    pub done: u64,
    /// Pages the phase reads, when it reads pages.
    pub total: Option<u64>,
    /// Vectors the embedding service made in this build so far.
    pub made: u64,
}
