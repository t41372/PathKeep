//! Responsibilities: open standalone archives and attach conversation services to their storage owner.
//! Not responsible for: source discovery, native parsing, UI policy or harness mutation.
//!
//! Raw evidence and normalized queries use separate stores, under the two roles PathKeep's own
//! archive gives them (`Db::AgentHistoryEvidence`, `Db::AgentHistoryReadModel`) and at the same
//! paths. A standalone archive has its own data key, which keeps it independent from PathKeep's
//! browser vault and assistant runtime.
mod attachment_counts;
mod attachment_outcomes;
mod batch_references;
pub(crate) use batch_references::{BatchReference, ReferenceReceipt};
mod capture_batch;
mod capture_memberships;
pub(crate) use capture_memberships::EvidenceReceipts;
mod capture_chunks;
pub(crate) use capture_batch::{BatchFile, EvidenceBatch, LaneStage, NativeBytes, WriteBatch};
mod capture_facts;
pub(crate) use capture_facts::{classified_unchanged, remember_facts};
mod capture_notes;
pub(crate) use capture_chunks::{CaptureChunks, EVIDENCE_WRITE_BYTES, Payload, SliceCodec};
pub(crate) use capture_notes::record_notes;
mod comparison;
mod conversation;
pub(crate) use conversation::FirstRecord;
#[cfg(test)]
mod damage_tests;
mod durability;
mod generations;
mod identity_changes;
pub(crate) use identity_changes::{
    BatchMember, MemberNotes, MemberReceipt, MembershipInput, MembershipRun,
};
pub(crate) mod lifetime;
mod lineage;
pub(crate) use lineage::RolloutBoundary;
mod maintenance;
#[cfg(test)]
mod membership_tests;
pub mod move_import;
mod observations;
pub(crate) mod parse_gaps;
pub(crate) mod projection;
mod published_rename;
pub(crate) use published_rename::PublishedRename;
#[cfg(test)]
mod read_concurrency_tests;
mod readback;
mod reader;
pub(crate) use readback::VerifiedRevision;
pub mod reader_probe;
mod references;
pub(crate) use references::{Occurrence, ReferenceBatch, reference_key};
mod reports;
mod retained_input;
mod retention;
mod retired_memberships;
mod revisions;
mod run_files;
pub mod salvage;
mod schema;
mod selection;
mod sources;
pub(crate) use sources::descriptor;
pub(crate) use sources::effective_last_seen;
pub(crate) use sources::{Admission, kind_name as source_kind};
mod standalone;
mod user_state;

pub use lifetime::ArchivePause;

pub use observations::FolderObservation;
pub use projection::ProjectionAttempt;
pub use reader::RawReader;
pub(crate) use reader::{expired_read, verify_retained};
pub use reports::BackupRun;
pub(crate) use reports::EncodedReport;
pub(crate) use retained_input::{RetainedInput, RevisionInput};
pub use retention::SLICE_BYTES;
pub(crate) use revisions::NativeEvidence;
pub use revisions::{RevisionInfo, RevisionOutcome, SourceInfo};
pub use schema::{legacy_reader_steps, schema_steps};
pub use user_state::ConversationMark;

use crate::{Error, Result};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicBool},
};
use vault_store::{Db, Store};

/// Resources authorized by the owner of the store. Only an encrypted index needs a subkey.
pub struct AgentHistoryResources {
    /// Dedicated rebuildable directory. Synchronization may replace its contents.
    pub search_path: PathBuf,
    pub search_key: Option<vault_crypto::SubKey>,
}

/// A single owner keeps evidence, projections and the selected encryption mode consistent.
/// Open and query it from blocking workers; the storage facade owns its database threads.
pub struct Archive {
    reader_instance: String,
    pub(crate) store: Arc<Store>,
    pub(crate) search_path: PathBuf,
    pub(crate) search_key: Mutex<Option<Arc<vault_crypto::SubKey>>>,
    pub(crate) jobs: Arc<lifetime::Jobs>,
    pub(crate) source_files: crate::capture::files::SourceFiles,
    pub(crate) root: PathBuf,
    pub(crate) search_switch: Mutex<()>,
    pub(crate) search_reads: std::sync::RwLock<()>,
    pub(crate) search_gate: Mutex<()>,
    pub(crate) insights: Mutex<crate::insights::Cache>,
    pub(crate) projects: Mutex<crate::projects::Cache>,
    pub(crate) chat_days: Arc<Mutex<crate::chats::DayCounts>>,
    pub(crate) initial_search: crate::search::InitialSearch,
    pub(crate) reader_finalization_pending: AtomicBool,
    /// Held by the single capture producer while sources are recording dirty tickets.
    pub(crate) reader_publication_time: crate::capture::PhaseTimer,
    pub(crate) membership_time: crate::capture::PhaseTimer,
    pub(crate) reader_capture_batch: Mutex<()>,
    pub(crate) run_files: Arc<Mutex<run_files::RunFiles>>,
    pub(crate) antigravity_catalogues:
        Mutex<Option<crate::adapters::antigravity::catalogue::Catalogues>>,
    /// The publication gate serializes head switches. Initialize the notification
    /// count from this generation once, then apply only the switched heads' delta.
    pub(crate) awaiting_reader_heads: Mutex<Option<i64>>,
    state_mirror_pending: AtomicBool,
    pub(crate) state_gate: Mutex<()>,
    pub(crate) publication_gate: Mutex<()>,
    readback_gate: Mutex<()>,
    /// The last coverage answer and the read-model identity it was read under. Every
    /// search ends by asking; with nothing written since, the answer stands.
    pub(crate) coverage: Mutex<Option<(Arc<()>, crate::query::PartlyRead)>>,
}

