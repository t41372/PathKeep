//! Check the inventory snapshot against indexed archive keys before publication.
//! A reference captured earlier in the run may have changed a planned admission.
use crate::{Archive, Result};
use std::collections::HashMap;
use vault_store::{Db, OptionalRow, params};

pub(super) struct Check {
    pub index: usize,
    pub source: String,
    pub previous: Option<i64>,
    pub digest: Option<String>,
    pub kind: String,
    pub conversation: Option<String>,
    pub reserved: bool,
    pub reference: bool,
}

pub(super) struct Prior {
    pub revision: i64,
    pub same_bytes: bool,
}

pub(super) fn inspect(
    archive: &Archive,
    checks: Vec<Check>,
) -> Result<(HashMap<String, Prior>, std::collections::HashSet<usize>)> {
    let result = archive.store.read(Db::AgentHistoryEvidence, move |tx| {
        let mut rejected = std::collections::HashSet::new();
        let mut references = HashMap::new();
        let mut owner =
            tx.prepare("SELECT latest_revision_id,kind,missing_since FROM ah_sources WHERE id=?1")?;
        let mut membership =
            tx.prepare("SELECT conversation_id FROM ah_source_conversations WHERE source_id=?1")?;
        let mut duplicate = tx.prepare(
            "SELECT EXISTS(SELECT 1 FROM ah_revisions
            WHERE source_id=?1 AND digest=?2 AND state='complete' AND bytes_retained=1)",
        )?;
        for item in checks {
            let current = owner
                .query_one([item.source.as_str()], |r| {
                    Ok((r.get::<Option<i64>>(0)?, r.get::<String>(1)?, r.get::<Option<i64>>(2)?))
                })
                .optional()?;
            let Some((head, kind, missing)) = current else {
                if item.previous.is_some() {
                    rejected.insert(item.index);
                    continue;
                }
                continue;
            };
            if kind != item.kind || missing.is_some() {
                rejected.insert(item.index);
                continue;
            }

            let mut previous_digest = |digest: &str| {
                duplicate
                    .query_one(params![item.source.as_str(), digest], |r| Ok(r.get::<i64>(0)? != 0))
            };
            if item.reference
                && let Some(revision) = head
            {
                let digest = item.digest.as_deref().expect("inspected reference target");
                let same_bytes = tx.query_one(
                    "SELECT digest=?2 AND bytes_retained=1 FROM ah_revisions WHERE id=?1",
                    params![revision, digest],
                    |r| Ok(r.get::<i64>(0)? != 0),
                )?;
                if !same_bytes && previous_digest(digest)? {
                    rejected.insert(item.index);
                    continue;
                }
                references.insert(item.source, Prior { revision, same_bytes });
                continue;
            }
            if head != item.previous {
                rejected.insert(item.index);
                continue;
            }
            if head.is_none() {
                if !item.reserved {
                    rejected.insert(item.index);
                    continue;
                }
                continue;
            }
            let conversation = membership
                .query_one([item.source.as_str()], |r| Ok(r.get::<String>(0)?))
                .optional()?;
            if conversation != item.conversation {
                rejected.insert(item.index);
                continue;
            }
            if let Some(digest) = item.digest.as_deref()
                && previous_digest(digest)?
            {
                rejected.insert(item.index);
                continue;
            }
        }
        Ok((references, rejected))
    })?;
    Ok(result)
}
