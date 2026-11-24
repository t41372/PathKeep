//! Responsibilities: own Store/config, recover queue pause ownership and open the password envelope.
//! Not responsible for: native keychain I/O, browser staging, IPC or search semantics.
//! Failure modes: omitted migrations, two owners, incorrect database paths,
//! unfinished runs surviving reopen as running, lost committed progress, ignored keys, reused sub-keys, invalid envelopes, unchecked upgrade passwords and lost envelopes creating new keys.
//! Tests: vault::tests, using real plaintext and encrypted temporary stores.

mod agent_history;
pub use agent_history::ConversationPause;
pub(crate) mod live;
pub(crate) mod password;
pub(crate) mod upgrade;
pub use password::ArchivePasswordWrong;
#[cfg(test)]
mod tests;

use crate::{AppConfig, ProjectPaths};
use std::sync::Arc;
use vault_store::{Db, Priority, Result, Store};

// The owner can receive password-unlock and remember-key requests concurrently.
// Both must observe the same first envelope before either publishes a data key.
pub(crate) static ENVELOPE_ACCESS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The application's one storage owner. Share this handle across blocking jobs.
#[derive(Clone)]
pub struct Vault {
    // Shared owner lifetime closes retained service handles before artifact roots drop.
    lifetime: Arc<Lifetime>,
    pub(crate) repair_preview: Arc<crate::maintenance::conversation_repair::cache::Cache>,
    search_sessions: Arc<crate::search::SearchSessions>,
    search: Arc<crate::search::Indexer>,
    store: Arc<Store>,
    pub(crate) generation_lease: Option<Arc<crate::ai::generations::GenerationLease>>,
    pub(crate) vector_generations: Arc<crate::ai::generations::GenerationState>,
    paths: ProjectPaths,
    config: AppConfig,
    /// Which stores this archive holds, read from its control when it was opened. Every
    /// operation that picks stores from the layout table uses this, not the newest layout.
    layout: vault_layout::ArchiveLayout,
    /// The data key the archive was opened with, for maintenance that must carry stores over to
    /// another key (a restore). Not for reading data: the store holds its own sub-keys.
    data_key: Option<Arc<vault_crypto::DataKey>>,
    backup: Arc<std::sync::Mutex<()>>,
    intelligence: Arc<std::sync::Mutex<()>>,
    site_days: Arc<crate::intelligence::SiteDayCache>,
    // Must outlive Store's threads and files.
    _temporary_root: Option<Arc<tempfile::TempDir>>,
}

impl Vault {
    /// Assign a new ledger namespace in the private stage before installing a
    /// replacement. Ordinary opens and key rewraps preserve qualified run links.
    pub fn renew_browsing_run_origin(&self) -> anyhow::Result<()> {
        self.store.write(Db::Archive,Priority::Interactive,|tx|{
            tx.execute("INSERT OR REPLACE INTO archive_meta(name,value) VALUES('runOrigin',lower(hex(randomblob(16))))",())?;
            Ok(())
        })?;
        Ok(())
    }

    /// Opens databases from the raw data key returned by password unlock or the keychain.
    /// A live root containing archive data needs its admitted control, or a recognized
    /// recovery record explaining its absence. An empty root can open as BrowsingV1.
    /// This low-level call does not create its control. Setup saves it before first open.
    pub fn open(paths: ProjectPaths, config: AppConfig, mut key: Option<[u8; 32]>) -> Result<Self> {
        use zeroize::Zeroize;
        let data_key = key
            .as_ref()
            .map(|bytes| vault_crypto::DataKey::from_bytes(zeroize::Zeroizing::new(*bytes)));
        key.zeroize();
        Self::open_owned(paths, config, data_key.as_ref(), None)
    }

    /// Uses the app's startup reservation under the same live-control rules as [`Self::open`].
    /// The caller's settings cannot stand in for a lost control on disk.
    pub fn open_owned(
        paths: ProjectPaths,
        config: AppConfig,
        key: Option<&vault_crypto::DataKey>,
        owner: Option<Arc<vault_store::OwnerLock>>,
    ) -> Result<Self> {
        crate::admission::require_control(&paths.app_root)
            .map_err(|refusal| vault_store::Error::Operation(Box::new(refusal)))?;
        crate::maintenance::rollback::require_resolved(&paths.app_root)
            .map_err(|e| vault_store::Error::Operation(e.into_boxed_dyn_error()))?;
        Self::open_database(paths, config, key, owner, Some(vault_layout::ArtifactId::Envelope))
    }

