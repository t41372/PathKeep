//! Responsibilities: archives for search-group races and timing probes: visits seeded the way
//! an import leaves them, the Insights search rows and trails a navigation pass leaves, and
//! the browsing semantic index built from them the way the queue builds it.
//! Not responsible for: simulating inference or replacing production grouping and persistence.
//! Failure modes: measurements omit trail hydration, or tests read an index built another way.
//! Tests: search_group_snapshots_tests and the opt-in search_groups_bench probe.
use super::AiProviderRuntime;
use super::test_archive::{SeedVisit, build_seeded, seed_visits};
use crate::{AiProviderConfig, AiProviderPurpose, Vault};
use anyhow::Result;
use chrono::{NaiveDate, TimeZone};
use vault_store::{Db, Priority, params_owned as params};

/// The profile every probe visit and search belongs to.
pub(super) const PROFILE: &str = "chrome:probe";

pub(super) fn provider(model: &str) -> AiProviderRuntime {
    AiProviderRuntime {
        config: AiProviderConfig {
            id: "group-probe".into(),
            default_model: model.into(),
            enabled: true,
            purpose: AiProviderPurpose::Embedding,
            base_url: Some("http://127.0.0.1:1/v1".into()),
            ..Default::default()
        },
        api_key: None,
    }
}

/// Brings `provider`'s index up to date with the archive, or makes every vector again.
pub(super) fn index(
    vault: &Vault,
    provider: &AiProviderRuntime,
    dim: usize,
    rebuild: bool,
) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(build_seeded(vault, provider, dim, rebuild))?;
    Ok(())
}

/// The page a search opened.
pub(super) fn landing(search: usize) -> String {
    format!("https://example.com/{search}")
}

/// Visit ids of `month`'s search `search`: the results page, then the page it opened.
pub(super) fn visit_ids(count: usize, month: usize, search: usize) -> (i64, i64) {
    let id = ((month - 1) * count + search) as i64 * 2 + 1;
    (id, id + 1)
}

/// `count` searches in each of `months` months of 2025, each opening its own landing page,
/// with the Insights rows and trails a navigation pass leaves, and the index of all of it.
pub(super) fn seed(
    vault: &Vault,
    count: usize,
    months: usize,
    dim: usize,
) -> Result<AiProviderRuntime> {
    let provider = provider("model");
    let mut visits = Vec::new();
    let mut records = Vec::new();
    for month in 1..=months {
        let first = NaiveDate::from_ymd_opt(2025, month as u32, 1).unwrap();
        for i in 0..count {
            let day = first + chrono::Duration::days((i % 28) as i64);
            let time = chrono_tz::UTC
                .from_utc_datetime(&day.and_hms_opt(12, 0, 0).unwrap())
                .timestamp_millis()
                + (i / 28) as i64 * 60_000;
            let (search, opened) = visit_ids(count, month, i);
            let results = format!("https://www.google.com/search?q=query+{i}");
            let title = format!("query {i} - Google Search");
            visits.push(SeedVisit::unix_ms(search, PROFILE, &results, Some(&title), time));
            visits.push(SeedVisit::unix_ms(
                opened,
                PROFILE,
                &landing(i),
                Some("Probe"),
                time + 1000,
            ));
            records.push((search, opened, time, i, format!("trail:{month}:{i}")));
        }
    }
    seed_visits(vault, visits);
    vault.write(Db::Intelligence, Priority::Batch, move |s| {
        s.execute(
            "INSERT INTO intelligence_generations(profile_id,navigation,time_zone) VALUES(?1,1,'UTC')",
            params![PROFILE],
        )?;
        let mut event = s.prepare("INSERT INTO search_events_rows(generation,visit_id,profile_id,search_engine,raw_query,normalized_query,trail_id,computed_at,visit_time_ms) VALUES(1,?1,?2,'google',?3,?3,?4,'now',?5)")?;
        let mut member = s.prepare("INSERT INTO search_trail_members_rows(generation,trail_id,profile_id,visit_id,ordinal,role) VALUES(1,?1,?2,?3,1,'landing')")?;
        for (search, opened, time, i, trail) in records {
            event.execute(params![search, PROFILE, format!("query {i}"), trail.as_str(), time])?;
            member.execute(params![trail, PROFILE, opened])?;
        }
        Ok(())
    })?;
    index(vault, &provider, dim, false)?;
    Ok(provider)
}
