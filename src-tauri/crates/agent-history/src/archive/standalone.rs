//! Owns the standalone profile's root reservation, format marker, envelope and store.
//! Shared recovery and conversation operations belong to the attached Archive.

use super::{AgentHistoryResources, Archive, durability, schema};

#[cfg(test)]
#[path = "initialization_tests.rs"]
mod initialization_tests;

use crate::{Error, Result};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::Arc,
};
use vault_crypto::{DataKey, Envelope, KdfParams, TempCryptIo};
use vault_store::{Config, Db, OwnerLock, Store};

const FORMAT_NAME: &str = "agent-history-format";
const FORMAT_BYTES: &[u8] = b"PathKeep Agent History\n1\n";
const PLAIN_FORMAT_BYTES: &[u8] = b"PathKeep Agent History\n1\nunencrypted\n";
const ENVELOPE_NAME: &str = "agent-history-key.envelope";

/// A PathKeep data folder is not a standalone archive, even when a standalone marker lies next
/// to its `config.json`. The app decides who may open that folder, by rules this crate does not
/// know, so nothing here opens a database in it.
fn reject_product_root(root: &Path) -> Result<()> {
    let control = vault_layout::path(root, vault_layout::ArtifactId::Config);
    if fs::symlink_metadata(control).is_ok() {
        return Err(Error::InvalidArchive(
            "this folder is a PathKeep data folder, not a standalone agent-history archive".into(),
        ));
    }
    Ok(())
}

impl Archive {
    /// The desktop already owns and has drained the product stores. Publish their standalone
    /// format marker and a separate copy of the password envelope before detaching the files.
    pub fn write_detached_control(root: &Path, envelope: Option<&Path>) -> Result<()> {
        private_directory(root)?;
        if let Some(envelope) = envelope {
            let bytes = vault_crypto::read_envelope_file(envelope)?;
            install_new_envelope(root, &Envelope::parse(&bytes)?)?;
        }
        write_marker(root, if envelope.is_some() { FORMAT_BYTES } else { PLAIN_FORMAT_BYTES })
    }

