//! Decides which records of one file were inherited from another conversation
//! and so produce nothing of the file's own. The chat reducers own display,
//! turn boundaries and accounting.
use super::{
    SourceMember,
    codex_forks::{Fork, Key},
    fact_pages::{CopyBoundary, VersionInput},
};
use crate::Result;
use std::collections::HashSet;
use vault_store::{CancelToken, Session};

/// A published version of a resolved fork origin, compared record by record.
#[derive(Clone)]
pub(crate) struct ForkOrigin {
    pub(super) version: String,
    pub(super) records: u64,
}

/// The origin's saved versions a fork compares its records with. They decide which of its
/// records it copied, so the membership digest holds them too (`membership.rs`).
pub(super) fn fork_origins(tx: &Session<'_>, id: &str) -> vault_store::Result<Vec<ForkOrigin>> {
    tx.query(
        "SELECT v.token,v.records FROM ah_sessions s JOIN ah_reader_version v
        ON v.attempt=s.projection_id AND v.source=s.id AND v.state='published'
        WHERE s.conversation_id=?1",
        [id],
        |r| Ok(ForkOrigin { version: r.get(0)?, records: r.get::<i64>(1)? as u64 }),
    )
}

enum Inherited {
    None,
    Ordinals(std::ops::Range<u64>),
    Before(i64),
    CodexFork { candidates: u64, origin: HashSet<Key> },
    ForeignSession(String),
}

/// Ownership is resolved for one file. The display reducer still visits its whole history.
pub(crate) struct Ownership {
    local: Inherited,
    pub origins: Vec<ForkOrigin>,
    pub partial: bool,
    pub unknown: bool,
}

impl Ownership {
    pub(crate) fn independent(parent: Option<String>) -> Self {
        Self {
            local: parent.map_or(Inherited::None, Inherited::ForeignSession),
            origins: vec![],
            partial: false,
            unknown: false,
        }
    }

    pub fn resolve(
        a: super::ModelIo<'_, '_>,
        m: &SourceMember,
        input: &VersionInput,
        cancel: &CancelToken,
    ) -> Result<Self> {
        let unresolved = m.fork_id.is_none()
            && (m.relation.forked_from_native_id.is_some() || m.relation.fork_path.is_some());
        let mut ownership = Self {
            local: Inherited::None,
            origins: Vec::new(),
            partial: unresolved,
            unknown: unresolved,
        };
        if m.harness == "codex" {
            let owner = input.owner.clone();
            if let Some(fork) = a.read(move |tx| Fork::load(tx, &owner))? {
                let job =
                    crate::read_model::JobControl { cancel: cancel.clone(), ..Default::default() };
                ownership.local = Inherited::CodexFork {
                    candidates: fork.keys,
                    origin: fork.origin_keys(a.archive()?, &job)?,
                };
                return Ok(ownership);
            }
        }
        if let Some(id) = m.fork_id.clone() {
            ownership.origins = a.read(move |tx| fork_origins(tx, &id))?;
        }
        match m.harness.as_str() {
            "codex" | "pi" => {
                let version = input.owner.clone();
                let boundary = a.read(move |tx| super::fact_pages::copy_boundary(tx, &version))?;
                ownership.local = match boundary {
                    // The file says where its own history starts; no origin is needed.
                    Some(CopyBoundary::CodexOrdinal(n)) if n < input.records => {
                        ownership.partial = false;
                        ownership.unknown = false;
                        Inherited::Ordinals(0..n)
                    }
                    Some(CopyBoundary::PiHeaderTime(time)) => Inherited::Before(time),
                    _ => Inherited::None,
                };
            }
            "claude-code" => {
                let session =
                    m.relation.parent_native_id.as_ref().or(unresolved.then_some(&m.native_id));
                if let Some(session) = session {
                    ownership.local = Inherited::ForeignSession(session.clone());
                }
                ownership.unknown = false;
            }
            "deepseek" => {
                let version = input.owner.clone();
                let (after, unresolved_seed) =
                    a.read(move |tx| super::fact_pages::seed_cut(tx, &version))?;
                if after >= 0 {
                    ownership.local = Inherited::Ordinals(0..after as u64 + 1);
                }
                ownership.partial |= unresolved_seed;
                ownership.unknown |= unresolved_seed;
            }
            _ => {}
        }
        Ok(ownership)
    }

    pub fn has_copies(&self) -> bool {
        !matches!(self.local, Inherited::None) || !self.origins.is_empty()
    }

    pub fn fork_candidates(&self) -> u64 {
        match &self.local {
            Inherited::CodexFork { candidates, origin } if !origin.is_empty() => *candidates,
            _ => 0,
        }
    }

    pub fn inherited(
        &self,
        n: u64,
        time: Option<i64>,
        session: Option<&str>,
        fork_key: Option<&Key>,
    ) -> bool {
        match &self.local {
            Inherited::None => false,
            Inherited::CodexFork { origin, .. } => fork_key.is_some_and(|key| origin.contains(key)),
            Inherited::Ordinals(range) => range.contains(&n),
            Inherited::Before(header) => time.is_some_and(|at| at < *header),
            Inherited::ForeignSession(owner) => session.is_some_and(|id| id != owner),
        }
    }
}
