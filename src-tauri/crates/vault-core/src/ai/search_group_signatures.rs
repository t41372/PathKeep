//! Responsibilities: cheap invalidation of search-group windows and stable input identities.
//! Not responsible for: linkage, snapshot publication, or marking data dirty with separate flags.
//! Failure modes: undo, search-rule rebuilds, same-model rebuilds, or a publication that changed
//! only which pages read which vectors go unseen.
//! Tests: search_group_snapshots_tests; grouping digests the actual inputs after this guard moves.
use super::page_vectors::Serving;
use crate::intelligence::{
    InsightsZone, incremental::load_archive_delta_signature,
    intelligence_overview_snapshot::load_search_rule_signature,
};
use anyhow::Result;
use serde::Serialize;
use vault_store::{Session, params_owned as params};

/// Version 2 reads the browsing index's publications, one for pages and searches alike.
const RULE_VERSION: u32 = 2;

#[derive(Clone, Serialize)]
pub(super) struct Identity {
    version: u32,
    zone: String,
    /// The cheap guard holds the publication's stamp, the digest the vectors' lineage.
    index: String,
}

/// The cheap guard's: every publication moves it, so the month is read again.
pub(super) fn identity(serving: &Serving, zone: &str) -> Identity {
    Identity { version: RULE_VERSION, zone: zone.into(), index: serving.stamp() }
}

/// The digest's: the vectors' lineage. An update that changed only other pages publishes
/// again yet keeps every unchanged month's grouping; a rebuild or another model makes the
/// vectors again, and every month is grouped again.
pub(super) fn grouping_identity(serving: &Serving, zone: &str) -> Identity {
    Identity { version: RULE_VERSION, zone: zone.into(), index: serving.generation.lineage.clone() }
}

/// The index inputs, captured from the publication before a database session opens.
#[derive(Serialize)]
pub(super) struct Files {
    identity: Identity,
    vectors: u64,
    searches: u64,
}
pub(super) fn files(serving: &Serving) -> Files {
    Files {
        identity: identity(serving, ""),
        vectors: serving.generation.vectors,
        searches: serving.generation.queries,
    }
}

/// Counts/maxima seek the month; this function performs only database work.
pub(super) fn cheap(
    session: &Session<'_>,
    files: &Files,
    range: &crate::DateRange,
) -> Result<String> {
    let zone = InsightsZone::for_reading(session)?;
    let bounds = zone.range_bounds(range)?;
    let generations = session.query(
        "SELECT profile_id,navigation FROM intelligence_generations ORDER BY profile_id",
        (),
        |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?)),
    )?;
    let events = session.query_one(
        "SELECT COUNT(*),COALESCE(MAX(e.visit_id),0) FROM search_events_rows e INDEXED BY idx_search_events_kind_time
         CROSS JOIN intelligence_generations g ON g.profile_id=e.profile_id AND g.navigation=e.generation
         WHERE e.query_kind='keyword' AND e.visit_time_ms>=?1 AND e.visit_time_ms<?2",
        params![bounds.0,bounds.1], |r| Ok((r.get::<i64>(0)?,r.get::<i64>(1)?)))?;
    // Keep aggregation in one statement. A materialized set of month trails drives primary-key
    // member seeks; no per-trail command round trips and no scan of other months' members.
    let members = session.query_one(
        "WITH trails AS MATERIALIZED (
           SELECT DISTINCT e.profile_id,e.generation,e.trail_id FROM search_events_rows e INDEXED BY idx_search_events_kind_time
           CROSS JOIN intelligence_generations g ON g.profile_id=e.profile_id AND g.navigation=e.generation
           WHERE e.query_kind='keyword' AND e.visit_time_ms>=?1 AND e.visit_time_ms<?2 AND e.trail_id IS NOT NULL
         ) SELECT COUNT(*),COALESCE(MAX(m.visit_id),0) FROM trails t
         CROSS JOIN search_trail_members_rows m ON m.generation=t.generation AND m.trail_id=t.trail_id AND m.profile_id=t.profile_id",
        params![bounds.0,bounds.1], |r| Ok((r.get::<i64>(0)?,r.get::<i64>(1)?)))?;
    // The publication's stamp also rejects a reader racing publication at unchanged counts.
    Ok(crate::utils::sha256_hex(&serde_json::to_vec(&(
        Identity { zone: zone.name().into(), ..files.identity.clone() },
        &range.start,
        &range.end,
        generations,
        load_search_rule_signature(session)?,
        load_archive_delta_signature(session)?,
        events,
        members,
        files.vectors,
        files.searches,
    ))?))
}
