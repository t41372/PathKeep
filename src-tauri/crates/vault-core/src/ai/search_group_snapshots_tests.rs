//! Responsibilities: exercise publication races and input invalidation E2E cannot schedule.
//! Not responsible for: semantic quality or card rendering (semantic-index.spec.ts).
//! Failure modes written before implementation:
//! - A generation changes between reading a month and publishing it: reject the write.
//! - Two warmers race: a late writer must not replace a newer month's payload.
//! - Events/trail members change, including undo before Insights catches up: reread inputs.
//! - A rebuild or another model leaves old months: every month is grouped again.
//! - A page a month's trails opened reads another vector: group that month again; when it
//!   reads its earlier vector again, the earlier grouping is right again.
//! - Search rules or zone change without visits: never reuse the previous interpretation.
//! - An update that changed only other months' pages, or nothing: retain an equal digest.
//!
//! Tests: real persisted rows and a real index, controlled signatures at the publication
//! boundary.
use super::page_vectors::Serving;
use super::search_group_fixture::{PROFILE, index, seed, visit_ids};
use super::search_group_snapshots::*;
use super::test_archive::{SeedVisit, seed_visits};
use super::{AiProviderRuntime, search_group_signatures, search_groups};
use crate::Vault;
use vault_store::{CancelToken, Db, Priority, params_owned as params};

/// The probe: three searches a month in January to March 2025, vectors of four numbers.
const COUNT: usize = 3;
const DIM: usize = 4;

fn serving(vault: &Vault, provider: &AiProviderRuntime) -> Serving {
    Serving::for_provider(vault, provider, &CancelToken::new())
        .unwrap()
        .unwrap_or_else(|why| panic!("no serving index: {why}"))
}

fn fingerprint(vault: &Vault, provider: &AiProviderRuntime) -> Fingerprint {
    let serving = serving(vault, provider);
    let scope = SnapshotScope::month("2025-03").unwrap();
    let (files, range) = (search_group_signatures::files(&serving), scope.range.clone());
    let cheap = vault
        .read(Db::Intelligence, move |s| search_group_signatures::cheap(s, &files, &range))
        .unwrap();
    let zone =
        vault.read(Db::Intelligence, crate::intelligence::InsightsZone::for_reading).unwrap();
    let bounds = zone.range_bounds(&scope.range).unwrap();
    let input = search_groups::prepare(vault, &serving, bounds, zone, None, None).unwrap();
    Fingerprint { cheap, digest: input.digest }
}

/// Changes url row `url`'s title and numbers its page in the change feed, as an import does.
fn retitle(vault: &Vault, url: i64, title: &str) {
    let title = title.to_owned();
    vault
        .write(Db::Archive, Priority::Batch, move |s| {
            s.execute("UPDATE urls SET title=?2 WHERE id=?1", params![url, title])?;
            let page = s.query_one("SELECT page_id FROM urls WHERE id=?1", [url], |r| {
                Ok(r.get::<i64>(0)?)
            })?;
            Ok(crate::archive::search_documents::refresh(s, page)?)
        })
        .unwrap();
}

#[test]
fn a_late_month_cannot_replace_a_new_generation_or_another_pass() {
    let vault = Vault::open_temp().unwrap();
    let provider = seed(&vault, COUNT, 3, DIM).unwrap();
    let scope = SnapshotScope::month("2025-03").unwrap();
    let old = fingerprint(&vault, &provider);
    vault
        .write(Db::Intelligence, Priority::Batch, |s| {
            s.execute("UPDATE search_events_rows SET generation=2", ())?;
            s.execute("UPDATE search_trail_members_rows SET generation=2", ())?;
            s.execute("UPDATE intelligence_generations SET navigation=2", ())?;
            Ok(())
        })
        .unwrap();
    let new = fingerprint(&vault, &provider);
    assert_ne!(old.cheap, new.cheap);
    assert_eq!(old.digest, new.digest, "an unchanged generation must not rerun linkage");
    let (scope_copy, saved) = (scope.clone(), new.clone());
    vault
        .write(Db::Intelligence, Priority::Batch, move |s| {
            save(s, &scope_copy, &saved, &MonthGroups::default())
        })
        .unwrap();
    let files = search_group_signatures::files(&serving(&vault, &provider));
    let range = scope.range.clone();
    assert!(
        !publish_if_current(&vault, &scope, &old, &MonthGroups::default(), move |s| {
            search_group_signatures::cheap(s, &files, &range)
        })
        .unwrap()
    );
    assert_eq!(load(&vault, &scope).unwrap().unwrap().fingerprint, new);
}