    /// A staged maintenance copy preserves its run ledger until publication.
    pub fn open_staged(
        paths: ProjectPaths,
        config: AppConfig,
        key: Option<&vault_crypto::DataKey>,
    ) -> Result<Self> {
        crate::admission::guard(&paths.app_root)
            .map_err(|refusal| vault_store::Error::Operation(Box::new(refusal)))?;
        Self::open_database(paths, config, key, None, None)
    }

    fn open_database(
        paths: ProjectPaths,
        config: AppConfig,
        key: Option<&vault_crypto::DataKey>,
        owner: Option<Arc<vault_store::OwnerLock>>,
        live_envelope: Option<vault_layout::ArtifactId>,
    ) -> Result<Self> {
        let live_archive = live_envelope.is_some();
        // A space refusal precedes owner-lock bookkeeping, layout promotion
        // and Scratch cleanup. Recheck under the lock before creating a stage.
        if live_archive
            && !crate::maintenance::install::pending(&paths)
            && crate::admission::root_layout(&paths.app_root)
                .map_err(|e| vault_store::Error::Operation(Box::new(e)))?
                == vault_layout::ArchiveLayout::AgentHistoryV2
        {
            let inspect =
                storage_config(&paths, vault_layout::ArchiveLayout::AgentHistoryV2, key, None)?;
            if matches!(
                ::agent_history::archive::reader_probe::probe(&inspect, false),
                Ok(::agent_history::archive::reader_probe::ReaderGeneration::Legacy(_))
            ) {
                ::agent_history::archive::reader_probe::probe_input(&inspect)?;
                crate::maintenance::reader_upgrade::check_space(&inspect)
                    .map_err(crate::maintenance::reader_upgrade::storage_error)?;
            }
        }
        let owner = match owner {
            Some(owner) => owner,
            None => Arc::new(vault_store::OwnerLock::acquire(&paths.app_root)?),
        };
        let mut recovered = crate::maintenance::recover_native_maintenance(&paths)
            .map_err(|e| vault_store::Error::Operation(e.into_boxed_dyn_error()))?;
        // The live archive is brought up to this build's layout before its store opens: the
        // stores it lacks made aside, recorded, the stamp, then moved in (`maintenance::creation`).
        // A staged copy is not: its operation sets its control.
        if live_archive {
            recovered |= crate::maintenance::creation::promote_if_needed(&paths, key)
                .map_err(|e| vault_store::Error::Operation(e.into_boxed_dyn_error()))?;
        }
        let config = if recovered {
            crate::load_config(&paths)
                .map_err(|e| vault_store::Error::Operation(e.into_boxed_dyn_error()))?
        } else {
            config
        };
        // After recovery: a replayed install can have replaced the control.
        let layout = crate::admission::root_layout(&paths.app_root)
            .map_err(|refusal| vault_store::Error::Operation(Box::new(refusal)))?;
        let mut storage = storage_config(&paths, layout, key, Some(owner))?;
        if live_archive {
            storage.required_existing =
                crate::maintenance::creation::check_required_stores(&paths, layout)
                    .map_err(|e| vault_store::Error::Operation(e.into_boxed_dyn_error()))?;
        }
        // A restore or import owns its staged migration. Only the live archive resumes its
        // schema update at the next launch, as the quit prompt promises.
        let update = live_archive.then(|| upgrade::UpdateScope::track(&mut storage.migrations));
        // An open that itself replayed an install or promoted the layout must verify the
        // resulting database set as a whole. Only an ordinary open of an established layout
        // may publish a partial owner. A later open re-evaluates the files in place.
        let mut reader_update: Option<upgrade::ReaderUpdate> = None;
        let mut replaced = false;
        let mut rejected = None;
        if layout == vault_layout::ArchiveLayout::AgentHistoryV2 {
            use ::agent_history::archive::reader_probe::{ReaderGeneration, probe};
            let allow_create = !storage.required_existing.contains(&Db::AgentHistoryReadModel);
            match probe(&storage, allow_create) {
                Ok(ReaderGeneration::Legacy(_)) => {
                    if let Some(scope) = &update {
                        scope.begin();
                    }
                    crate::maintenance::reader_upgrade::replace(&paths, &storage, key, |event| {
                        if live_archive {
                            if let Some(update) = &mut reader_update {
                                update.report(event);
                            } else {
                                reader_update = Some(upgrade::ReaderUpdate::start(event)?);
                                crate::fault_inject::hold_reader_rebuild();
                            }
                        }
                        Ok(())
                    })
                    .map_err(crate::maintenance::reader_upgrade::storage_error)?;
                    replaced = true;
                }
                Err(e) if !live_archive || recovered => return Err(e),
                Err(e) => rejected = Some(e),
                _ => {}
            }
        }
        let opened = if live_archive
            && !replaced
            && !recovered
            && layout != vault_layout::ArchiveLayout::BrowsingV1
        {
            Store::open_grouped_after_probe(storage, rejected, || {
                crate::fault_inject::checkpoint("browsing-group-open")
                    .map_err(|e| vault_store::Error::Operation(e.into_boxed_dyn_error()))
            })
        } else {
            Store::open_detailed(storage)
        };
        let store = match opened {
            Ok(store) => Arc::new(store),
            Err(error) => {
                // A migration that stopped partway reported its progress; the window shows it
                // until told otherwise, over the lock or error screen that could act on this.
                if update.as_ref().is_some_and(|scope| !scope.active()) {
                    upgrade::finish_reader_update();
                }
                return Err(error);
            }
        };
        if replaced {
            store.pause()?.seal_and_checkpoint()?;
        }
        if let Some(envelope) = live_envelope
            && store.conversation_availability().is_err()
        {
            // The browsing workers have verified their keys. Check the shared control
            // and envelope before attributing the remaining failure to conversations.
            password::check_partial_root(&paths, key.is_some(), envelope)?;
        }
        if live_archive {
            if let Err(error) =
                crate::maintenance::conversation_repair::cache::clean_abandoned(&paths)
            {
                eprintln!("PathKeep could not clean abandoned conversation previews: {error}");
            }
            store
                .write(Db::Archive, Priority::Interactive, |s| {
                    // Assign the installed ledger an origin before a reader can publish a link.
                    s.execute(
                        "INSERT OR IGNORE INTO archive_meta(name,value)
                         VALUES('runOrigin',lower(hex(randomblob(16))))",
                        (),
                    )?;
                    // A running entry at owner open was interrupted, whatever its operation.
                    s.execute(
                        "UPDATE runs SET status='interrupted', finished_at=?1 WHERE status='running'",
                        [crate::utils::now_rfc3339()],
                    )?;
                    s.execute(
                        "UPDATE import_batches SET status='interrupted',previous_status='interrupted'
                         WHERE status='running'",
                        (),
                    )?;
                    Ok(())
                })
                .map_err(|e| store.role_error(e, Db::Archive, vault_store::OpenStage::Recover))?;
            crate::ai_queue::recover_owner_claims(&store, config.ai.job_queue_paused)
                .and_then(|()| crate::intelligence_runtime::recover_owner_claims(&store))
                .map_err(|e| {
                    store.role_error(e, Db::Intelligence, vault_store::OpenStage::Recover)
                })?;
        }
        let search = Arc::new(
            crate::search::Indexer::open(
                store.clone(),
                &paths.search_index_dir,
                key,
                !live_archive,
            )
            .map_err(|e| vault_store::Error::Operation(e.into_boxed_dyn_error()))?,
        );
        let search_sessions = Arc::default();
        let backup = Arc::default();
        live::register(&paths.app_root, &store, &backup);
        live::register_search(&paths.app_root, &search, &search_sessions);
        let lifetime = Arc::new(Lifetime {
            conversations: Arc::default(),
            store: Arc::downgrade(&store),
            search: Arc::downgrade(&search),
            sessions: Arc::downgrade(&search_sessions),
        });
        let vault = Self {
            lifetime,
            repair_preview: Default::default(),
            search_sessions,
            search,
            store,
            paths,
            config,
            layout,
            data_key: key.map(|key| {
                Arc::new(vault_crypto::DataKey::from_bytes(zeroize::Zeroizing::new(
                    *key.expose_bytes(),
                )))
            }),
            generation_lease: None,
            vector_generations: Arc::default(),
            backup,
            intelligence: Arc::default(),
            site_days: Arc::default(),
            _temporary_root: None,
        };
        if live_archive {
            let paths = vault.paths().clone();
            vault.store.on_displacement(move |held| {
                let original = paths.app_root.join(vault_layout::database_path(held.role));
                crate::maintenance::snapshot::publish_held(&paths, held).map_err(|error| {
                    // Keep a companion's more specific error. If publication itself failed,
                    // the open generation at this original name is the file still at risk.
                    error.downcast::<vault_store::Error>().unwrap_or_else(|cause| {
                        vault_store::Error::preserve(
                            vault_store::ArchiveFileRole::HeldGeneration,
                            &original,
                            std::io::Error::other(cause),
                        )
                    })
                })
            });
            if let Err(error) = crate::ai::model_generations::recover_builtin(vault.paths()) {
                eprintln!("pathkeep: recovering built-in model at open: {error:#}");
            }
            if let Err(error) = crate::ai::generations::migrate_flat_indexes(&vault) {
                eprintln!("pathkeep: semantic index migration will retry on next open: {error:#}");
                return Ok(vault);
            }
            if let Err(error) = crate::ai::collect_index_generations(&vault, false) {
                eprintln!("pathkeep: collecting semantic index generations at open: {error:#}");
            }
            crate::ai::generations::schedule_recovery(&vault);
        }
        drop(reader_update);
        drop(update);
        Ok(vault)
    }