    /// Rejoin copies both roles through verified keyed ATTACH. The package stays usable until
    /// the owner has installed and verified its replacement.
    pub fn copy_detached_pair(
        root: &Path,
        password: &[u8],
        stage: &Path,
        key: Option<&DataKey>,
    ) -> Result<()> {
        let (source_key, encrypted) = Self::existing_key(root, password)?;
        let mut source = Config::new(root);
        source.databases = vec![Db::Scratch, Db::AgentHistoryEvidence, Db::AgentHistoryReadModel];
        source.required_existing = vec![Db::AgentHistoryEvidence, Db::AgentHistoryReadModel];
        source.migrations = super::schema::migrations();
        for role in source.databases.iter().copied() {
            reject_symlink(source.paths.get(role))?;
            if encrypted {
                source.keys[role as usize] =
                    Some(*source_key.derive(vault_layout::database_spec(role).key).expose_bytes());
            }
        }
        let _owner = OwnerLock::acquire(root)?;
        if super::reader_probe::probe_input(&source)?
            != super::reader_probe::ReaderGeneration::Current
        {
            return Err(vault_store::Error::Operation(
                "conversation-reader-replacement-required".into(),
            )
            .into());
        }
        // Ordinary attachment can perform recovery. Attach a private copy so
        // even a failed rejoin leaves the detached files undisturbed.
        let private = tempfile::tempdir_in(stage)?;
        for role in [Db::AgentHistoryEvidence, Db::AgentHistoryReadModel] {
            for suffix in vault_layout::database_spec(role)
                .companions
                .suffixes(vault_layout::CompanionUse::Install)
            {
                let name = format!("{}{suffix}", vault_layout::database_path(role));
                let original = root.join(&name);
                match fs::symlink_metadata(&original) {
                    Ok(m) if m.is_file() => {}
                    Ok(_) => {
                        return Err(Error::InvalidArchive("unexpected detached member".into()));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound && !suffix.is_empty() => {
                        continue;
                    }
                    Err(e) => return Err(e.into()),
                }
                vault_store::copy_archive_file(role.into(), &original, &private.path().join(name))?;
            }
        }
        Self::write_detached_control(
            private.path(),
            encrypted.then(|| root.join(ENVELOPE_NAME)).as_deref(),
        )?;
        let archive = Self::open(private.path(), password)?;
        let pause = archive.store.pause()?;
        for role in [Db::AgentHistoryEvidence, Db::AgentHistoryReadModel] {
            let derived =
                key.map(|k| *k.derive(vault_layout::database_spec(role).key).expose_bytes());
            pause.copy_database(
                role,
                stage.join(vault_layout::database_path(role)),
                derived,
                Default::default(),
                |_| {},
            )?;
        }
        Ok(())
    }
    /// Initializes an empty destination using the product's accepted password KDF.
    /// An existing archive or unrelated directory is never overwritten.
    pub fn create(root: &Path, password: &[u8]) -> Result<Self> {
        Self::create_with_params(root, password, KdfParams::RECOMMENDED)
    }

    /// Allows an embedding application to select explicit KDF parameters. Production
    /// callers should use `create`; integrity tests use a small KDF to test I/O cheaply.
    pub fn create_with_params(root: &Path, password: &[u8], params: KdfParams) -> Result<Self> {
        if password.is_empty() {
            return Err(Error::InvalidInput("an archive password is required".into()));
        }
        check_empty_destination(root)?;
        let (root, owner) = reserve_destination(root)?;
        // Derivation happens after reservation: another initializer cannot finish
        // while this one is spending time on the password KDF.
        let (envelope, key) = Envelope::create(password, params)?;
        install_new_envelope(&root, &envelope)?;
        let archive = Self::open_with_key(root, key, Some(owner), true)?;
        write_marker(&archive.root, FORMAT_BYTES)?;
        Ok(archive)
    }

    /// Creates an archive whose persistent evidence and derived files need no key.
    /// An ephemeral key still protects database spill files for this owner process.
    pub fn create_unencrypted(root: &Path) -> Result<Self> {
        check_empty_destination(root)?;
        let (root, owner) = reserve_destination(root)?;
        let archive = Self::open_with_key(root, temporary_key()?, Some(owner), false)?;
        write_marker(&archive.root, PLAIN_FORMAT_BYTES)?;
        Ok(archive)
    }

    /// Unlocks an existing recognized archive before opening any database. A wrong
    /// password cannot start migrations, create files or recover staging state.
    pub fn open(root: &Path, password: &[u8]) -> Result<Self> {
        let (key, encrypted) = Self::existing_key(root, password)?;
        let root = fs::canonicalize(root)?;
        Self::open_with_key(root, key, None, encrypted)
    }

    fn existing_key(root: &Path, password: &[u8]) -> Result<(DataKey, bool)> {
        reject_symlink(root)?;
        reject_product_root(root)?;
        let marker = root.join(FORMAT_NAME);
        reject_symlink(&marker)?;
        let mut bytes = Vec::new();
        File::open(&marker)
            .map_err(|_| Error::InvalidArchive("missing format marker".into()))?
            .take(128)
            .read_to_end(&mut bytes)?;
        if bytes != FORMAT_BYTES && bytes != PLAIN_FORMAT_BYTES {
            return Err(Error::InvalidArchive("unsupported format marker".into()));
        }
        let encrypted = bytes == FORMAT_BYTES;
        if !encrypted && !password.is_empty() {
            return Err(Error::ArchiveNotEncrypted);
        }
        if encrypted && password.is_empty() {
            return Err(Error::PasswordRequired);
        }
        let envelope_path = root.join(ENVELOPE_NAME);
        reject_symlink(&envelope_path)?;
        let key = if encrypted {
            Envelope::parse(&vault_crypto::read_envelope_file(&envelope_path)?)?.unwrap(password)?
        } else {
            temporary_key()?
        };
        Ok((key, encrypted))
    }

    fn open_with_key(
        root: PathBuf,
        key: DataKey,
        owner: Option<Arc<OwnerLock>>,
        encrypted: bool,
    ) -> Result<Self> {
        reject_symlink(&vault_layout::path(&root, vault_layout::ArtifactId::ArchiveRoot))?;
        reject_symlink(&vault_layout::path(&root, vault_layout::ArtifactId::DerivedRoot))?;
        let mut config = Config::new(&root);
        config.databases = vec![Db::AgentHistoryReadModel, Db::AgentHistoryEvidence, Db::Scratch];
        for db in config.databases.iter().copied() {
            reject_symlink(config.paths.get(db))?;
            if encrypted {
                config.keys[db as usize] =
                    Some(*key.derive(vault_layout::database_spec(db).key).expose_bytes());
            }
        }
        config.io = Some(TempCryptIo::new(&key).map_err(std::io::Error::other)?);
        config.readers_per_database = NonZeroUsize::new(2).unwrap();
        config.migrations = schema::migrations();
        let search = vault_layout::ArtifactId::AgentHistorySearch;
        let resources = AgentHistoryResources {
            search_path: vault_layout::path(&root, search),
            search_key: encrypted
                .then(|| key.derive(vault_layout::spec(search).file_key.expect("search purpose"))),
        };
        let existing = root.join(FORMAT_NAME).try_exists()?;
        if existing {
            config.required_existing = vec![Db::AgentHistoryEvidence, Db::AgentHistoryReadModel];
        }
        config.owner = owner;
        Self::from_store(Arc::new(Store::open(config)?), resources)
    }
}

fn check_empty_destination(root: &Path) -> Result<()> {
    reject_symlink(root)?;
    if root.exists() && (!root.is_dir() || fs::read_dir(root)?.next().is_some()) {
        return Err(Error::AlreadyExists("archive destination is not empty".into()));
    }
    Ok(())
}

fn reserve_destination(root: &Path) -> Result<(PathBuf, Arc<OwnerLock>)> {
    fs::create_dir_all(root)?;
    private_directory(root)?;
    let root = fs::canonicalize(root)?;
    reject_symlink(&vault_layout::path(&root, vault_layout::ArtifactId::ArchiveRoot))?;
    let owner = Arc::new(OwnerLock::acquire(&root)?);
    // The preflight observation may be stale. Under the ownership lock the only
    // allowed entries are the lock's own scaffolding, never an existing envelope.
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        if entry.file_name() != "archive" || !entry.file_type()?.is_dir() {
            return Err(Error::AlreadyExists(
                "archive destination changed before reservation".into(),
            ));
        }
    }
    for entry in fs::read_dir(vault_layout::path(&root, vault_layout::ArtifactId::ArchiveRoot))? {
        if entry?.file_name() != ".pk-owner.lock" {
            return Err(Error::AlreadyExists(
                "archive destination changed before reservation".into(),
            ));
        }
    }
    Ok((root, owner))
}

