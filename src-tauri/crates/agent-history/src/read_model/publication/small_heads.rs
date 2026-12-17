//! Bind a bounded group of singleton reductions to its elected model versions.
//! Evidence and turn facts can arrive from the capture lanes. Branch walks and
//! oversized reductions retain the streamed, ticket-checked publication path.
use super::{DB, ModelIo, catalog, manifest, membership};
use crate::{Archive, Error, Result};
use sha2::Digest;
use std::collections::HashMap;
use vault_store::{CancelToken, OptionalRow, Priority, Session, params};

type Ticket = (String, String);
type Descriptor = (i64, String, String, String);

const SINGLE_SOURCE: &str = "SELECT s.revision_id,s.harness,s.source_root,s.relative_path,s.projection_id
                FROM ah_sessions s JOIN ah_reader_version v ON v.attempt=s.projection_id
                WHERE s.conversation_id=?1 AND s.conversation_current=1 AND v.state='published'
                AND CASE s.harness WHEN 'claude-code' THEN 1 WHEN 'codex' THEN 1 ELSE 0 END=1 AND v.leaf_count=-1 AND s.copy_of_source_id IS NULL
                AND s.forked_from_native_id IS NULL
                AND NOT EXISTS(SELECT 1 FROM ah_reader_head h CROSS JOIN ah_reader_member m ON m.publication=h.publication
                    WHERE h.conversation=?1 AND m.source=s.id AND m.version=v.token)
                AND NOT EXISTS(SELECT 1 FROM ah_sessions another WHERE another.conversation_id=?1 AND another.id<>s.id)";

impl Archive {
    pub(super) fn stage_small_heads(
        &self,
        tickets: Vec<Ticket>,
        cancel: &CancelToken,
    ) -> Result<Vec<Ticket>> {
        let (small, mut other) = self.store.read(DB, move |tx| {
            let mut small = Vec::new();
            let mut other = Vec::new();
            let mut find = tx.prepare(&format!(
                "{SINGLE_SOURCE} AND v.records<=16384 AND v.byte_len<=16777216 AND (s.lineage_base_native_id IS NULL
                 OR v.records+coalesce(json_extract(s.relation_json,'$.base_end_ordinal'),0)<=2048)"
            ))?;
            for ticket in tickets {
                let descriptor = find
                    .query_one([ticket.0.as_str()], |r| {
                        Ok(((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?), r.get::<i64>(4)?))
                    })
                    .optional()?;
                match descriptor {
                    Some(source) => small.push((ticket, source)),
                    None => other.push(ticket),
                }
            }
            Ok((small, other))
        })?;
        if small.is_empty() {
            return Ok(other);
        }
        let descriptors: Vec<Descriptor> =
            small.iter().map(|(_, (descriptor, _))| descriptor.clone()).collect();
        let facts = std::sync::Arc::new(self.member_facts(descriptors)?);
        let mut small = small.into_iter().peekable();
        while small.peek().is_some() {
            cancel.check()?;
            let mut group = Vec::new();
            let mut bytes = 0;
            {
                let cache = self.run_files.lock().expect("run files");
                while let Some((_, (_, attempt))) = small.peek() {
                    let size = cache.summary_size(*attempt) + 2048;
                    if !group.is_empty()
                        && (bytes + size > crate::capture::WRITE_BYTES || group.len() >= 32)
                    {
                        break;
                    }
                    bytes += size;
                    let ((id, ticket), (_, attempt)) = small.next().expect("prepared source");
                    group.push((id, ticket, attempt));
                }
            }
            let retries: Vec<_> =
                group.iter().map(|(id, ticket, _)| (id.clone(), ticket.clone())).collect();
            let facts = facts.clone();
            let control = cancel.clone();
            let summaries = self.run_files.clone();
            let result = self.store.write(DB, Priority::Batch, move |tx| {
                for (id, ticket, attempt) in group {
                    // Completed builds can resume at the switch. Leave reductions
                    // for unstarted tickets in the cache for that same finalizer.
                    if control.check().is_err() {
                        break;
                    }
                    let native = summaries.lock().expect("run files").take_summary(attempt);
                    let plan = prepare(tx, id, ticket, &facts, &control, native)
                        .map_err(crate::query::operation)?;
                    plan.install(tx, &control).map_err(crate::query::operation)?;
                }
                Ok(())
            });
            cancel.check()?;
            match result.map_err(Error::from) {
                Ok(()) => {}
                Err(e) if super::can_defer_reader_work(&e) => other.extend(retries),
                Err(e) => return Err(e),
            }
        }
        Ok(other)
    }
}

struct PreparedHead {
    native: Option<(crate::chats::NativeSummary, super::SourceMember)>,
    branch: Option<crate::chats::SummaryMember>,
    id: String,
    ticket: String,
    source: String,
    token: String,
    digest: String,
    rows: super::model_io::PreparedWrites,
}
impl PreparedHead {
    fn install(self, tx: &Session<'_>, cancel: &CancelToken) -> Result<()> {
        let Self { id, ticket, source, token, digest, rows, native, branch } = self;
        tx.execute(
            "INSERT INTO ah_reader_build(conversation,publication,ticket) VALUES(?1,?2,?3)",
            params![id.as_str(), token.as_str(), ticket],
        )?;
        super::versioned::allocate(tx, &token, &id)?;
        let model = ModelIo::Transaction(tx);
        rows.install(tx)?;
        if let Some((summary, member)) = native {
            summary.install(tx, &id, &member)?;
        } else {
            if let Some(member) = branch {
                crate::chats::stage_summary(model, &id, &token, &source, cancel, Some(member))?;
            }
            super::line_facts::line_facts(model, &token, cancel)?;
        }
        let seal =
            manifest::publication_manifest(model, &id, &token, &digest, Some(&source), cancel)?;
        catalog::seal_build(tx, id, token, digest, Some(source), seal)?;
        Ok(())
    }
}

