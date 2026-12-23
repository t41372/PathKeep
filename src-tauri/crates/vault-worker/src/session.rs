//! Responsibilities: own the app Vault, separate legacy password and data key,
//! coordinate startup/open/close, and resolve backend keychain unlocks.
//! Not responsible for: UI commands, IPC framing or App Lock authentication.
//! Failure modes: raw keys escape to readers, opens race or fail fast, an unchecked
//! password replaces an envelope, App Lock drops secrets, store I/O holds the mutex,
//! startup loses a typed password, panic strands waiters, status reads prompt the keychain,
//! recovery republishes a closed handle, or an open or a close lands while an operation is
//! replacing the archive.
//! Tests: session::tests and owner_requests tests.
mod laps;
mod open_result;
use open_result::OpenResult;
use std::sync::{Arc, Condvar, Mutex};
use vault_core::{AppConfig, ArchiveMode, ProjectPaths, Vault};
use vault_crypto::DataKey;
use zeroize::Zeroizing;

#[derive(Debug, Default, PartialEq)]
enum Transition {
    #[default]
    Idle,
    Opening,
    Closing,
    /// An operation is putting another generation of the archive in place (`MaintenanceLease`).
    Maintaining,
}
#[derive(Default)]
struct Session {
    password: Option<Zeroizing<String>>,
    data_key: Option<Arc<DataKey>>,
    vault: Option<Vault>,
    owner: Option<Arc<vault_store::OwnerLock>>,
    transition: Transition,
    result: Arc<OpenResult>,
    last_error: Option<String>,
    /// Opens and closes waiting for a maintenance lease to end.
    parked: usize,
    /// The work the last open started in the background ([`VaultSession::wait_for_open_work`]).
    open_work: Option<std::thread::JoinHandle<()>>,
}

/// One session is shared by desktop commands and the owner's IPC service.
#[derive(Clone, Default)]
pub struct VaultSession {
    pub(crate) conversations: Arc<crate::data_kinds::backups::Runtime>,
    inner: Arc<(Mutex<Session>, Condvar)>,
}

/// Held by an operation that closes the archive to put another generation in its place: a mode
/// change, a restore, an import, a conversion. While it is held nothing opens the archive. An
/// open would take the files the operation is about to move aside, or replay its install record
/// while the operation is still writing it; and the owner lock does not stop it, because the
/// operation and the open are in the same process. Opens wait, and get the replacement the
/// operation publishes ([`VaultSession::install_archive`]), or open what is on disk when it ends
/// without one.
#[must_use = "the archive may be opened again as soon as the lease is dropped"]
pub struct MaintenanceLease {
    conversations: Option<vault_core::ConversationPause>,
    session: VaultSession,
}

impl Drop for MaintenanceLease {
    fn drop(&mut self) {
        self.conversations.take();
        let (lock, ready) = &*self.session.inner;
        lock.lock().unwrap_or_else(|e| e.into_inner()).transition = Transition::Idle;
        ready.notify_all();
    }
}