    /// Password unlock is the only path that may create an envelope. It refuses
    /// while an archive of the old format waits for conversion.
    pub fn open_password(
        paths: ProjectPaths,
        config: AppConfig,
        password: &str,
        owner: Option<Arc<vault_store::OwnerLock>>,
    ) -> anyhow::Result<(Self, vault_crypto::DataKey)> {
        password::open(paths, config, password, owner)
    }

    /// Unwrap only an existing published envelope.
    pub fn unlock_data_key(
        paths: &ProjectPaths,
        password: &str,
    ) -> anyhow::Result<vault_crypto::DataKey> {
        password::unlock(paths, password)
    }

    pub(crate) fn begin_backup(&self) -> anyhow::Result<std::sync::MutexGuard<'_, ()>> {
        self.backup.try_lock().map_err(|_| BackupAlreadyRunning.into())
    }

    /// Site-day reads shared by the Insights cards, kept per vault (`intelligence::site_days`).
    pub(crate) fn site_days(&self) -> &Arc<crate::intelligence::SiteDayCache> {
        &self.site_days
    }

    pub(crate) fn intelligence_build(&self) -> std::sync::MutexGuard<'_, ()> {
        self.intelligence.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Gives tests the same schema and ownership rules as a real archive.
    pub fn open_temp() -> Result<Self> {
        Self::open_temp_with_key(None)
    }

    /// Exercises native encryption without involving the application's key envelope.
    pub fn open_temp_with_key(mut key: Option<[u8; 32]>) -> Result<Self> {
        let root = tempfile::tempdir()?;
        let paths = crate::project_paths_with_root(root.path());
        let config = AppConfig {
            initialized: true,
            git_enabled: false,
            archive_mode: if key.is_some() {
                crate::ArchiveMode::Encrypted
            } else {
                crate::ArchiveMode::Plaintext
            },
            ..AppConfig::default()
        };
        // A real archive has its control before it has stores; one without is taken for an
        // archive whose `config.json` was lost (`admission::census`).
        let control = crate::config::encode_config(&config, None)
            .map_err(|e| vault_store::Error::Operation(e.into_boxed_dyn_error()))?;
        std::fs::write(&paths.config_path, control)?;
        use zeroize::Zeroize;
        let opened = Self::open(paths, config, key);
        key.zeroize();
        let mut vault = opened?;
        vault._temporary_root = Some(Arc::new(root));
        Ok(vault)
    }

    /// Routes requests to the single owner rather than opening per-operation connections.
    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    /// The one indexer survives App Lock; closing a Vault joins it before Store shutdown.
    pub fn search(&self) -> &Arc<crate::search::Indexer> {
        &self.search
    }

    pub fn search_sessions(&self) -> &Arc<crate::search::SearchSessions> {
        &self.search_sessions
    }

    pub fn close(&self) -> Result<()> {
        self.repair_preview.clear();
        self.vector_generations.stop_reaper();
        self.lifetime.close()
    }

    /// Artifact paths accompany the database owner through backup and import jobs.
    pub fn paths(&self) -> &ProjectPaths {
        &self.paths
    }

    /// Which stores this archive holds.
    pub fn layout(&self) -> vault_layout::ArchiveLayout {
        self.layout
    }

    /// See the field: maintenance inside this crate only.
    pub(crate) fn data_key(&self) -> Option<&vault_crypto::DataKey> {
        self.data_key.as_deref()
    }

    /// Reads the control on disk again before an operation that rewrites or copies the whole
    /// root. This vault was admitted when it opened; a restore or import since then, or anything
    /// else that replaced `config.json`, may have changed what this build is allowed to do.
    pub fn recheck_root(&self) -> anyhow::Result<()> {
        crate::admission::guard(&self.paths.app_root)?;
        Ok(())
    }

    /// The configuration snapshot used to open this vault.
    pub fn config(&self) -> &AppConfig {
        &self.config
    }

    /// New requests can use saved settings without opening another database owner.
    pub fn with_config(&self, config: AppConfig) -> Self {
        Self { config, ..self.clone() }
    }

    /// Build sources use their lineage directory while sharing the database owner.
    pub(crate) fn with_vectors_dir(&self, vectors_dir: std::path::PathBuf) -> Self {
        let mut paths = self.paths.clone();
        paths.vectors_dir = vectors_dir;
        Self { paths, ..self.clone() }
    }

    /// Preserve domain errors while Store remains responsible for rollback.
    pub(crate) fn write<T: Send + 'static>(
        &self,
        db: Db,
        priority: Priority,
        work: impl FnOnce(&vault_store::Session<'_>) -> anyhow::Result<T> + Send + 'static,
    ) -> anyhow::Result<T> {
        Ok(self.store.write(db, priority, move |s| {
            work(s).map_err(|error| vault_store::Error::Operation(error.into_boxed_dyn_error()))
        })?)
    }

    pub(crate) fn read<T: Send + 'static>(
        &self,
        db: Db,
        work: impl FnOnce(&vault_store::Session<'_>) -> anyhow::Result<T> + Send + 'static,
    ) -> anyhow::Result<T> {
        Ok(self.store.read(db, move |s| {
            work(s).map_err(|error| vault_store::Error::Operation(error.into_boxed_dyn_error()))
        })?)
    }
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vault").field("root", &self.paths.app_root).finish_non_exhaustive()
    }
}

