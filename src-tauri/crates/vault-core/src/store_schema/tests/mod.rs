//! Responsibilities: refuse a newer schema version, and seed full-column rows in every database
//! for the maintenance round trips.
//! Not responsible for: mocking Turso, reusing migration SQL as expectations or query ports.
//! Failure modes: an older app writing to a newer schema, a maintenance step losing a table.
mod agent;
mod archive;
mod embedding_rows;
mod intelligence;
mod killed_upgrade;
mod lineage;
mod quit_tracking;
mod source_evidence;

use std::{num::NonZeroUsize, path::Path};
use vault_store::{Config, Db, Error, Migration, Priority, Session, Store};

struct Fixture {
    table: &'static str,
    columns: &'static str,
    values: &'static str,
}
struct Catalog {
    db: Db,
    rows: &'static [Fixture],
}
const CATALOGS: &[Catalog] = &[
    Catalog { db: Db::Archive, rows: archive::ROWS },
    Catalog { db: Db::SourceEvidence, rows: source_evidence::ROWS },
    Catalog { db: Db::Intelligence, rows: intelligence::ROWS },
    Catalog { db: Db::Agent, rows: agent::ROWS },
];
const KEYS: [Option<[u8; 32]>; 2] = [None, Some([0x5a; 32])];

fn config(root: &Path, key: Option<[u8; 32]>) -> Config {
    let mut config = Config::new(root);
    config.keys = [key; Db::COUNT];
    config.readers_per_database = NonZeroUsize::new(1).unwrap();
    config.migrations = super::migration_registry();
    config
}
fn seed(tx: &Session<'_>, rows: &[Fixture]) -> vault_store::Result<()> {
    for row in rows {
        tx.execute(
            &format!("INSERT INTO {} ({}) VALUES ({})", row.table, row.columns, row.values),
            (),
        )?;
    }
    Ok(())
}

/// Reuse independent full-column fixtures when proving maintenance preserves tables.
pub(crate) fn seed_maintenance(vault: &crate::Vault) {
    for catalog in CATALOGS {
        vault.store().write(catalog.db, Priority::Batch, move |s| seed(s, catalog.rows)).unwrap();
    }
}

pub(crate) fn maintenance_rows(
    vault: &crate::Vault,
    databases: &[Db],
) -> Vec<(String, Vec<Vec<vault_store::Value>>)> {
    let mut result = Vec::new();
    for catalog in CATALOGS.iter().filter(|c| databases.contains(&c.db)) {
        for fixture in catalog.rows {
            if fixture.table == "search_outbox" {
                continue;
            }
            let sql = format!("SELECT {} FROM {} ORDER BY rowid", fixture.columns, fixture.table);
            let rows = vault
                .store()
                .read(catalog.db, move |s| {
                    s.query(&sql, (), |r| {
                        (0..r.column_count()).map(|i| r.get_value(i).map_err(Into::into)).collect()
                    })
                })
                .unwrap();
            result.push((format!("{:?}.{}", catalog.db, fixture.table), rows));
        }
    }
    result
}

#[test]
fn newer_versions_are_refused() {
    for key in KEYS {
        for db in Db::ALL {
            let root = tempfile::tempdir().unwrap();
            drop(Store::open(config(root.path(), key)).unwrap());
            // One past this build's newest migration, whatever that is: a fixed number goes
            // stale once a database's history passes it.
            let supported_version = crate::store_schema::schema_version(db);
            let newer = supported_version + 1;
            let mut future = config(root.path(), key);
            future.migrations.register(
                db,
                vec![Migration::sql(newer, "CREATE TABLE future_marker(id INTEGER PRIMARY KEY)")],
            );
            drop(Store::open(future).unwrap());
            assert!(matches!(
                Store::open(config(root.path(), key)),
                Err(Error::SchemaTooNew { db: found_db, found, supported })
                    if found_db == db && found == newer && supported == supported_version
            ));
        }
    }
}