impl VaultSession {
    /// Waits until `opens` opens or closes are waiting for a maintenance lease to end; panics
    /// after ten seconds, so a test of one that should wait fails instead of hanging.
    #[cfg(test)]
    pub(crate) fn wait_until_parked(&self, opens: usize) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while self.inner.0.lock().expect("session state").parked < opens {
            assert!(std::time::Instant::now() < deadline, "no open waited for the lease");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    /// Waits for an open or a close in progress, then keeps every other open out until the lease
    /// is dropped. One operation at a time: a second is refused, as the archive operation gate
    /// would make it wait anyway.
    pub fn begin_maintenance(&self) -> Result<MaintenanceLease, String> {
        let (lock, ready) = &*self.inner;
        let mut state = lock.lock().expect("session state");
        loop {
            match state.transition {
                Transition::Idle => break,
                Transition::Opening | Transition::Closing => {
                    state = ready.wait(state).expect("session state");
                }
                Transition::Maintaining => {
                    return Err("archive-busy: the archive is being replaced".into());
                }
            }
        }
        state.transition = Transition::Maintaining;
        let vault = state.vault.clone();
        drop(state);
        let conversations = vault.map(|vault| vault.pause_conversations());
        Ok(MaintenanceLease { session: self.clone(), conversations })
    }

    /// Restore a complete file generation before inspecting mode, credentials or
    /// legacy-file presence. The reservation remains held through the later open.
    pub fn recover_pending_archive(&self, paths: &ProjectPaths) -> Result<bool, String> {
        // Before the owner lock: an archive that needs a newer PathKeep is left without one, and
        // its journal is not replayed.
        vault_core::admission::refuse_newer(&paths.app_root).map_err(|e| e.to_string())?;
        if !vault_core::maintenance::install::pending(paths) {
            return Ok(false);
        }
        let owner = match self.owner() {
            Some(owner) => owner,
            None => Arc::new(
                vault_store::OwnerLock::acquire(&paths.app_root).map_err(|e| e.to_string())?,
            ),
        };
        let recovered = vault_core::maintenance::install::recover_before_open(paths)
            .map_err(|e| e.to_string())?;
        self.reserve_owner(owner);
        Ok(recovered)
    }

    /// Share startup ownership with maintenance that can run before archive unlock.
    pub fn owner(&self) -> Option<Arc<vault_store::OwnerLock>> {
        self.inner.0.lock().expect("session state").owner.clone()
    }

    /// Publish a verified maintenance replacement without reopening a second owner, and leave
    /// the keychain as `keychain` says. The archive is in place even when this fails with
    /// [`KeychainNotUpdated`], which only a change the user asked for of the keychain returns.
    pub fn install_archive(
        &self,
        archive: vault_core::maintenance::InstalledArchive,
        password: Option<String>,
        keychain: KeychainAfterInstall,
    ) -> anyhow::Result<()> {
        let keyring_result = (|| -> anyhow::Result<()> {
            let wants_key = match keychain {
                KeychainAfterInstall::Key => true,
                KeychainAfterInstall::Nothing => false,
                KeychainAfterInstall::AsSaved => {
                    archive.vault.config().remember_database_key_in_keyring
                }
            };
            if wants_key && let Some(key) = &archive.data_key {
                if let Err(error) = crate::security::store_data_key_in_keyring(key) {
                    if keychain == KeychainAfterInstall::Key {
                        return Err(error);
                    }
                    // As an unlock does: the keychain holds no other key afterwards
                    // (`store_data_key_in_keyring`), so the next start asks for the password and
                    // Home says the key is not in the keychain.
                    eprintln!("PathKeep could not keep the archive key in the keychain: {error:#}");
                }
            } else if keychain != KeychainAfterInstall::AsSaved {
                // Asked for: tried even when the status shows no key (a keychain that cannot
                // be read shows none), and a clear that fails is reported.
                crate::security::clear_database_key_from_keyring()?;
            } else if vault_platform::keyring_status().stored_secret
                && let Err(error) = crate::security::clear_database_key_from_keyring()
            {
                eprintln!("PathKeep could not remove the archive key from the keychain: {error:#}");
            }
            Ok(())
        })();
        if let Err(error) =
            crate::data_kinds::prepare_view(&archive.vault, &archive.vault.config().capture_policy)
        {
            eprintln!("PathKeep could not prepare retained conversations: {error:#}");
        }
        crate::data_kinds::backups::observe_availability(self, &archive.vault);
        let installed = archive.vault.clone();
        let paths = archive.vault.paths().clone();
        let (old, new_owner) = {
            let mut state = self.inner.0.lock().expect("session state");
            state.password = password.map(Zeroizing::new);
            state.data_key = archive.data_key.map(Arc::new);
            let same_owner = state
                .vault
                .as_ref()
                .is_some_and(|old| Arc::ptr_eq(old.store(), archive.vault.store()));
            (state.vault.replace(archive.vault).filter(|_| !same_owner), !same_owner)
        };
        if let Some(old) = old {
            crate::data_kinds::delivery::revoke(&old.paths().app_root);
            old.close()?;
        }
        crate::data_kinds::backups::notify_browsing_tasks(&self.conversations, &paths);
        if new_owner {
            // A restore or an import put another archive in place: its semantic index is checked
            // against it now, not after the next backup.
            if let Err(error) = crate::intelligence::resume_index_work(&installed) {
                eprintln!("PathKeep could not resume semantic index work: {error:#}");
            }
            self.start_open_work(installed, false);
        }
        keyring_result.map_err(|error| KeychainNotUpdated(error).into())
    }

    /// Rewrap keeps the owner and remembered data key; only typed legacy state changes.
    pub fn remember_password(&self, password: String) {
        self.inner.0.lock().expect("session state").password = Some(Zeroizing::new(password));
    }
    /// Legacy SQLCipher readers require the exact typed password until area 6.
    /// Call from a blocking thread: a read arriving during startup waits for open.
    pub fn get_key(&self) -> Result<Option<String>, String> {
        let (lock, ready) = &*self.inner;
        let mut state = lock.lock().expect("session state");
        while state.transition == Transition::Opening {
            state = ready.wait(state).expect("session state");
        }
        Ok(state.password.as_ref().map(|value| value.to_string()))
    }

    /// The archive's data key while it is unlocked: a restore keeps the archive under it.
    pub(crate) fn data_key(&self) -> Option<Arc<DataKey>> {
        self.inner.0.lock().expect("session state").data_key.clone()
    }

    /// The completed opening attempt, including a refusal discovered inside a database.
    pub fn open_failure(&self) -> Option<String> {
        let (lock, ready) = &*self.inner;
        let state = ready
            .wait_while(lock.lock().expect("session state"), |s| {
                s.transition == Transition::Opening
            })
            .expect("session state");
        state.last_error.clone()
    }

    /// A space operation must refuse a changing owner instead of waiting for its replacement.
    pub(crate) fn idle_vault(&self) -> anyhow::Result<Option<Vault>> {
        let state = self.inner.0.lock().expect("session state");
        if state.transition != Transition::Idle {
            return Err(crate::data_kinds::Refusal::Busy.into());
        }
        Ok(state.vault.clone().filter(|v| v.store().is_open()))
    }

    /// App Lock keeps the archive open. Unlock therefore has to resume the
    /// network queue even when there will be no new archive-open notification.
    pub fn resume_page_summaries(&self) {
        if let Some(vault) = self.current_vault()
            && let Ok(config) = vault_core::load_config(vault.paths())
        {
            crate::intelligence::maybe_spawn_content_fetch_drain(&vault, &config);
        }
    }

    /// A pause changes the batch's group without writing individual queue rows.
    pub fn notify_queue_controls_changed(&self) {
        if let Some(vault) = self.current_vault() {
            crate::data_kinds::backups::notify_browsing_tasks(&self.conversations, vault.paths());
        }
    }

    /// Status reads inspect an existing handle without opening storage or the keychain.
    pub fn current_vault(&self) -> Option<Vault> {
        let state = self.inner.0.lock().expect("session state");
        if state.transition == Transition::Closing {
            return None;
        }
        state.vault.clone().filter(|v| v.store().is_open())
    }

    /// Include the old owner while close is saving its last readable handle.
    pub fn owner_for_exit(&self) -> Option<Vault> {
        self.inner.0.lock().expect("session state").vault.clone().filter(|v| v.store().is_open())
    }

    /// Ported writes may proceed without the password. Their optional legacy
    /// follow-up work must report migration unavailability in that case.
    pub fn typed_password(&self) -> Option<String> {
        self.inner.0.lock().expect("session state").password.as_ref().map(|value| value.to_string())
    }

    pub fn reserve_owner(&self, owner: Arc<vault_store::OwnerLock>) {
        self.inner.0.lock().expect("session state").owner = Some(owner);
    }

    /// Mark startup before spawning its blocking job, so immediate UI reads wait.
    pub fn begin_startup(&self) {
        let mut state = self.inner.0.lock().expect("session state");
        state.result = Arc::default();
        state.transition = Transition::Opening;
    }
    pub fn abort_startup(&self, reason: String) {
        let _ = self.finish_open(Err(reason));
    }
    pub fn finish_startup(&self) -> Result<Vault, String> {
        self.complete_open(|| self.resolve_background(true))
    }
    fn resolve_background(&self, keychain: bool) -> Result<Vault, String> {
        let paths = vault_core::project_paths().map_err(|e| e.to_string())?;
        self.recover_pending_archive(&paths)?;
        let config = vault_core::load_config(&paths).map_err(|e| e.to_string())?;
        self.resolve_store(paths, config, keychain)
    }
    pub fn vault(&self) -> Result<Vault, String> {
        let paths = vault_core::project_paths().map_err(|e| e.to_string())?;
        self.recover_pending_archive(&paths)?;
        let config = vault_core::load_config(&paths).map_err(|e| e.to_string())?;
        vault_core::ensure_app_lock_unlocked(&paths, &config).map_err(|e| e.to_string())?;
        self.load_vault(paths, config)
    }
    pub fn background_vault(&self) -> Result<Vault, String> {
        self.open(|| self.resolve_background(false))
    }
    fn load_vault(&self, paths: ProjectPaths, config: AppConfig) -> Result<Vault, String> {
        self.open(|| self.resolve_store(paths, config, false))
    }
    fn resolve_store(
        &self,
        paths: ProjectPaths,
        config: AppConfig,
        keychain: bool,
    ) -> Result<Vault, String> {
        let (current, password, key) = {
            let state = self.inner.0.lock().expect("session state");
            (state.vault.clone(), state.password.clone(), state.data_key.clone())
        };
        if let Some(vault) = current.filter(|v| v.store().is_open()) {
            return Ok(vault.with_config(config));
        }
        let config = if self.recover_pending_archive(&paths)? {
            vault_core::load_config(&paths).map_err(|e| e.to_string())?
        } else {
            config
        };
        require_native_archive(&paths)?;
        if !config.initialized {
            return Err("archive-uninitialized: archive has not been initialized".into());
        }
        if config.archive_mode == ArchiveMode::Plaintext || password.is_some() || key.is_some() {
            return self.open_store(paths, config, password, key);
        }
        if keychain {
            self.open_keychain(paths, config)
        } else {
            Err(self
                .inner
                .0
                .lock()
                .expect("session state")
                .last_error
                .clone()
                .unwrap_or_else(|| "archive-password-required: unlock the archive first".into()))
        }
    }

    fn open(&self, work: impl FnOnce() -> Result<Vault, String>) -> Result<Vault, String> {
        self.open_with(work, false)
    }
    fn open_with(
        &self,
        work: impl FnOnce() -> Result<Vault, String>,
        credentials: bool,
    ) -> Result<Vault, String> {
        loop {
            let mut state = self.inner.0.lock().expect("session state");
            if state.transition == Transition::Maintaining {
                // The replacement is published before the lease ends; then this looks again.
                state.parked += 1;
                let mut state = self.inner.1.wait(state).expect("session state");
                state.parked -= 1;
                drop(state);
                continue;
            }
            if state.transition == Transition::Closing {
                return Err("archive-busy: archive is closing".into());
            }
            if state.transition == Transition::Opening {
                let attempt = state.result.clone();
                drop(state);
                let result = attempt.wait();
                if !credentials {
                    return result;
                }
                // A password, or the keychain, still has to be tried after another attempt
                // ends: one without them can only have answered that a password is needed.
                continue;
            }
            state.result = Arc::default();
            state.transition = Transition::Opening;
            drop(state);
            return self.complete_open(work);
        }
    }
    fn complete_open(&self, work: impl FnOnce() -> Result<Vault, String>) -> Result<Vault, String> {
        let guard = OpeningGuard::new(self);
        guard.finish(work())
    }
    fn finish_open(&self, result: Result<Vault, String>) -> Result<Vault, String> {
        let mut state = self.inner.0.lock().expect("session state");
        state.last_error = result.as_ref().err().cloned();
        state.result.finish(result.clone());
        state.transition = Transition::Idle;
        self.inner.1.notify_all();
        result
    }
    pub fn open_password(
        &self,
        paths: ProjectPaths,
        config: AppConfig,
        password: String,
    ) -> Result<Vault, String> {
        self.open_with(
            || self.open_store(paths, config, Some(Zeroizing::new(password)), None),
            true,
        )
    }
    fn open_store(
        &self,
        paths: ProjectPaths,
        config: AppConfig,
        password: Option<Zeroizing<String>>,
        key: Option<Arc<DataKey>>,
    ) -> Result<Vault, String> {
        let remember = config.remember_database_key_in_keyring;
        self.open_store_with_policy(paths, config, password, key, remember)
    }
    fn open_store_with_policy(
        &self,
        paths: ProjectPaths,
        config: AppConfig,
        password: Option<Zeroizing<String>>,
        mut key: Option<Arc<DataKey>>,
        remember: bool,
    ) -> Result<Vault, String> {
        let mut laps = laps::Laps::start();
        let config = if self.recover_pending_archive(&paths)? {
            vault_core::load_config(&paths).map_err(|e| e.to_string())?
        } else {
            config
        };
        require_native_archive(&paths)?;
        laps.end("recovery");
        let (current, owner) = {
            let state = self.inner.0.lock().expect("session state");
            (state.vault.clone(), state.owner.clone())
        };
        let vault = if let Some(current) = current.filter(|v| v.store().is_open()) {
            if config.archive_mode == ArchiveMode::Encrypted
                && let Some(password) = &password
            {
                key = Some(Arc::new(
                    Vault::unlock_data_key(&paths, password).map_err(|e| e.to_string())?,
                ));
            }
            current.with_config(config.clone())
        } else if config.archive_mode == ArchiveMode::Plaintext {
            Vault::open_owned(paths, config.clone(), None, owner).map_err(|e| e.to_string())?
        } else if let Some(password) = &password {
            let (vault, data) = Vault::open_password(paths, config.clone(), password, owner)
                .map_err(|e| e.to_string())?;
            key = Some(Arc::new(data));
            vault
        } else {
            if !paths.artifact_path(vault_layout::ArtifactId::Envelope).is_file() {
                return Err(
                    "envelope-missing: the encrypted archive's key envelope is missing".into()
                );
            }
            let data = key.as_ref().ok_or("database key is required for encrypted archives")?;
            Vault::open_owned(paths, config.clone(), Some(data), owner)
                .map_err(|e| e.to_string())?
        };
        laps.end("archive");
        // Remembering the key spares the password next time; it is never a condition for this
        // one. A keychain that refuses it leaves the next start asking for the password.
        if remember
            && let Some(key) = &key
            && let Err(error) = crate::security::store_data_key_in_keyring(key)
        {
            eprintln!("PathKeep could not keep the archive key in the keychain: {error:#}");
        }
        laps.end("keychain");
        let mut state = self.inner.0.lock().expect("session state");
        if password.is_some() {
            state.password = password;
        }
        if key.is_some() {
            state.data_key = key;
        }
        crate::data_kinds::backups::observe_availability(self, &vault);
        state.vault = Some(vault.clone());
        drop(state);
        laps.end("availability");
        if let Err(error) = crate::data_kinds::prepare_view(&vault, &vault.config().capture_policy)
        {
            eprintln!("PathKeep could not prepare retained conversations: {error:#}");
        }
        laps.end("conversations");
        if let Err(error) = crate::data_kinds::backups::recover(self, &vault) {
            eprintln!("PathKeep could not resume conversation backup: {error:#}");
        }
        laps.end("backup");
        if vault.config().agent_viewer.build_semantic_index {
            crate::data_kinds::semantic::update_if_needed(
                &vault,
                crate::data_kinds::backups::owner_events(self),
            );
        }
        laps.end("semantic");
        if let Err(error) = crate::intelligence::resume_insights(&vault) {
            eprintln!("PathKeep could not resume Insights work: {error:#}");
        }
        laps.end("insights");
        if let Err(error) = crate::intelligence::resume_index_work(&vault) {
            eprintln!("PathKeep could not resume semantic index work: {error:#}");
        }
        laps.end("semantic index");
        // In the background: a release with a newer public suffix list splits the pages written
        // before it into sites again, and whole-site stars follow them; Insights' recent ranges
        // kept on another day are built for today. Nothing is read or built when both are current.
        self.start_open_work(vault.clone(), true);
        laps.end("start background work");
        log::info!(target: "pathkeep::archive_open", "archive open: {laps}");
        Ok(vault)
    }

    fn start_open_work(&self, opened: Vault, warm_browsing: bool) {
        let started =
            std::thread::Builder::new().name("pathkeep-on-open".into()).spawn(move || {
                // A backlog sweep must not stand in front of the other open work.
                let summaries = opened.clone();
                let summaries = std::thread::Builder::new()
                    .name("page-summaries-open".into())
                    .spawn(move || crate::intelligence::open_page_summaries(&summaries));
                if !opened.store().is_open() {
                    return;
                }
                if warm_browsing
                    && let Err(error) = vault_core::archive::sites::resplit_if_list_changed(&opened)
                {
                    eprintln!("PathKeep could not split pages into sites again: {error:#}");
                }
                if warm_browsing
                    && let Err(error) =
                        vault_core::intelligence::warm_recent_overviews_if_stale(&opened)
                {
                    eprintln!("PathKeep could not prepare Insights' recent ranges: {error:#}");
                }
                let maintain = || -> agent_history::Result<()> {
                    if opened.conversation_availability().is_ok()
                        && opened.has_saved_transcripts()?
                    {
                        opened.agent_history()?.maintain_retained_heads()?;
                    }
                    Ok(())
                };
                if let Err(error) = maintain()
                    && !matches!(error, agent_history::Error::Cancelled)
                {
                    log::warn!("Retained conversation maintenance: {error}");
                }
                match summaries {
                    Ok(thread) => {
                        let _ = thread.join();
                    }
                    Err(error) => eprintln!("Could not start page summaries: {error}"),
                }
            });
        match started {
            Ok(work) => self.inner.0.lock().expect("session state").open_work = Some(work),
            Err(error) => eprintln!("PathKeep could not start its work on open: {error}"),
        }
    }
    /// Waits for the work the last open started in the background. It writes to the archive
    /// shortly after the open returns (on a new archive it records the public suffix list it
    /// split sites with), so a test that compares the archive's bytes before and after something
    /// waits for it first, or counts that write as the change. On GitHub's Windows runner it
    /// landed after the first comparison (2026-11-28).
    pub fn wait_for_open_work(&self) {
        let work = self.inner.0.lock().expect("session state").open_work.take();
        if let Some(work) = work {
            let _ = work.join();
        }
    }
    /// Auto-unlock never returns key material, even to the desktop facade. It brings the
    /// keychain's key, so like a password it does not take the answer of an open already running
    /// (a command that needs the archive while the window loads): that open had no key, and the
    /// window, which asks the keychain once, would ask for a password the keychain holds.
    pub fn unlock_from_keychain(&self) -> Result<(), String> {
        self.open_with(
            || {
                let paths = vault_core::project_paths().map_err(|e| e.to_string())?;
                self.recover_pending_archive(&paths)?;
                let config = vault_core::load_config(&paths).map_err(|e| e.to_string())?;
                if let Some(vault) = self.current_vault() {
                    return Ok(vault.with_config(config));
                }
                self.open_keychain(paths, config)
            },
            true,
        )?;
        Ok(())
    }
    fn open_keychain(&self, paths: ProjectPaths, config: AppConfig) -> Result<Vault, String> {
        let remembered = config.remember_database_key_in_keyring;
        let vault = self.open_from_keychain(paths.clone(), config)?;
        // The keychain opened the archive while the settings said the key is not kept there:
        // before 2026-12-13 the unlock screen stored it without saying so. The settings now say
        // it is, so Settings tells the truth and "forget" there removes it.
        if !remembered {
            let control = vault_core::ControlGate::acquire(&paths);
            let saved = vault_core::load_config(&paths).and_then(|mut next| {
                next.remember_database_key_in_keyring = true;
                vault_core::save_config(&control, &next)
            });
            drop(control);
            if let Err(error) = saved {
                eprintln!(
                    "PathKeep could not record that the archive key is in the keychain: {error:#}"
                );
            }
        }
        Ok(vault)
    }
    fn open_from_keychain(&self, paths: ProjectPaths, config: AppConfig) -> Result<Vault, String> {
        let text = crate::read_database_key_from_keyring()
            .map_err(|e| format!("keychain-unavailable: {e}"))?
            .ok_or("keychain-key-missing: no archive key is stored")?;
        if paths.artifact_path(vault_layout::ArtifactId::Envelope).exists()
            && let Ok(key) = decode_data_key(&text)
        {
            match self.open_store_with_policy(
                paths.clone(),
                config.clone(),
                None,
                Some(Arc::new(key)),
                false,
            ) {
                Ok(vault) => Ok(vault),
                Err(key_error) => {
                    // Old passwords can themselves be 64 hexadecimal characters.
                    // Authenticate the envelope before treating a failed key as a password.
                    if Vault::unlock_data_key(&paths, &text).is_err() {
                        return Err(key_error);
                    }
                    self.open_store_with_policy(paths, config, Some(text), None, true)
                }
            }
        } else {
            self.open_store_with_policy(paths, config, Some(text), None, true)
        }
    }

    pub fn update_password(&self, password: Option<String>) -> Result<(), String> {
        let Some(password) = password else {
            return self.close_vault().map_err(|e| e.to_string());
        };
        let paths = vault_core::project_paths().map_err(|e| e.to_string())?;
        let config = vault_core::load_config(&paths).map_err(|e| e.to_string())?;
        if config.initialized {
            self.open_password(paths, config, password)?;
        } else {
            self.inner.0.lock().expect("session state").password = Some(Zeroizing::new(password));
        }
        Ok(())
    }
    /// A synchronous wipe rollback retains the prior unlock, including a keychain-only session.
    pub fn wipe(&self, confirmation: &str) -> anyhow::Result<vault_core::WipeReport> {
        let password = self.typed_password().map(Zeroizing::new);
        let key = self.data_key();
        let result = crate::wipe_all_data(confirmation, || self.close_vault());
        if result.as_ref().is_err_and(|e| e.to_string().starts_with("archive-wipe-rolled-back:"))
            && self.current_vault().is_none()
        {
            let paths = vault_core::project_paths()?;
            let config = vault_core::load_config(&paths)?;
            self.open(|| self.open_store(paths, config, password, key))
                .map_err(anyhow::Error::msg)?;
        }
        result
    }

    pub fn close_vault(&self) -> anyhow::Result<()> {
        let (lock, ready) = &*self.inner;
        let mut state = lock.lock().expect("session state");
        // A close during maintenance would end the lease's hold on opens early: it waits, and
        // closes what the operation published.
        while matches!(state.transition, Transition::Opening | Transition::Maintaining) {
            let maintaining = state.transition == Transition::Maintaining;
            state.parked += usize::from(maintaining);
            state = ready.wait(state).expect("session state");
            state.parked -= usize::from(maintaining);
        }
        if state.transition == Transition::Closing {
            anyhow::bail!("archive-busy: archive is closing");
        }
        state.transition = Transition::Closing;
        let vault = state.vault.clone();
        drop(state);
        let result = vault.as_ref().map_or(Ok(()), |v| v.close().map_err(anyhow::Error::new));
        let retired = result.is_ok() || vault.as_ref().is_none_or(|v| !v.store().is_open());
        if retired && let Some(v) = &vault {
            crate::data_kinds::delivery::revoke(&v.paths().app_root);
        }
        let mut state = lock.lock().expect("session state");
        if retired {
            state.vault = None;
            state.password = None;
            state.data_key = None;
            state.last_error = None;
            state.result = Arc::default();
        } else {
            state.vault = vault;
        }
        state.transition = Transition::Idle;
        ready.notify_all();
        result
    }
}

fn require_native_archive(paths: &ProjectPaths) -> Result<(), String> {
    if paths.legacy_archive_path().exists() && !paths.native_archive_path().exists() {
        return Err("archive-conversion-required: preview and convert the SQLCipher archive before opening it".into());
    }
    Ok(())
}
struct OpeningGuard<'a> {
    session: &'a VaultSession,
    finished: bool,
}
impl<'a> OpeningGuard<'a> {
    fn new(session: &'a VaultSession) -> Self {
        Self { session, finished: false }
    }
    fn finish(mut self, result: Result<Vault, String>) -> Result<Vault, String> {
        self.finished = true;
        self.session.finish_open(result)
    }
}
impl Drop for OpeningGuard<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self
                .session
                .finish_open(Err("archive-open-panicked: storage opening was interrupted".into()));
        }
    }
}

