//! Compare each result relation with its frozen output.
//! Normalize installation addresses and capture clocks. Keep all native ordinals,
//! byte ranges, response bodies, turn/operation facts and binary insight pages.
use rusqlite::{Connection, OpenFlags, types::ValueRef};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};

/// Objects with their keys in order. A workspace build turns on serde_json's
/// `preserve_order`, which keeps the writer's key order in the stored JSON;
/// the frozen hashes must not depend on how the test was built.
fn sorted(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<_> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(entries.into_iter().map(|(k, v)| (k, sorted(v))).collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

pub fn compare(archive: &agent_history::Archive, case: &str) {
    let db = Connection::open_with_flags(
        vault_layout::path(archive.root(), vault_layout::ArtifactId::AgentHistoryReadModel),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let mut aliases = Vec::new();
    for sql in [
        "SELECT id,relative_path FROM ah_sessions",
        "SELECT conversation_id,min(relative_path) FROM ah_sessions GROUP BY conversation_id",
        "SELECT h.publication,s.relative_path FROM ah_reader_head h JOIN ah_sessions s ON s.id=h.current_source",
        "SELECT reference_key,coalesce(display_name,display_kind,'reference') FROM ah_event_references",
    ] {
        aliases.extend(
            db.prepare(sql)
                .unwrap()
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .unwrap()
                .map(Result::unwrap),
        );
    }
    aliases.sort_by_key(|(key, _)| std::cmp::Reverse(key.len()));
    let mut actual = BTreeMap::new();
    for table in [
        "ah_chat_turn",
        "ah_chat_prompt",
        "ah_chat_response",
        "ah_chat_operation",
        "ah_chat_call",
        "ah_chat_mirror",
        "ah_chat_mirror_rank",
        "ah_chat_attachment",
        "ah_chat_variant",
        "ah_chat_activity",
        "ah_chat_notice",
        "ah_chat_line_stats",
        "ah_insight_page",
        "ah_insight_clock_input",
        "ah_chat_summary",
    ] {
        let columns = if table == "ah_chat_summary" {
            "publication,title,title_source,started,last_activity,own,totals,detail,messages,turns,agent_ms,tokens_total,has_edits,has_pr"
        } else if table == "ah_chat_call" {
            "publication,source,call_id,name,ordinal,result_ordinal,status,duration,child_ref"
        } else {
            "*"
        };
        // A message's sender is newer than the frozen relation; its operations are not.
        let filter = if table == "ah_chat_operation" {
            "AND (json_type(facts)='array' OR json_type(facts,'$.operations') IS NOT NULL)"
        } else {
            ""
        };
        let mut q=db.prepare(&format!("SELECT {columns} FROM {table} WHERE publication IN (SELECT publication FROM ah_reader_head) {filter}")).unwrap();
        let count = q.column_count();
        let mut rows = q
            .query_map([], |r| {
                let mut vals = vec![];
                for i in 0..count {
                    vals.push(match r.get_ref(i)? {
                        ValueRef::Null => Value::Null,
                        ValueRef::Integer(n) => json!(n),
                        ValueRef::Real(f) => json!(f),
                        ValueRef::Blob(b) => json!(hex::encode(b)),
                        ValueRef::Text(b) => {
                            let mut t = String::from_utf8(b.to_vec()).unwrap();
                            for (k, v) in &aliases {
                                t = t.replace(k, v);
                            }
                            t = t.replace(
                                archive.root().parent().unwrap().to_str().unwrap(),
                                "/fixture",
                            );
                            let mut val =
                                serde_json::from_str::<Value>(&t).unwrap_or(Value::String(t));
                            // The frozen relation holds a message's operations without its sender.
                            if table == "ah_chat_operation"
                                && let Some(ops) = val.get_mut("operations").map(Value::take)
                            {
                                val = ops;
                            }
                            // Diff display has its own wire assertion. This oracle compares the counts and paths.
                            if table == "ah_chat_operation"
                                && let Some(ops) = val.as_array_mut()
                            {
                                for op in ops {
                                    if let Some(edit) =
                                        op.get_mut("edit").and_then(Value::as_object_mut)
                                    {
                                        edit.remove("diff");
                                        edit.remove("truncated");
                                    }
                                }
                            }
                            sorted(val)
                        }
                    })
                }
                Ok(serde_json::to_string(&vals).unwrap())
            })
            .unwrap()
            .map(Result::unwrap)
            .collect::<Vec<_>>();
        rows.sort();
        actual.insert(table, json!([rows.len(), hex::encode(Sha256::digest(rows.join("\n")))]));
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/support/fact_parity/{case}.json"));
    if std::env::var_os("PATHKEEP_WRITE_FACT_PARITY").is_some() {
        std::fs::write(&path, serde_json::to_string_pretty(&actual).unwrap() + "\n").unwrap();
    }
    assert_eq!(
        serde_json::to_value(actual).unwrap(),
        serde_json::from_slice::<Value>(&std::fs::read(path).unwrap()).unwrap(),
        "{case}"
    );
}