impl Archive {
    /// Recovers an owner's existing conversation roles without opening another store.
    /// The owner serializes attachment and drains file users before closing the store.
    pub fn from_store(store: Arc<Store>, resources: AgentHistoryResources) -> Result<Self> {
        Self::from_store_controlled(store, resources, &vault_store::CancelToken::new())
    }
    /// Owner attachment keeps this token reachable while recovery is outside the slot lock.
    pub fn from_store_controlled(
        store: Arc<Store>,
        resources: AgentHistoryResources,
        cancel: &vault_store::CancelToken,
    ) -> Result<Self> {
        cancel.check().map_err(|_| Error::Cancelled)?;
        let archive = Self::bind_store(store, resources)?;
        let evidence = |e| archive.recovery_error(Db::AgentHistoryEvidence, e);
        let model = |e| archive.recovery_error(Db::AgentHistoryReadModel, e);
        archive.recover_unfinished_revisions().map_err(evidence)?;
        archive.reclaim_slices_with_cancel(cancel).map_err(evidence)?;
        archive.recover_projection_work().map_err(model)?;
        archive.recover_attachment_counts().map_err(model)?;
        archive.recover_retired_memberships()?;
        archive
            .store
            .write(Db::AgentHistoryReadModel, vault_store::Priority::Batch, |tx| {
                tx.execute(
                    "INSERT OR IGNORE INTO ah_reader_retired(publication)
                     SELECT publication FROM ah_reader_build",
                    (),
                )?;
                tx.execute("DELETE FROM ah_reader_build", ())?;
                tx.execute(
                    "UPDATE ah_reader_version SET state='retired' WHERE state='repairing'",
                    (),
                )?;
                tx.report_reader_repair(|| {
                    crate::read_model::publication::reader_repair_required(tx)
                });
                Ok(())
            })
            .map_err(|e| {
                archive.store.role_error(
                    e,
                    Db::AgentHistoryReadModel,
                    vault_store::OpenStage::Recover,
                )
            })?;
        // A parked conversation has its own repair path; the other heads can serve immediately.
        archive.upgrade_reader_versions(cancel).map_err(model)?;
        archive.recover_reader_heads(cancel).map_err(model)?;
        if let Err(error) = archive.collect_reader_garbage(cancel) {
            cancel.check().map_err(|_| Error::Cancelled)?;
            eprintln!("Deferred conversation reader collection during attachment: {error}");
        }
        archive.recover_backup_runs().map_err(evidence)?;
        // Replay touches both databases and marks failures at the individual request.
        archive.synchronize_user_state()?;
        Ok(archive)
    }

    /// A private reader repair uses the same owned handles without running backup
    /// recovery, mark replay, or any other evidence writer on the staged pair.
    pub(crate) fn bind_store(store: Arc<Store>, resources: AgentHistoryResources) -> Result<Self> {
        let root = fs::canonicalize(store.owner()?.root())?;
        for role in [Db::AgentHistoryEvidence, Db::AgentHistoryReadModel] {
            let encrypted = store.database_encrypted(role).ok_or_else(|| {
                Error::InvalidArchive(format!("missing conversation role {role:?}"))
            })?;
            if encrypted != resources.search_key.is_some() {
                return Err(Error::InvalidInput(
                    "search and conversation databases require the same encryption mode".into(),
                ));
            }
        }
        if resources
            .search_key
            .as_ref()
            .is_some_and(|key| key.purpose() != vault_crypto::KeyPurpose::AgentHistorySearchIndex)
        {
            return Err(Error::InvalidInput("incorrect conversation search key purpose".into()));
        }
        let reader_instance = store.read(Db::AgentHistoryReadModel, |s| {
            s.query_one("SELECT instance FROM ah_reader_instance WHERE id=1", (), |r| {
                Ok(r.get::<String>(0)?)
            })
        })?;
        let jobs = Arc::new(lifetime::Jobs::new(store.clone()));
        Ok(Self {
            reader_instance,
            store,
            search_path: resources.search_path,
            search_key: Mutex::new(resources.search_key.map(Arc::new)),
            jobs,
            source_files: Default::default(),
            root,
            search_switch: Default::default(),
            search_reads: Default::default(),
            search_gate: Mutex::new(()),
            insights: Default::default(),
            projects: Default::default(),
            chat_days: Default::default(),
            initial_search: Default::default(),
            reader_finalization_pending: AtomicBool::new(false),
            reader_capture_batch: Mutex::new(()),
            run_files: Default::default(),
            reader_publication_time: Default::default(),
            membership_time: Default::default(),
            antigravity_catalogues: Mutex::default(),
            awaiting_reader_heads: Mutex::new(None),
            state_mirror_pending: AtomicBool::new(false),
            state_gate: Mutex::new(()),
            publication_gate: Mutex::new(()),
            readback_gate: Mutex::new(()),
            coverage: Mutex::new(None),
        })
    }

    /// Derived search addresses are valid only for the reader that allocated them.
    pub fn reader_instance(&self) -> &str {
        &self.reader_instance
    }

    /// Identifies the explicitly selected archive without exposing keys or source data.
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub(crate) fn recovery_error(&self, role: Db, error: Error) -> Error {
        let cause = match error {
            Error::Cancelled => return Error::Cancelled,
            Error::Store(cause) => cause,
            other => vault_store::Error::Operation(Box::new(other)),
        };
        self.store.role_error(cause, role, vault_store::OpenStage::Recover).into()
    }
}
