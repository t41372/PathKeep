//! Replace a positively identified development reader under the opening owner's lock.
//! Registered migrations and membership reconciliation use canonical evidence.
use super::install;
use crate::{ArchiveUpgradePhase, ArchiveUpgradeProgress, ControlGate, ProjectPaths};
use agent_history::{
    AgentHistoryResources,
    archive::{
        reader_probe::{self, ReaderGeneration},
        reader_upgrade as reader,
    },
};
use anyhow::{Result, ensure};
use std::{fs, path::PathBuf};
use vault_crypto::DataKey;
use vault_layout::{ArtifactId, CompanionUse};
use vault_store::{Config, Db};

fn members(role: Db) -> Vec<PathBuf> {
    vault_layout::database_spec(role)
        .companions
        .suffixes(CompanionUse::Install)
        .iter()
        .map(|suffix| PathBuf::from(format!("{}{suffix}", vault_layout::database_path(role))))
        .collect()
}

pub(crate) fn check_space(cfg: &Config) -> Result<()> {
    let needed = reader::needed_space(cfg)?;
    let free = reader::available_for_replacement(cfg)?;
    #[cfg(any(test, feature = "test-fixtures"))]
    let free = crate::fault_inject::reader_space().unwrap_or(free);
    reader::require_space(needed, free)?;
    Ok(())
}

pub(crate) fn replace(
    paths: &ProjectPaths,
    cfg: &Config,
    key: Option<&DataKey>,
    mut report: impl FnMut(ArchiveUpgradeProgress) -> Result<()>,
) -> Result<()> {
    let cfg = reader_probe::pinned_replacement_input(cfg)?;
    check_space(&cfg)?;
    let result = replace_verified(paths, &cfg, key, &mut report);
    if let Err(error) = &result
        && error.chain().any(vault_store::Error::volume_full)
    {
        return Err(vault_store::Error::ConversationRebuildNeedsSpace {
            needed_bytes: reader::needed_space(&cfg)?,
            free_bytes: reader::available_for_replacement(&cfg)?,
        }
        .into());
    }
    result
}

fn replace_verified(
    paths: &ProjectPaths,
    cfg: &Config,
    key: Option<&DataKey>,
    mut report: impl FnMut(ArchiveUpgradeProgress) -> Result<()>,
) -> Result<()> {
    let search = ArtifactId::AgentHistorySearch;
    let mut files = members(Db::AgentHistoryReadModel);
    files.push(vault_layout::spec(search).path.relative().into());
    files.push(PathBuf::from("config.json"));
    crate::fault_inject::checkpoint("conversation-upgrade-before-build")?;
    let stage = super::staging_root(paths)?;
    let resources = AgentHistoryResources {
        search_path: vault_layout::path(stage.path(), search),
        search_key: key.map(|k| k.derive(vault_layout::spec(search).file_key.unwrap())),
    };
    let build = reader::ReaderBuild::open(cfg, stage.path())?;
    crate::fault_inject::checkpoint("conversation-upgrade-evidence-migrated")?;
    report(ArchiveUpgradeProgress::phase(
        ArchiveUpgradePhase::ConversationRebuild,
        0,
        build.source_files(),
    ))?;
    // Hashing the previous index can take time. Its first progress tick has
    // already reached the screen, and no source interpretation has started.
    let original = install::originals(&paths.app_root, &files)?;
    let mut previous = reader::Phase::Rebuild;
    build.build(resources, |tick| {
        if previous != tick.phase {
            crate::fault_inject::checkpoint("conversation-upgrade-reconciled")
                .map_err(|e| agent_history::Error::Store(storage_error(e)))?;
            previous = tick.phase;
        }
        let phase = match tick.phase {
            reader::Phase::Rebuild => ArchiveUpgradePhase::ConversationRebuild,
            reader::Phase::Search => ArchiveUpgradePhase::ConversationSearch,
        };
        report(ArchiveUpgradeProgress::phase(phase, tick.processed, tick.total))
            .map_err(|e| agent_history::Error::Store(storage_error(e)))?;
        let point = match tick.phase {
            reader::Phase::Rebuild => "conversation-upgrade-rebuild",
            reader::Phase::Search => "conversation-upgrade-search",
        };
        crate::fault_inject::checkpoint(point).map_err(|e| {
            agent_history::Error::Store(vault_store::Error::Operation(e.into_boxed_dyn_error()))
        })
    })?;
    crate::fault_inject::checkpoint("conversation-upgrade-verified")?;
    let gate = ControlGate::acquire(paths);
    fs::copy(&paths.config_path, stage.path().join("config.json"))?;
    ensure!(
        matches!(reader_probe::probe_input(cfg)?, ReaderGeneration::Legacy(_)),
        "reader-upgrade-source-changed"
    );
    let stage = stage.keep();
    let result =
        install::install_bound(&gate, &stage, files, install::Keep::Nothing, Some(&original));
    if result.is_err() && !install::pending(paths) && stage.exists() {
        install::remove(&stage)?;
    }
    result.map(drop)
}

pub(crate) fn storage_error(error: anyhow::Error) -> vault_store::Error {
    match error.downcast::<vault_store::Error>() {
        Ok(e) => e,
        Err(other) => match other.downcast::<agent_history::Error>() {
            Ok(agent_history::Error::Store(e)) => e,
            Ok(e) => vault_store::Error::Operation(Box::new(e)),
            Err(other) => vault_store::Error::Operation(other.into_boxed_dyn_error()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_the_previous_baseline_rebuilds_at_the_bumped_version() {
        use vault_store::{OwnerLock, Store};
        let vault = crate::Vault::open_temp_with_key(None).unwrap();
        let paths = vault.paths();
        vault.close().unwrap();
        let owner = std::sync::Arc::new(OwnerLock::acquire(&paths.app_root).unwrap());
        let mut cfg = crate::vault::storage_config(
            paths,
            vault_layout::ArchiveLayout::AgentHistoryV2,
            None,
            Some(owner),
        )
        .unwrap();
        let role = Db::AgentHistoryReadModel;
        let old = cfg.migrations.latest_version(role);
        let next = old + 1;
        cfg.migrations.register(role, vec![agent_history::archive::reader_baseline(next)]);
        assert_eq!(reader_probe::probe(&cfg, false).unwrap(), ReaderGeneration::Legacy(old));
        replace(paths, &cfg, None, |_| Ok(())).unwrap();
        assert_eq!(reader_probe::probe(&cfg, false).unwrap(), ReaderGeneration::Current);
        let opened = Store::open(cfg).unwrap();
        assert_eq!(opened.read(role, |s| s.migration_span()).unwrap(), Some((1, next, next)));
    }
}
