//! Identify the on-disk reader from its ledger, role marker and required tables on a read-only connection.
//! File creation requires the owner's independent authorization.
use super::schema::READER_BASELINE;
use std::{collections::BTreeSet, fs};
use vault_store::{Config, Db, Error, Result, Session, Store};

const R: Db = Db::AgentHistoryReadModel;
const LAST_LEGACY: i64 = 191;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReaderGeneration {
    Empty,
    Legacy(i64),
    Current,
}

fn foreign() -> Error {
    Error::Operation("conversation-reader-foreign-role".into())
}
fn unknown() -> Error {
    Error::Operation("conversation-reader-unknown-schema".into())
}

fn classify(s: &Session<'_>, latest: i64) -> Result<ReaderGeneration> {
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
        return if occupied { Err(foreign()) } else { Ok(ReaderGeneration::Empty) };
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
        return Ok(ReaderGeneration::Legacy(last));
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
        return Ok(ReaderGeneration::Legacy(last));
    }
    if !["ah_sessions", "ah_events", "ah_meta", "ah_projection_work"]
        .iter()
        .all(|name| tables.contains(*name))
    {
        return Err(unknown());
    }
    Ok(ReaderGeneration::Current)
}

pub(super) fn require_admitted(s: &Session<'_>, empty_authorized: bool, latest: i64) -> Result<()> {
    match classify(s, latest)? {
        ReaderGeneration::Current => Ok(()),
        ReaderGeneration::Empty if empty_authorized => Ok(()),
        ReaderGeneration::Empty => Err(unknown()),
        ReaderGeneration::Legacy(_) => {
            Err(Error::Operation("conversation-reader-replacement-required".into()))
        }
    }
}

/// Probe a selected role without migrations, writable attachments or Scratch.
/// Callers treat a missing established reader as damage even in a private copy.
pub fn probe(config: &Config, authorized_creation: bool) -> Result<ReaderGeneration> {
    let file = config.paths.get(R);
    let read = || {
        match fs::symlink_metadata(file) {
            Ok(m) if !m.file_type().is_file() => return Err(unknown()),
            Ok(m) if m.len() == 0 && authorized_creation => return Ok(ReaderGeneration::Empty),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return if authorized_creation {
                    Ok(ReaderGeneration::Empty)
                } else {
                    Err(Error::MissingStore(file.to_owned()))
                };
            }
            Err(e) => return Err(e.into()),
        }
        let latest = config.migrations.latest_version(R).max(READER_BASELINE);
        let kind = Store::inspect_existing(config, R, |s| classify(s, latest))?;
        if kind == ReaderGeneration::Empty && !authorized_creation {
            return Err(unknown());
        }
        Ok(kind)
    };
    read().map_err(|e| e.at_preflight(R, file))
}

/// Bind the input paths before admission. The temporary store that migrates E
/// uses the same IO fence, even though its R and Scratch have different paths.
pub fn pinned_replacement_input(config: &Config) -> Result<Config> {
    let mut input = config.clone();
    for role in [Db::AgentHistoryEvidence, R] {
        if !input.required_existing.contains(&role) {
            input.required_existing.push(role);
        }
    }
    input.protect_existing_files()?;
    match probe_input(&input)? {
        ReaderGeneration::Legacy(_) => Ok(input),
        _ => Err(unknown()),
    }
}

pub fn probe_input(config: &Config) -> Result<ReaderGeneration> {
    let generation = probe(config, false)?;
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
    vault_store::check_reader_replacement_inputs(config)?;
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
    Ok(generation)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inspect_current_and_legacy_readers_without_changing_them() {
        for version in [42, 174, 191, 1000] {
            let temp = tempfile::tempdir().unwrap();
            let mut cfg = Config::new(temp.path());
            cfg.databases = vec![Db::Scratch, R];
            let mut steps = if version == 1000 {
                super::super::schema_steps(R)
            } else {
                super::super::schema::legacy_reader_steps()
            };
            steps.truncate(version);
            cfg.migrations.register(R, steps);
            assert!(matches!(probe(&cfg, true), Ok(ReaderGeneration::Empty)));
            assert!(probe(&cfg, false).is_err());
            Store::open(cfg).unwrap().close().unwrap();
            let cfg = Config::new(temp.path());
            let path = cfg.paths.get(R);
            let before = fs::read(path).unwrap();
            let found = probe(&cfg, false);
            assert_eq!(
                found.unwrap(),
                if version == 1000 {
                    ReaderGeneration::Current
                } else {
                    ReaderGeneration::Legacy(version as i64)
                }
            );
            if version == 1000 {
                let mut older = Config::new(temp.path());
                older.databases = vec![Db::Scratch, R];
                older.migrations.register(R, super::super::schema::legacy_reader_steps());
                assert!(matches!(
                    Store::open(older),
                    Err(Error::SchemaTooNew { db: R, found: 1000, supported: 191 })
                ));
            }
            assert!(fs::read(path).unwrap() == before);
        }
    }
}
