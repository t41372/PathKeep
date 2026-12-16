//! Export and relational parity for fixed-root encrypted fixtures, outside backup timing.
use super::*;
use sha2::{Digest, Sha256};
use vault_store::{Db, Store};

pub(super) fn snapshot(archive: &Archive, store: &Store, out: &Path) -> Result<()> {
    fs::create_dir(out)?;
    let id = store.read(Db::AgentHistoryReadModel, |s| {
        s.query_one(
            "SELECT conversation FROM ah_reader_head ORDER BY conversation LIMIT 1",
            (),
            |r| Ok(r.get::<String>(0)?),
        )
    })?;
    let q = serde_json::from_value(json!({"id":id,"format":"markdown"}))?;
    archive.export_conversation(
        &q,
        &mut File::create_new(out.join("conversation.md"))?,
        false,
        true,
    )?;
    // Publication tokens are random. Compare facts by their serving conversation and
    // pages by their source revision, keeping every ordinal, page boundary and payload.
    let mut facts = BufWriter::new(File::create_new(out.join("facts"))?);
    for table in [
        "ah_chat_turn",
        "ah_chat_response",
        "ah_chat_operation",
        "ah_chat_call",
        "ah_chat_prompt",
        "ah_chat_activity",
        "ah_chat_attachment",
        "ah_chat_notice",
        "ah_chat_variant",
        "ah_chat_mirror",
        "ah_chat_line_stats",
        "ah_chat_mirror_rank",
        "ah_chat_extra",
        "ah_chat_insert_rank",
    ] {
        // Per-record rows are shared between versions: the head reads those of its version, in
        // the column order the per-publication tables had (their publication column aside).
        let shared = match table {
            "ah_chat_turn" => Some("source,ordinal,last_ordinal,started,ended,footer,facts"),
            "ah_chat_response" => Some("source,ordinal,turn_ordinal,facts"),
            "ah_chat_operation" => Some("source,ordinal,facts"),
            "ah_chat_call" => Some(
                "source,call_id,name,ordinal,result_ordinal,status,duration,child_ref,description,agent_type",
            ),
            "ah_chat_prompt" => Some("branch,rank,source,ordinal,visible_rank,preview"),
            "ah_chat_activity" => Some("hour,first_ms,last_ms"),
            "ah_chat_attachment" => {
                Some("source,display_ordinal,ordinal,reference_key,name,kind,reason")
            }
            "ah_chat_notice" => Some("source,display_ordinal,ordinal,code,tone,at"),
            "ah_chat_variant" => Some("source,ordinal,id,parent,leaf"),
            "ah_chat_mirror" => Some("source,ordinal,original"),
            "ah_chat_extra" => Some("source,ordinal"),
            _ => None,
        };
        let (sql, skip) = match shared {
            Some(columns) => {
                let columns =
                    columns.split(',').map(|c| format!("f.{c}")).collect::<Vec<_>>().join(",");
                (
                    format!(
                        "SELECT h.conversation,{columns} FROM ah_reader_head h
                         JOIN ah_reader_pub pv ON pv.publication=h.publication
                         JOIN {table} f ON f.chain=pv.chain AND f.born<=pv.version
                           AND (f.died IS NULL OR f.died>pv.version)"
                    ),
                    None,
                )
            }
            None => (
                format!(
                    "SELECT h.conversation,f.* FROM {table} f JOIN ah_reader_head h ON h.publication=f.publication"
                ),
                Some(1),
            ),
        };
        fact_hash(store, Db::AgentHistoryReadModel, table, sql, skip, &mut facts)?;
    }
    for table in [
        "ah_file_facts",
        "ah_parse_reports",
        "ah_revision_chunks",
        "ah_run_files",
        "ah_source_conversations",
        "ah_run_conversations",
        "ah_run_totals",
        "ah_conversation_digests",
    ] {
        fact_hash(
            store,
            Db::AgentHistoryEvidence,
            table,
            format!("SELECT * FROM {table}"),
            None,
            &mut facts,
        )?;
    }
    fact_hash(
        store,
        Db::AgentHistoryEvidence,
        "ah_revisions",
        "SELECT id,source_id,state,digest,byte_len,capture_format,bytes_retained FROM ah_revisions"
            .into(),
        None,
        &mut facts,
    )?;
    fact_hash(store,Db::AgentHistoryReadModel,"ah_chat_summary",
        "SELECT id,root,parent,harness,folder,title,title_source,started,last_activity,missing,bytes,own,totals,messages,turns,agent_ms,tokens_total,has_edits,has_pr,children FROM ah_chat_summary WHERE live=1".into(),None,&mut facts)?;
    for (db, table, sql) in [
        (
            Db::AgentHistoryEvidence,
            "ah_reference_bindings",
            "SELECT parent_revision,reference_key,target_revision FROM ah_reference_bindings",
        ),
        (
            Db::AgentHistoryEvidence,
            "ah_reference_observations",
            "SELECT parent_revision,reference_key,reason FROM ah_reference_observations",
        ),
        (
            Db::AgentHistoryReadModel,
            "ah_event_references",
            "SELECT s.id,e.ordinal,e.reference_key,e.occurrences,e.display_kind,e.display_name FROM ah_sessions s JOIN ah_event_references e ON e.projection_id=s.projection_id",
        ),
        (Db::AgentHistoryReadModel, "ah_reference_outcomes", "SELECT * FROM ah_reference_outcomes"),
        (
            Db::AgentHistoryReadModel,
            "ah_attachment_counts",
            "SELECT s.id,c.ordinal,c.count FROM ah_sessions s JOIN ah_attachment_counts c ON c.generation=s.attachment_generation",
        ),
        (Db::AgentHistoryReadModel, "ah_lineage_validation", "SELECT * FROM ah_lineage_validation"),
    ] {
        fact_hash(store, db, table, sql.to_owned(), None, &mut facts)?;
    }
    facts.flush()?;
    let pages = store.read(Db::AgentHistoryReadModel,|s| {
        let mut stmt = s.prepare("SELECT json_array(v.source,v.revision,p.family,p.first_rank,p.part,p.nbytes), b.data FROM ah_sessions t JOIN ah_reader_version v ON v.attempt=t.projection_id JOIN ah_reader_page p ON p.owner=v.token JOIN ah_reader_blob b ON b.hash=p.hash ORDER BY v.source,v.revision,p.family,p.first_rank,p.part")?;
        let mut rows = stmt.query(())?;
        let mut hash = Sha256::new();
        let mut count = 0;
        while let Some(row) = rows.next()? {
            hash.update(row.get::<String>(0)?.as_bytes());
            let data = row.get::<Vec<u8>>(1)?;
            let decoded = zstd::decode_all(data.as_slice()).map_err(|e| vault_store::Error::IntegrityCheck {detail:e.to_string()})?;
            hash.update(decoded);
            count+=1;
        }
        Ok(format!("{count} {}\n",hex::encode(hash.finalize())))
    })?;
    fs::write(out.join("decoded-pages"), pages)?;
    Ok(())
}

/// Compare the complete multiset, including duplicate rows. Random publication
/// tokens are replaced by the conversation ID in the join above.
fn fact_hash(
    store: &Store,
    db: Db,
    table: &str,
    sql: String,
    skip: Option<usize>,
    out: &mut impl Write,
) -> Result<()> {
    let (count, digest) = store.read(db, move |s| {
        let mut statement = s.prepare(&sql)?;
        let mut rows = statement.query(())?;
        let mut hashes = Vec::new();
        while let Some(row) = rows.next()? {
            let mut hash = Sha256::new();
            for i in (0..row.column_count()).filter(|i| Some(*i) != skip) {
                let value = format!("{:?}", row.get_value(i)?);
                hash.update((value.len() as u64).to_le_bytes());
                hash.update(value);
            }
            hashes.push(<[u8; 32]>::from(hash.finalize()));
        }
        hashes.sort_unstable();
        let mut digest = Sha256::new();
        for hash in &hashes {
            digest.update(hash);
        }
        Ok((hashes.len(), hex::encode(digest.finalize())))
    })?;
    writeln!(out, "{table} {count} {digest}")?;
    Ok(())
}