fn decode_data_key(text: &str) -> Result<DataKey, String> {
    if text.len() != 64 || !text.is_ascii() {
        return Err("invalid-keychain-key: invalid data key".into());
    }
    let mut key = Zeroizing::new([0; 32]);
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16)
            .map_err(|_| "invalid-keychain-key: invalid data key")?;
    }
    Ok(DataKey::from_bytes(key))
}
pub(crate) fn encode_data_key(key: &DataKey) -> Zeroizing<String> {
    use std::fmt::Write;
    let mut text = Zeroizing::new(String::with_capacity(64));
    for byte in key.expose_bytes() {
        write!(text, "{byte:02x}").unwrap();
    }
    text
}

/// The archive change went through, but the keychain could not be made to match it. Callers
/// that can say so in their own words (a password change ends with a warning, not an error)
/// tell this apart from a change that failed.
#[derive(Debug)]
pub struct KeychainNotUpdated(pub anyhow::Error);

/// What the keychain holds once [`VaultSession::install_archive`] has put an archive in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeychainAfterInstall {
    /// The archive's key, asked for with this change; a refusal is [`KeychainNotUpdated`].
    Key,
    /// No key, asked for with this change; a clear that fails, or a keychain that cannot be
    /// reached, is [`KeychainNotUpdated`].
    Nothing,
    /// What the installed archive's settings say, nobody having asked for a change (a restore,
    /// an upgrade, a move): its key when they say to remember it; otherwise a key the keychain
    /// shows is removed. A keychain that refuses either is left as it is and never fails the
    /// change: the archive is already in place, and saying the restore failed would have the
    /// user run it again over the one it installed.
    AsSaved,
}

impl std::fmt::Display for KeychainNotUpdated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "archive-installed-keychain-unavailable: the archive was installed, but its remembered key could not be updated: {}",
            self.0
        )
    }
}

impl std::error::Error for KeychainNotUpdated {}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod recovery_tests;
