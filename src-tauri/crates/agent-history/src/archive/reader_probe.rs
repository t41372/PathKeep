//! Identify the on-disk reader from its ledger, role marker and required tables on a read-only connection.
//! File creation requires the owner's independent authorization.
use std::{collections::BTreeSet, fs};
use vault_store::{Config, Db, Error, Result, Session, Store};

const R: Db = Db::AgentHistoryReadModel;
const LAST_LEGACY: i64 = 191;

fn foreign() -> Error {
    Error::Operation("conversation-reader-foreign-role".into())
}
fn unknown() -> Error {
    Error::Operation("conversation-reader-unknown-schema".into())
}

pub(super) fn require_admitted(s: &Session<'_>, empty_authorized: bool, latest: i64) -> Result<()> {
    let span = s.migration_span()?;
    if let Some((_, _, found)) = span
        && found > latest
    {
        return Err(Error::SchemaTooNew { db: R, found, supported: latest });
    }
    let Some((count, first, last)) = span else {
        let occupied = s.query_one(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE sql IS NOT NULL
             AND name NOT IN ('__pk_migrations','sqlite_sequence') AND name NOT GLOB '__turso_internal_*')",
            (), |r| Ok(r.get::<i64>(0)? != 0),
        )?;
        return if occupied {
            Err(foreign())
        } else if empty_authorized {
            Ok(())
        } else {
            Err(unknown())
        };
    };
    let tables: BTreeSet<_> =
        s.query("SELECT name FROM sqlite_schema WHERE type='table'", (), |r| {
            Ok(r.get::<String>(0)?)
        })?
        .into_iter()
        .collect();
    if first == 1 && count == last && (1..=LAST_LEGACY).contains(&last) {
        if !tables.contains("ah_sessions") {
            return Err(foreign());
        }
        // Required only once that table existed in the historical ledger.
        for (since, name) in [
            (1, "ah_user_state"),
            (2, "ah_state_generation"),
            (20, "ah_events"),
            (22, "ah_meta"),
            (29, "ah_projection_work"),
        ] {
            if last >= since && !tables.contains(name) {
                return Err(unknown());
            }
        }
        return Err(Error::Operation("conversation-reader-replacement-required".into()));
    }
    if count != 1 || last < 1000 {
        return if tables.contains("ah_sessions") || tables.contains("ah_reader_instance") {
            Err(unknown())
        } else {
            Err(foreign())
        };
    }
    if !tables.contains("ah_reader_instance") {
        return Err(foreign());
    }
    let valid = s.query_one(
        "SELECT EXISTS(SELECT 1 FROM ah_reader_instance WHERE id=1 AND length(instance)=64
        AND instance NOT GLOB '*[^0-9a-f]*')",
        (),
        |r| Ok(r.get::<i64>(0)? != 0),
    )?;
    if !valid || !["ah_reader_head", "ah_reader_version"].iter().all(|name| tables.contains(*name))
    {
        return Err(unknown());
    }
    if last < latest {
        return Err(Error::Operation("conversation-reader-replacement-required".into()));
    }
    if !["ah_sessions", "ah_events", "ah_meta", "ah_projection_work"]
        .iter()
        .all(|name| tables.contains(*name))
    {
        return Err(unknown());
    }
    Ok(())
}

/// Validate external pair inputs before rejoin or repair can attach either role.
pub fn probe_input(config: &Config) -> Result<()> {
    let evidence = config.paths.get(Db::AgentHistoryEvidence);
    match fs::symlink_metadata(evidence) {
        Ok(m) if m.is_file() => {}
        Ok(_) => {
            return Err(foreign().at_file(
                Db::AgentHistoryEvidence,
                vault_store::OpenStage::Preflight,
                evidence,
            ));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(Error::MissingStore(evidence.to_owned()).at_file(
                Db::AgentHistoryEvidence,
                vault_store::OpenStage::Preflight,
                evidence,
            ));
        }
        Err(e) => {
            return Err(Error::Io(e).at_file(
                Db::AgentHistoryEvidence,
                vault_store::OpenStage::Preflight,
                evidence,
            ));
        }
    }
    vault_store::check_conversation_inputs(config)?;
    Store::inspect_existing(config, Db::AgentHistoryEvidence, |s| {
        for (table, cols) in [
            ("ah_sources", &["id", "harness", "root", "relative_path", "latest_revision_id"][..]),
            ("ah_revisions", &["id", "source_id", "digest", "byte_len", "state"][..]),
            ("ah_chunks", &["hash", "data", "codec"][..]),
            ("ah_revision_chunks", &["revision_id", "chunk_hash", "byte_offset"][..]),
        ] {
            let actual = s.table_columns(table)?;
            if cols.iter().any(|c| !actual.iter().any(|a| a == c)) {
                return Err(foreign());
            }
        }
        Ok(())
    })
    .map_err(|e| {
        e.at_file(Db::AgentHistoryEvidence, vault_store::OpenStage::Preflight, evidence)
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inspect_current_and_legacy_readers_without_changing_them() {
        let current = super::super::schema::READER_BASELINE;
        for version in [42, 174, 191, 1000, 1001, 1002, current] {
            let temp = tempfile::tempdir().unwrap();
            let mut cfg = Config::new(temp.path());
            cfg.databases = vec![Db::Scratch, R];
            let mut steps = if version >= 1000 {
                vec![super::super::schema::reader_baseline(version)]
            } else {
                super::super::schema::legacy_reader_steps()
            };
            steps.truncate(version as usize);
            cfg.migrations.register(R, steps);
            Store::open(cfg).unwrap().close().unwrap();
            let cfg = Config::new(temp.path());
            let path = cfg.paths.get(R);
            let before = fs::read(path).unwrap();
            let admitted = Store::inspect_existing(&cfg, R, |s| {
                require_admitted(s, false, super::super::schema::READER_BASELINE)
            });
            if version == current {
                admitted.unwrap();
            } else {
                assert!(
                    admitted
                        .unwrap_err()
                        .to_string()
                        .contains("conversation-reader-replacement-required")
                );
            }
            if version == current {
                let mut older = Config::new(temp.path());
                older.databases = vec![Db::Scratch, R];
                older.migrations.register(R, super::super::schema::legacy_reader_steps());
                assert!(matches!(
                    Store::open(older),
                    Err(Error::SchemaTooNew { db: R, found, supported: 191 }) if found == current
                ));
            }
            assert!(fs::read(path).unwrap() == before);
        }
    }
}
