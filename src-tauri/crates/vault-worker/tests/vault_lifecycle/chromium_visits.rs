//! Verify Chromium visits in backup, Insights and native evidence.
use super::support::Fixture;
use rusqlite::Connection;
use vault_store::{Db, Priority};

fn full_read(f: &Fixture) {
    f.vault()
        .store()
        .write(Db::Archive, Priority::Interactive, |s| {
            s.execute("UPDATE profile_watermarks SET last_full_scan_at=NULL", ())?;
            Ok(())
        })
        .unwrap();
}

#[test]
fn chromium_arrival_corrects_an_already_built_site() {
    let f = Fixture::new(false);
    f.create_browser();
    let source = Connection::open(f.browser()).unwrap();
    source
        .execute_batch(
            "ALTER TABLE visits ADD COLUMN opener_visit INTEGER;
        UPDATE urls SET url='https://www.google.com/search?q=maps' WHERE id=1;
        INSERT INTO urls VALUES(2,'https://docs.example.org/maps','Maps',1,0,13412822401000000,0);
        INSERT INTO visits(id,url,visit_time,from_visit,transition)
            VALUES(2,2,13412822401000000,0,0);",
        )
        .unwrap();
    assert_eq!(f.backup().run.unwrap().new_visits, 2);
    let v = f.vault();
    vault_core::run_core_intelligence(&v, &Default::default()).unwrap();
    let arrivals = || {
        v.store()
            .read(Db::Intelligence, |s| {
                s.query(
                    "SELECT kind,SUM(visit_count) FROM site_flows_rows
         WHERE generation IN (SELECT navigation FROM intelligence_generations)
           AND registrable_domain='example.org' GROUP BY kind",
                    (),
                    |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?)),
                )
            })
            .unwrap()
    };
    assert_eq!(arrivals(), [("direct".into(), 1)]);
    // The child receives its opener before the browser has that opener's row locally.
    source
        .execute_batch(
            "DELETE FROM visits WHERE id=1; UPDATE visits SET opener_visit=3 WHERE id=2;",
        )
        .unwrap();
    full_read(&f);
    assert_eq!(f.backup().run.unwrap().new_visits, 0);
    let jobs = v
        .store()
        .read(Db::Intelligence, |s| {
            s.query(
                "SELECT payload_json FROM intelligence_jobs
         WHERE job_type='full-rebuild' AND state='queued'",
                (),
                |r| Ok(r.get::<String>(0)?),
            )
        })
        .unwrap();
    assert_eq!(jobs.len(), 1);
    let job: serde_json::Value = serde_json::from_str(&jobs[0]).unwrap();
    let request: vault_core::CoreIntelligenceRebuildRequest =
        serde_json::from_value(job["request"].clone()).unwrap();
    assert!(request.full_rebuild);
    assert_eq!(request.profile_id.as_deref(), Some("chrome:Default"));
    vault_core::run_core_intelligence(&v, &request).unwrap();
    assert_eq!(arrivals(), [("link".into(), 1)]);
    let triggers = || {
        v.store()
            .read(Db::Intelligence, |s| {
                s.query_one(
                    "SELECT COUNT(*) FROM intelligence_job_triggers t
                     JOIN intelligence_jobs j ON j.id=t.job_id
                     WHERE j.job_type='full-rebuild'",
                    (),
                    |r| Ok(r.get::<i64>(0)?),
                )
            })
            .unwrap()
    };
    let before = triggers();
    // This is the already archived search visit, now numbered after its child.
    source
        .execute(
            "INSERT INTO visits(id,url,visit_time,from_visit,transition)
        VALUES(3,1,13412822400000000,0,1)",
            [],
        )
        .unwrap();
    full_read(&f);
    assert_eq!(f.backup().run.unwrap().new_visits, 0);
    let parent = v
        .store()
        .read(Db::Archive, |s| {
            s.query_one(
                "SELECT v.from_visit,p.source_visit_id FROM visits v
         LEFT JOIN visits p ON p.id=v.parent_visit_id
         WHERE v.source_visit_id='2'",
                (),
                |r| Ok((r.get::<i64>(0)?, r.get::<Option<String>>(1)?)),
            )
        })
        .unwrap();
    assert_eq!(parent, (3, Some("1".into())));
    assert_eq!(triggers(), before + 1, "resolving an archived arrival must refresh its profile");
    vault_core::run_core_intelligence(&v, &request).unwrap();
    assert_eq!(arrivals(), [("search".into(), 1)]);
    full_read(&f);
    f.backup();
    assert_eq!(triggers(), before + 1, "an unchanged arrival needs no rebuild");
}

#[test]
fn chromium_arrival_reads_older_visit_schemas() {
    let f = Fixture::new(false);
    f.create_browser();
    let source = Connection::open(f.browser()).unwrap();
    source
        .execute_batch(
            "ALTER TABLE visits DROP COLUMN app_id;
        ALTER TABLE visits DROP COLUMN is_known_to_sync;
        ALTER TABLE visits DROP COLUMN visited_link_id;",
        )
        .unwrap();
    assert_eq!(f.backup().run.unwrap().new_visits, 1);
}

#[test]
fn chromium_arrival_keeps_native_columns_and_sparse_source_once() {
    let f = Fixture::new(false);
    f.create_browser();
    let source = Connection::open(f.browser()).unwrap();
    source
        .execute_batch(
            "ALTER TABLE visits ADD COLUMN opener_visit INTEGER;
        ALTER TABLE visits ADD COLUMN originator_cache_guid TEXT;
        CREATE TABLE visit_source(id INTEGER PRIMARY KEY,source INTEGER NOT NULL);
        INSERT INTO visit_source VALUES(1,0);
        INSERT INTO visits(id,url,visit_time,from_visit,opener_visit,originator_cache_guid)
            VALUES(2,1,13412822401000000,0,1,'device-a');",
        )
        .unwrap();
    assert_eq!(f.backup().run.unwrap().new_visits, 2);
    let rows = || {
        f.vault()
            .store()
            .read(Db::SourceEvidence, |s| {
                s.query(
                    "SELECT parent_native_primary_key,payload_json FROM native_entities
         WHERE entity_kind='chromium-visit-row' ORDER BY native_primary_key",
                    (),
                    |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?)),
                )
            })
            .unwrap()
    };
    let before = rows();
    assert_eq!(before.len(), 2);
    let row = |i: usize| serde_json::from_str::<serde_json::Value>(&before[i].1).unwrap();
    assert_eq!(before[1].0, "1");
    assert_eq!(row(1)["url"], 1);
    assert_eq!(row(1)["page_url"], "https://lifecycle.example.test/page");
    assert_eq!(row(1)["page_title"], "pksearchelm");
    assert_eq!(row(1)["from_visit"], 0);
    assert_eq!(row(1)["opener_visit"], 1);
    assert_eq!(row(1)["originator_cache_guid"], "device-a");
    assert_eq!(row(0)["visit_source"], 0);
    assert_eq!(row(1)["visit_source"], 1);
    full_read(&f);
    assert_eq!(f.backup().run.unwrap().new_visits, 0);
    assert_eq!(rows(), before);
}