fn install_new_envelope(root: &Path, envelope: &Envelope) -> Result<()> {
    let path = root.join(ENVELOPE_NAME);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options.open(&path)?;
    output.write_all(&envelope.to_bytes())?;
    output.sync_all()?;
    drop(output);
    durability::sync_file(&path)?;
    durability::sync_directory(root)?;
    Ok(())
}

fn write_marker(root: &Path, bytes: &[u8]) -> Result<()> {
    let path = root.join(FORMAT_NAME);
    let temporary = root.join(".agent-history-format.tmp");
    let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    private_file(&temporary)?;
    durability::sync_file(&temporary)?;
    vault_fs::rename(&temporary, &path)?;
    durability::sync_directory(root)?;
    if let Some(parent) = root.parent() {
        durability::sync_directory(parent)?;
    }
    Ok(())
}

pub(super) fn reject_symlink(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err(Error::InvalidArchive("archive paths must not be symbolic links".into()))
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(unix)]
fn private_directory(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

#[cfg(not(unix))]
fn private_directory(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
fn private_file(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[cfg(not(unix))]
fn private_file(_path: &Path) -> Result<()> {
    Ok(())
}

fn temporary_key() -> Result<DataKey> {
    // Envelope creation obtains a random data key without exposing or persisting it.
    Ok(Envelope::create(
        b"ephemeral spill owner",
        KdfParams { memory_kib: 32, iterations: 1, lanes: 1 },
    )?
    .1)
}