#[test]
fn a_month_is_grouped_again_exactly_when_what_it_reads_changed() {
    let vault = Vault::open_temp().unwrap();
    let provider = seed(&vault, COUNT, 3, DIM).unwrap();
    let initial = fingerprint(&vault, &provider);

    // An update with nothing to do publishes nothing, so no month is grouped again. It is a run
    // of its own, which moves the archive's runs and so the cheap guard: the queue asks for no
    // such update after a backup that brought nothing.
    let stamp = serving(&vault, &provider).stamp();
    index(&vault, &provider, DIM, false).unwrap();
    assert_eq!(serving(&vault, &provider).stamp(), stamp, "an update with nothing new publishes");
    let unchanged = fingerprint(&vault, &provider);
    assert_eq!(unchanged.digest, initial.digest, "an update with nothing new regroups");
    let initial = unchanged;

    // January gets a page March's trails never opened: the index publishes again.
    seed_visits(
        &vault,
        vec![SeedVisit::unix_ms(
            1_000,
            PROFILE,
            "https://example.com/january-only",
            Some("January only"),
            1_736_000_000_000,
        )],
    );
    index(&vault, &provider, DIM, false).unwrap();
    let elsewhere = fingerprint(&vault, &provider);
    assert!(needs_read(Some(&initial), &elsewhere.cheap), "the publication moved");
    assert!(!needs_group(Some(&initial), &elsewhere.digest), "March reads nothing new");

    // A page March's first search opened gets another text, so another vector.
    let (_, opened) = visit_ids(COUNT, 3, 0);
    retitle(&vault, opened, "Probe, renamed");
    index(&vault, &provider, DIM, false).unwrap();
    let renamed = fingerprint(&vault, &provider);
    assert!(needs_read(Some(&elsewhere), &renamed.cheap));
    assert!(needs_group(Some(&elsewhere), &renamed.digest), "the opened page reads a new vector");
    // Its old title back: the text January's and February's visits to that page still read,
    // so no vector is made, and the earlier grouping is right again.
    retitle(&vault, opened, "Probe");
    index(&vault, &provider, DIM, false).unwrap();
    let restored = fingerprint(&vault, &provider);
    assert!(needs_read(Some(&renamed), &restored.cheap));
    assert_eq!(restored.digest, elsewhere.digest, "the same vectors as before the rename");

    // Undo before Insights catches up: the old navigation generation still serves.
    let (search, _) = visit_ids(COUNT, 3, 1);
    vault.write(Db::Archive,Priority::Batch,move |s| {
        s.execute("UPDATE visits SET reverted_at='undone' WHERE id=?1",[search])?;
        s.execute("INSERT INTO runs(run_type,trigger,started_at,timezone,status,profile_scope_json,warnings_json,stats_json,due_only) VALUES('undo','test','','UTC','success','[]','[]','{}',0)",())?;
        let page = s.query_one("SELECT page_id FROM urls WHERE id=?1", [search], |r| Ok(r.get::<i64>(0)?))?;
        Ok(crate::archive::search_documents::refresh(s, page)?)
    }).unwrap();
    let undone = fingerprint(&vault, &provider);
    assert_ne!(restored.cheap, undone.cheap);
    assert_ne!(restored.digest, undone.digest);
    index(&vault, &provider, DIM, false).unwrap();
    let undone = fingerprint(&vault, &provider);

    // A search-rule edit with unchanged events: read again, the same digest.
    vault
        .write(Db::Intelligence, Priority::Batch, |s| {
            s.execute("INSERT INTO search_engine_rules(rule_id,engine_id,display_name,host_pattern,query_param_key,created_at,updated_at) VALUES('test','test','Test','example.com','q','',?1)", params!["changed-rule"])?;
            Ok(())
        })
        .unwrap();
    let rules = fingerprint(&vault, &provider);
    assert_ne!(undone.cheap, rules.cheap);
    assert_eq!(undone.digest, rules.digest);

    // A rebuild makes every vector again: every month is grouped again.
    index(&vault, &provider, DIM, true).unwrap();
    let rebuilt = fingerprint(&vault, &provider);
    assert_ne!(rules.cheap, rebuilt.cheap);
    assert_ne!(rules.digest, rebuilt.digest);

    // Another model with the same dimensions, texts and counts inherits no month.
    let other = super::search_group_fixture::provider("other-model");
    index(&vault, &other, DIM, false).unwrap();
    let switched = fingerprint(&vault, &other);
    assert_ne!(rebuilt.cheap, switched.cheap);
    assert_ne!(rebuilt.digest, switched.digest);

    // A published search-rule rebuild can replace an old spelling without changing event count
    // or maximum visit id. Generation is therefore part of the cheap guard, not just those totals.
    let (changed, _) = visit_ids(COUNT, 3, 2);
    vault.write(Db::Intelligence,Priority::Batch,move |s| {
        s.execute("UPDATE search_events_rows SET generation=2,normalized_query=CASE WHEN visit_id=?1 THEN 'changed wording' ELSE normalized_query END",[changed])?;
        s.execute("UPDATE search_trail_members_rows SET generation=2",())?;
        s.execute("UPDATE intelligence_generations SET navigation=2,time_zone='Asia/Taipei'",())?;
        Ok(())
    }).unwrap();
    let respelled = fingerprint(&vault, &other);
    assert_ne!(switched.cheap, respelled.cheap);
    assert_ne!(switched.digest, respelled.digest);
}