#[test]
fn released_schemas_refuse_upgraded_files_and_handoff_writes_survive_rejoin() {
    for key in KEYS {
        let root = tempfile::tempdir().unwrap();
        let previous = || {
            let mut c = config(root.path(), key);
            let mut steps = vec![super::archive::migration()];
            steps.extend(super::backup_identity::archive());
            c.migrations.register(Db::Archive, steps);
            c.migrations.register(
                Db::Intelligence,
                vec![super::intelligence::migration(), super::intelligence_lineage::migration()],
            );
            c
        };
        let current = || config(root.path(), key);
        drop(Store::open(current()).unwrap());
        assert!(matches!(
            Store::open(previous()),
            Err(Error::SchemaTooNew { db: Db::Archive, found: 25, supported: 23 })
        ));
        let mut last_dev = current();
        last_dev.migrations.register(
            Db::Intelligence,
            vec![super::intelligence::migration(), super::intelligence_lineage::migration()],
        );
        assert!(matches!(
            Store::open(last_dev),
            Err(Error::SchemaTooNew { db: Db::Intelligence, found: 6, supported: 2 })
        ));
        let store = Store::open(current()).unwrap();
        current().migrations.revert_to(&store, Db::Archive, 23).unwrap();
        current().migrations.revert_to(&store, Db::Intelligence, 2).unwrap();
        store.close().unwrap();
        let old = Store::open(previous()).unwrap();
        old.write(Db::Archive, Priority::Interactive, |s| {
            s.execute("INSERT INTO pages(id,url,canonical_url) VALUES(1,'example','example')", ())?;
            s.execute("INSERT INTO search_outbox(page_id,change) VALUES(1,'upsert')", ())?;
            s.execute("DELETE FROM search_outbox", ())?;
            Ok(())
        })
        .unwrap();
        old.close().unwrap();
        let reopened = Store::open(current()).unwrap();
        let stamp = reopened
            .read(Db::Archive, |s| {
                s.query_one("SELECT last_seq FROM search_page_changes WHERE page_id=1", (), |r| {
                    Ok(r.get::<i64>(0)?)
                })
            })
            .unwrap();
        assert_eq!(stamp, 1);
    }
}

#[test]
fn the_enrichment_feed_numbers_what_was_stored_and_names_its_database() {
    let origin = |store: &Store| {
        store
            .read(Db::Intelligence, |s| {
                s.query_one("SELECT origin FROM enrichment_feed", (), |r| Ok(r.get::<String>(0)?))
            })
            .unwrap()
    };
    for key in KEYS {
        let root = tempfile::tempdir().unwrap();
        let mut before = config(root.path(), key);
        // The steps before the feed: versions 1, 2 and 4.
        let mut steps = super::migrations(Db::Intelligence);
        steps.truncate(3);
        before.migrations.register(Db::Intelligence, steps);
        let store = Store::open(before).unwrap();
        store
            .write(Db::Intelligence, Priority::Interactive, |s| {
                for (id, url, source) in [(3, "a", "html"), (5, "b", "html"), (7, "a", "repo")] {
                    s.execute(
                        &format!(
                            "INSERT INTO page_content_enrichments(id,canonical_url,content_source,
                             fetch_status,fetched_at,snippet_json,extraction_json,pipeline_version)
                             VALUES({id},'{url}','{source}','success','now','[]','{{}}','1')"
                        ),
                        (),
                    )?;
                }
                Ok(())
            })
            .unwrap();
        store.close().unwrap();

        let store = Store::open(config(root.path(), key)).unwrap();
        let feed = store
            .read(Db::Intelligence, |s| {
                s.query(
                    "SELECT canonical_url,last_seq FROM enrichment_changes ORDER BY canonical_url",
                    (),
                    |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?)),
                )
            })
            .unwrap();
        assert_eq!(feed, [("a".to_owned(), 7), ("b".to_owned(), 5)], "each page's newest row");
        let ours = origin(&store);
        assert!(ours.len() == 32 && ours.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        store.close().unwrap();
        let other = tempfile::tempdir().unwrap();
        let fresh = Store::open(config(other.path(), key)).unwrap();
        assert_ne!(origin(&fresh), ours, "each database draws its own origin");
        fresh.close().unwrap();
    }
}