fn prepare(
    tx: &Session<'_>,
    id: String,
    ticket: String,
    facts: &HashMap<i64, super::evidence::Facts>,
    cancel: &CancelToken,
    native: Option<crate::chats::NativeSummary>,
) -> Result<PreparedHead> {
    cancel.check()?;
    let rows = super::model_io::PreparedWrites::default();
    let model = ModelIo::Preparing(tx, &rows);
    let batch = membership::prepare(tx, &id, &mut Default::default(), String::new(), facts)?;
    let source = batch.elected.clone().ok_or(Error::StaleCursor)?;
    let member = batch.singleton(tx)?;
    let native = native.filter(|s| s.matches(&member.descriptor));
    let token = match &native {
        Some(summary) => summary.token.clone(),
        None => {
            tx.query_one("SELECT lower(hex(randomblob(16)))", (), |r| Ok(r.get::<String>(0)?))?
        }
    };
    let mut digest = catalog::insights_digest();
    digest.update(batch.digest);
    let digest = hex::encode(digest.finalize());
    batch.write(model, &token, cancel)?;
    let (native, branch) = if let Some(summary) = native {
        (Some((summary, member.descriptor)), None)
    } else if member.descriptor.relation.base_native_id.is_some() {
        // Initial usage and line facts depend on the validated base segments.
        // Install the line rows before reducing a bounded branch in this transaction.
        if member.descriptor.line_records > 2048 {
            return Err(Error::LimitExceeded("streamed branch reduction".into()));
        }
        (None, Some(member))
    } else {
        crate::chats::stage_summary(model, &id, &token, &source, cancel, Some(member))?;
        (None, None)
    };
    Ok(PreparedHead { native, branch, id, ticket, source, token, digest, rows })
}

pub(crate) struct NativeHead {
    pub attempt: i64,
    pub id: String,
    pub revision: i64,
    pub facts: super::evidence::Facts,
    pub summary: crate::chats::NativeSummary,
}

/// The source switch already installed the authenticated pages. Bind the native
/// reduction to the actual elected membership before switching its reader head.
pub(crate) fn publish_native_heads(
    tx: &Session<'_>,
    heads: &mut std::collections::VecDeque<NativeHead>,
    deferred: &mut Vec<(i64, crate::chats::NativeSummary)>,
    waiting: impl Fn() -> bool,
    prior: Option<i64>,
    cancel: &CancelToken,
) -> Result<Option<Option<i64>>> {
    if heads.is_empty() || tx.query_one("SELECT EXISTS(SELECT 1 FROM ah_reader_build) OR EXISTS(SELECT 1 FROM ah_reader_verified)",(),|r|Ok(r.get::<i64>(0)?!=0))? {
        deferred.extend(heads.drain(..).map(|head| (head.attempt, head.summary)));
        return Ok(None);
    }
    let mut any = false;
    let mut candidate = tx.prepare(SINGLE_SOURCE)?;
    let model = ModelIo::Transaction(tx);
    let mut started = false;
    while !heads.is_empty() {
        if started && waiting() {
            break;
        }
        started = true;
        let head = heads.pop_front().expect("queued native head");
        let NativeHead { id, revision, attempt, facts, summary } = head;
        if candidate.query_one([id.as_str()], |r| Ok(r.get::<i64>(0)?)).optional()?
            != Some(revision)
        {
            deferred.push((attempt, summary));
            continue;
        }
        let batch = membership::prepare(
            tx,
            &id,
            &mut Default::default(),
            String::new(),
            &HashMap::from([(revision, facts)]),
        )?;
        let member = batch.singleton(tx)?.descriptor;
        if let Some(parent) = &member.parent_id && !tx.query_one("SELECT EXISTS(SELECT 1 FROM ah_chat_summary s WHERE s.id=?1 AND s.live=1) AND NOT EXISTS(SELECT 1 FROM ah_reader_dirty WHERE conversation=?1)",[parent.as_str()],|r|Ok(r.get::<i64>(0)?!=0))? {
            // The child's launch annotation and the parent's rollup switch together.
            deferred.push((attempt, summary));
            continue;
        }
        let waiting_child=tx.query_one("SELECT EXISTS(SELECT 1 FROM ah_sessions s JOIN ah_reader_dirty d ON d.conversation=s.conversation_id WHERE s.harness=?1 AND s.parent_session_id=?2)",
            params![member.harness.as_str(),member.native_id.as_str()],|r|Ok(r.get::<i64>(0)?!=0))?;
        if !summary.matches(&member) {
            continue;
        }
        if waiting_child || member.parent_status == super::ParentStatus::Unresolved {
            deferred.push((attempt, summary));
            continue;
        }
        let Some(source) = batch.elected.clone() else { continue };
        let token = summary.token.clone();
        let mut digest = catalog::insights_digest();
        digest.update(batch.digest);
        let digest = hex::encode(digest.finalize());
        tx.execute("INSERT INTO ah_reader_build(conversation,publication,ticket) SELECT conversation,?2,ticket FROM ah_reader_dirty WHERE conversation=?1",params![id.as_str(),token.as_str()])?;
        super::versioned::allocate(tx, &token, &id)?;
        batch.write(model, &token, cancel)?;
        summary.install(tx, &id, &member)?;
        let seal =
            manifest::publication_manifest(model, &id, &token, &digest, Some(&source), cancel)?;
        catalog::seal_build(tx, id, token, digest, Some(source), seal)?;
        any = true;
    }
    Ok(if any { Some(catalog::switch_heads(tx, prior, true)?) } else { None })
}

#[cfg(test)]
mod tests;