/// A missing envelope cannot be replaced without losing access to existing files.
#[derive(Debug)]
pub struct EnvelopeMissing;
impl std::fmt::Display for EnvelopeMissing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("envelope-missing: the encrypted archive's key envelope is missing")
    }
}
impl std::error::Error for EnvelopeMissing {}

#[derive(Debug)]
pub struct BackupAlreadyRunning;
impl std::fmt::Display for BackupAlreadyRunning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("backup-already-running: a backup is already in progress")
    }
}
impl std::error::Error for BackupAlreadyRunning {}

pub(crate) fn storage_config(
    paths: &ProjectPaths,
    layout: vault_layout::ArchiveLayout,
    key: Option<&vault_crypto::DataKey>,
    owner: Option<Arc<vault_store::OwnerLock>>,
) -> Result<vault_store::Config> {
    let mut storage = vault_store::Config::new(&paths.app_root);
    // Only the stores this archive's layout holds. Opening one it does not would create it.
    storage.databases = vault_layout::databases_in(layout);
    storage.owner = owner;
    storage.pair_seals = layout == vault_layout::ArchiveLayout::AgentHistoryV2;
    if let Some(readers) = crate::test_support::store_readers() {
        storage.readers_per_database = readers;
    }
    if let Some(data_key) = key {
        storage.keys = vault_store::Db::ALL
            .map(|db| Some(*data_key.derive(vault_layout::database_spec(db).key).expose_bytes()));
        storage.io = Some(
            vault_crypto::TempCryptIo::new(data_key)
                .map_err(|e| vault_store::Error::Operation(Box::new(e)))?,
        );
    }
    if storage.io.is_none() {
        // A plaintext owner can later ATTACH an encrypted export destination.
        // Its index-build spills must already pass through encrypted IO.
        let mut bytes = zeroize::Zeroizing::new([0u8; 32]);
        getrandom::fill(&mut *bytes).map_err(|e| vault_store::Error::Operation(Box::new(e)))?;
        let ephemeral = vault_crypto::DataKey::from_bytes(bytes);
        storage.io = Some(
            vault_crypto::TempCryptIo::new(&ephemeral)
                .map_err(|e| vault_store::Error::Operation(Box::new(e)))?,
        );
    }
    storage.migrations = crate::store_schema::migration_registry();
    Ok(storage)
}

struct Lifetime {
    conversations: Arc<agent_history::Conversations>,
    store: std::sync::Weak<Store>,
    search: std::sync::Weak<crate::search::Indexer>,
    sessions: std::sync::Weak<crate::search::SearchSessions>,
}
impl Lifetime {
    fn close(&self) -> Result<()> {
        if let Some(store) = self.store.upgrade() {
            store.preserve_displaced_conversations()?;
        }
        self.conversations.close();
        if let Some(sessions) = self.sessions.upgrade() {
            sessions.close();
        }
        if let Some(search) = self.search.upgrade() {
            search.close();
        }
        if let Some(store) = self.store.upgrade() {
            store.close()?;
        }
        Ok(())
    }
}
impl Drop for Lifetime {
    fn drop(&mut self) {
        let _ = self.close();
    }
}
