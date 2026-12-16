//! Responsibilities: prove that Intelligence version 6 drops v0.5's per-visit semantic index rows
//! and that the handoff to PathKeep 0.5.0 gives them back as 0.5.0 makes them.
//! Not responsible for: the move of a v0.5 index's vectors, or the handoff's other steps
//! (`vault_lifecycle`).
//! Failure modes:
//! - the upgrade keeps the tables, so a large archive carries a row per visit that nothing reads;
//! - `ai_embedding_upgrade` goes with them, so no open, in this version or in 0.5.0, can read
//!   that version 2's move is done;
//! - a v0.4 archive's rows are dropped before version 2 has moved them, so its move fails;
//! - the handoff leaves a table or an index out, or makes one in another form, so 0.5.0's counts,
//!   reads and writes fail or plan differently;
//! - back from 0.5.0, the rows it wrote stay.
use super::*;

/// Full-column rows of both tables, as PathKeep 0.5.0 writes them.
const ROWS: &[Fixture] = &[
    Fixture {
        table: "ai_embeddings",
        columns: "id, history_id, profile_id, url, title, domain, visited_at, content_hash, content_bytes, provider_id, model, indexed_at, metadata_bytes, lineage",
        values: "1, 1, 'sample', 'sample', 'sample', 'sample', 'sample', 'sample', 1, 'sample', 'sample', 'sample', 1, 'legacy'",
    },
    Fixture {
        table: "ai_embedding_totals",
        columns: "provider_id,model,item_count,content_bytes,metadata_bytes,last_indexed_at,lineage",
        values: "'sample','sample',1,1,1,'sample','legacy'",
    },
];

/// The Intelligence steps PathKeep 0.5.0 registers.
fn released() -> Vec<Migration> {
    vec![super::super::intelligence::migration(), super::super::intelligence_lineage::migration()]
}

/// The per-visit tables and their indexes, as the schema lists them.
fn per_visit_objects(store: &Store) -> Vec<(String, String, String)> {
    store
        .read(Db::Intelligence, |s| {
            s.query(
                "SELECT type,name,COALESCE(sql,'') FROM sqlite_schema
                 WHERE tbl_name IN ('ai_embeddings','ai_embedding_totals') ORDER BY type,name",
                (),
                |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<String>(2)?)),
            )
        })
        .unwrap()
}

fn count(store: &Store, table: &str) -> i64 {
    let sql = format!("SELECT COUNT(*) FROM {table}");
    store.read(Db::Intelligence, move |s| s.query_one(&sql, (), |r| Ok(r.get::<i64>(0)?))).unwrap()
}

#[test]
fn version_6_drops_the_per_visit_rows_and_the_handoff_gives_0_5_0_them_back() {
    for key in KEYS {
        let made = tempfile::tempdir().unwrap();
        let mut c = config(made.path(), key);
        c.migrations.register(Db::Intelligence, released());
        let store = Store::open(c).unwrap();
        let expected = per_visit_objects(&store);
        store.close().unwrap();
        for name in [
            "ai_embeddings",
            "ai_embedding_totals",
            "idx_ai_embeddings_lineage_id",
            "idx_ai_embeddings_lineage_history",
        ] {
            assert!(expected.iter().any(|(_, n, _)| n == name), "{name} in {expected:?}");
        }

        // A v0.4 archive with rows: version 2 moves them, then version 6 drops them.
        let root = tempfile::tempdir().unwrap();
        let mut v1 = config(root.path(), key);
        v1.migrations.register(Db::Intelligence, vec![super::super::intelligence::migration()]);
        let store = Store::open(v1).unwrap();
        super::lineage::seed_v1(&store, 33);
        store.close().unwrap();
        let store = Store::open(config(root.path(), key)).unwrap();
        assert!(per_visit_objects(&store).is_empty());
        store
            .read(Db::Intelligence, |s| {
                assert_eq!(s.schema_version()?, 6);
                let phase = "SELECT phase FROM ai_embedding_upgrade";
                assert_eq!(s.query_one(phase, (), |r| Ok(r.get::<String>(0)?))?, "done");
                Ok(())
            })
            .unwrap();

        // Handed to 0.5.0: both tables are back, empty and as 0.5.0 makes them, and take its rows.
        config(root.path(), key).migrations.revert_to(&store, Db::Intelligence, 2).unwrap();
        store.close().unwrap();
        let mut previous = config(root.path(), key);
        previous.migrations.register(Db::Intelligence, released());
        let old = Store::open(previous).unwrap();
        assert_eq!(per_visit_objects(&old), expected);
        assert_eq!(count(&old, "ai_embeddings"), 0);
        old.write(Db::Intelligence, Priority::Interactive, |s| seed(s, ROWS)).unwrap();
        assert_eq!(count(&old, "ai_embeddings") + count(&old, "ai_embedding_totals"), 2);
        old.close().unwrap();

        // Back in this version, they go again, with what 0.5.0 wrote.
        let back = Store::open(config(root.path(), key)).unwrap();
        assert!(per_visit_objects(&back).is_empty());
        back.close().unwrap();
    }
}

/// How long the drop holds up the first open after the upgrade, and what the file keeps: run the
/// seed and the drop as separate processes under /usr/bin/time -l, with
/// `PATHKEEP_MIGRATION_ROWS`, `PATHKEEP_MIGRATION_ROOT` and `PATHKEEP_MIGRATION_PHASE=seed` for
/// the first. The seed leaves a 0.5.0 archive: its rows moved into version 2's tables.
#[test]
#[ignore = "explicit migration scaling measurement"]
fn measure_intelligence_v6_drop() {
    let rows: i64 = std::env::var("PATHKEEP_MIGRATION_ROWS").unwrap().parse().unwrap();
    let root =
        std::env::var("PATHKEEP_MIGRATION_ROOT").expect("separate seed and migration processes");
    let root = Path::new(&root);
    let bytes = || {
        std::fs::read_dir(root.join("derived"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("intelligence"))
            .map(|e| e.metadata().unwrap().len())
            .sum::<u64>()
    };
    if std::env::var("PATHKEEP_MIGRATION_PHASE").as_deref() == Ok("seed") {
        let mut v1 = config(root, None);
        v1.migrations.register(Db::Intelligence, vec![super::super::intelligence::migration()]);
        let store = Store::open(v1).unwrap();
        super::lineage::seed_v1(&store, rows);
        store.close().unwrap();
        let mut v2 = config(root, None);
        v2.migrations.register(Db::Intelligence, released());
        let store = Store::open(v2).unwrap();
        assert_eq!(count(&store, "ai_embeddings"), rows);
        store.close().unwrap();
        eprintln!("seeded: rows={rows} intelligence_bytes={}", bytes());
        return;
    }
    let start = std::time::Instant::now();
    let store = Store::open(config(root, None)).unwrap();
    let seconds = start.elapsed().as_secs_f64();
    assert!(per_visit_objects(&store).is_empty());
    store.close().unwrap();
    eprintln!(
        "Intelligence v6: rows={rows} open_seconds={seconds:.3} intelligence_bytes={}",
        bytes()
    );
}
