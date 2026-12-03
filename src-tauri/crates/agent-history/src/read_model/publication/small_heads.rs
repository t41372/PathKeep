//! Build a bounded group of new, flat publications in a single model transaction.
//! Evidence is fetched before the writer enters. Existing heads, branch walks
//! and large sources stay on the streamed, ticket-checked publication path.
use super::{DB, ModelIo, catalog, manifest, membership};
use crate::{Archive, Error, Result};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use vault_store::{CancelToken, OptionalRow, Priority, Session, params};

type Ticket = (String, String);
type Descriptor = (i64, String, String, String);

const SMALL_SOURCE: &str = "SELECT s.revision_id,s.harness,s.source_root,s.relative_path
                FROM ah_sessions s INDEXED BY ah_sessions_conversation JOIN ah_reader_version v ON v.attempt=s.projection_id
                WHERE s.conversation_id=?1 AND s.conversation_current=1 AND v.state='published'
                AND CASE s.harness WHEN 'claude-code' THEN 1 WHEN 'codex' THEN 1 ELSE 0 END=1 AND v.leaf_count=-1 AND v.records<=128
                AND v.byte_len<=262144 AND v.pieces<=32 AND s.copy_of_source_id IS NULL
                AND s.lineage_base_native_id IS NULL AND s.forked_from_native_id IS NULL
                AND NOT EXISTS(SELECT 1 FROM ah_reader_head WHERE conversation=?1)
                AND NOT EXISTS(SELECT 1 FROM ah_chat_summary WHERE id=?1 AND live=1)
                AND NOT EXISTS(SELECT 1 FROM ah_sessions another WHERE another.conversation_id=?1 AND another.id<>s.id)";

impl Archive {
    pub(super) fn stage_small_heads(
        &self,
        tickets: Vec<Ticket>,
        cancel: &CancelToken,
    ) -> Result<Vec<Ticket>> {
        let (small, other) = self.store.read(DB, move |tx| {
            let mut small = Vec::new();
            let mut other = Vec::new();
            let mut find = tx.prepare(SMALL_SOURCE)?;
            for ticket in tickets {
                let descriptor = find
                    .query_one([ticket.0.as_str()], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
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
        let (tickets, descriptors): (Vec<Ticket>, Vec<Descriptor>) = small.into_iter().unzip();
        let facts = self.member_facts(descriptors)?;
        let control = cancel.clone();
        let candidates = tickets.clone();
        let staged = self.store.write(DB, Priority::Batch, move |tx| {
            for (id, ticket) in candidates {
                stage(tx, &id, ticket, &facts, &control).map_err(crate::query::operation)?;
            }
            Ok(())
        });
        match staged.map_err(Error::from) {
            Ok(()) => Ok(other),
            // Retry each decision on the bounded path, where an individual
            // failure can park its ticket and its siblings can still publish.
            Err(e) if super::can_defer_reader_work(&e) => {
                let mut other = other;
                other.extend(tickets);
                Ok(other)
            }
            Err(e) => Err(e),
        }
    }
}

fn stage(
    tx: &Session<'_>,
    id: &str,
    ticket: String,
    facts: &HashMap<i64, super::evidence::Facts>,
    cancel: &CancelToken,
) -> Result<()> {
    cancel.check()?;
    let model = ModelIo::Transaction(tx);
    let token: String = tx.query_one("SELECT lower(hex(randomblob(16)))", (), |r| Ok(r.get(0)?))?;
    tx.execute(
        "INSERT INTO ah_reader_build(conversation,publication,ticket) VALUES(?1,?2,?3)",
        params![id, token.as_str(), ticket],
    )?;
    let batch = membership::prepare(tx, id, &mut Default::default(), String::new(), facts)?;
    let source = batch.elected.clone().ok_or(Error::StaleCursor)?;
    let mut digest = Sha256::new();
    digest.update(b"agent-insights-facts-v3");
    digest.update(crate::chats::pricing::VERSION.as_bytes());
    digest.update(batch.digest);
    let digest = hex::encode(digest.finalize());
    batch.write(model, &token, cancel)?;
    crate::chats::stage_summary(model, id, &token, &source, cancel)?;
    super::line_facts::line_facts(model, &token, cancel)?;
    let seal = manifest::publication_manifest(model, id, &token, &digest, Some(&source), cancel)?;
    catalog::seal_build(tx, id.to_owned(), token, digest, Some(source), seal)?;
    Ok(())
}
