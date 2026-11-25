//! Inspect the synthetic archive through its native store and protection mode.
use agent_history::{AgentHistoryResources, Archive};
use std::{path::Path, sync::Arc};
use vault_crypto::{DataKey, Envelope};
use vault_layout::ArtifactId;
use vault_store::{Config, Db, Priority, Store};

pub const ROLES: [Db; 2] = [Db::AgentHistoryEvidence, Db::AgentHistoryReadModel];

pub fn key(root: &Path) -> DataKey {
    let wrapped =
        vault_crypto::read_envelope_file(&root.join("agent-history-key.envelope")).unwrap();
    Envelope::parse(&wrapped).unwrap().unwrap(b"fixture").unwrap()
}

pub fn open(root: &Path, encrypted: bool) -> (Archive, Arc<Store>) {
    let mut config = Config::new(root);
    config.databases = vec![Db::Scratch, ROLES[0], ROLES[1]];
    config.required_existing = ROLES.to_vec();
    config.owner = Some(Arc::new(vault_store::OwnerLock::acquire(root).unwrap()));
    let master = encrypted.then(|| key(root));
    for role in config.databases.clone() {
        if role != Db::Scratch {
            config.migrations.register(role, agent_history::schema_steps(role));
        }
        config.keys[role as usize] = master
            .as_ref()
            .map(|k| *k.derive(vault_layout::database_spec(role).key).expose_bytes());
    }
    let spill_key = DataKey::from_bytes(zeroize::Zeroizing::new([37; 32]));
    config.io =
        Some(vault_crypto::TempCryptIo::new(master.as_ref().unwrap_or(&spill_key)).unwrap());
    let search = ArtifactId::AgentHistorySearch;
    let resources = AgentHistoryResources {
        search_path: vault_layout::path(root, search),
        search_key: master.map(|k| k.derive(vault_layout::spec(search).file_key.unwrap())),
    };
    let store = Arc::new(Store::open(config).unwrap());
    (Archive::from_store(store.clone(), resources).unwrap(), store)
}

pub fn sample(store: &Store, enable: bool) -> [u64; 2] {
    ROLES.map(|db| {
        let counts =
            store.write(db, Priority::Batch, move |s| s.sample_page_releases(enable)).unwrap();
        counts.windows(2).map(|pair| (pair[1] - pair[0]).max(0) as u64).sum()
    })
}
