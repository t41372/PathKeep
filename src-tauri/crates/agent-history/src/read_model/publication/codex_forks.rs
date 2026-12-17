//! Matches a Codex fork's restamped opening against archived native evidence.
//! Reader visibility, parent links and token accounting belong to their existing reducers.
use super::{DB, pages};
use crate::{Archive, NativeEvent, Result, adapters::common, read_model::JobControl};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use vault_store::{Session, params};

pub(super) const FORK_INFO: i64 = 12;
pub(super) const FORK_KEYS: i64 = 13;
pub(crate) type Key = [u8; 32];

#[derive(Serialize, Deserialize)]
pub(super) struct Fork {
    native_origin: String,
    time: i64,
    pub keys: u64,
}

/// A header without an ordinal can stream keys immediately. With an ordinal,
/// keep them provisionally until the boundary is reached or EOF proves it absent.
#[derive(Default)]
pub(super) struct Writer {
    batch: pages::PageBatch,
    fork: Option<Fork>,
    own_start: Option<u64>,
    tentative: Vec<(u64, Key)>,
    keys: Option<pages::Buffer>,
}

impl Writer {
    pub fn new(batch: &pages::PageBatch) -> Self {
        Self { batch: batch.clone(), ..Default::default() }
    }
    pub fn observe(&mut self, a: &Archive, owner: &str, event: &NativeEvent) -> Result<()> {
        let row = &event.payload;
        let p = &row["payload"];
        if event.ordinal == 0 && event.kind == "session_meta" {
            if let (Some(origin), Some(time)) =
                (p["forked_from_id"].as_str(), common::timestamp(&row["timestamp"]))
            {
                self.fork = Some(Fork { native_origin: origin.into(), time, keys: 0 });
                self.own_start = p["subagent_history_start_ordinal"].as_u64();
                if self.own_start.is_none() {
                    self.keys = Some(self.batch.buffer(FORK_KEYS, pages::META_BYTES));
                }
            }
            return Ok(());
        }
        let Some(fork) = &self.fork else { return Ok(()) };
        if self.own_start.is_some_and(|n| n <= event.ordinal) {
            self.fork = None;
            self.tentative = Vec::new();
        } else if (event.kind == "event_msg.token_count"
            || common::timestamp(&row["timestamp"])
                .is_some_and(|at| (fork.time..=fork.time.saturating_add(5000)).contains(&at)))
            && let Some(key) = identity(row)?
        {
            let row = (event.ordinal, key);
            if let Some(keys) = &mut self.keys {
                keys.push(a, owner, &row)?;
            } else {
                self.tentative.push(row);
            }
        }
        Ok(())
    }

    pub fn finish(self, a: &Archive, owner: &str, count: u64) -> Result<()> {
        if let Some(mut fork) = self.fork
            && self.own_start.is_none_or(|n| n >= count)
        {
            let mut keys =
                self.keys.unwrap_or_else(|| self.batch.buffer(FORK_KEYS, pages::META_BYTES));
            for row in self.tentative {
                keys.push(a, owner, &row)?;
            }
            keys.flush(a, owner)?;
            fork.keys = keys.len();
            let mut header = self.batch.buffer(FORK_INFO, pages::META_BYTES);
            header.push(a, owner, &fork)?;
            header.flush(a, owner)?;
        }
        Ok(())
    }
}

/// Writes JSON straight into the hash; sha2's hasher is not an `io::Write` of its own.
struct Feed<'a>(&'a mut Sha256);

impl std::io::Write for Feed<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn identity(row: &Value) -> Result<Option<Key>> {
    let p = &row["payload"];
    let outer = row["type"].as_str();
    let inner = p["type"].as_str();
    let item_kind = (outer == Some("event_msg") && inner == Some("item_completed"))
        .then(|| p["item"]["type"].as_str())
        .flatten();
    let mut hash = Sha256::new();
    serde_json::to_writer(Feed(&mut hash), &(outer, inner, item_kind))?;
    match (outer, inner) {
        (Some("event_msg"), Some("token_count")) => {
            let Some(total) = p.pointer("/info/total_token_usage").filter(|v| v.is_object()) else {
                return Ok(None);
            };
            let mut total = total.clone();
            total.sort_all_objects();
            serde_json::to_writer(Feed(&mut hash), &total)?;
        }
        (Some("event_msg"), Some("task_started" | "task_complete" | "turn_aborted")) => {
            serde_json::to_writer(
                Feed(&mut hash),
                &["turn_id", "started_at", "completed_at", "duration_ms"]
                    .map(|field| (p.get(field).is_some(), &p[field])),
            )?;
        }
        _ => {
            if let Some(id) = [p.get("call_id"), p.pointer("/item/id"), p.get("id")]
                .into_iter()
                .flatten()
                .find_map(Value::as_str)
            {
                serde_json::to_writer(Feed(&mut hash), &id)?;
            } else {
                let mut payload = p.clone();
                if let Some(obj) = payload.as_object_mut() {
                    obj.remove("thread_id");
                    obj.remove("completed_at_ms");
                    if let Some(item) = obj.get_mut("item").and_then(Value::as_object_mut) {
                        item.remove("aggregated_output");
                    }
                }
                payload.sort_all_objects();
                serde_json::to_writer(Feed(&mut hash), &payload)?;
            }
        }
    }
    Ok(Some(hash.finalize().into()))
}

fn single<T: serde::de::DeserializeOwned>(
    tx: &Session<'_>,
    owner: &str,
    family: i64,
) -> vault_store::Result<Option<T>> {
    let present = tx.query_one(
        "SELECT EXISTS(SELECT 1 FROM ah_reader_page WHERE owner=?1 AND family=?2 AND first_rank=0)",
        params![owner, family],
        |r| Ok(r.get::<i64>(0)? != 0),
    )?;
    if present { Ok(pages::in_snapshot::<T>(tx, owner, family, 0)?.1.pop()) } else { Ok(None) }
}

struct Origin {
    attempt: i64,
    generation: i64,
    revision: i64,
    records: u64,
    record_limit: usize,
    path: String,
}

impl Fork {
    pub fn load(tx: &Session<'_>, owner: &str) -> vault_store::Result<Option<Self>> {
        single(tx, owner, FORK_INFO)
    }

    fn origins(&self, tx: &Session<'_>) -> vault_store::Result<Vec<Origin>> {
        tx.query(
            "SELECT v.revision,v.records,v.record_limit,s.relative_path,v.attempt,v.repair_generation
            FROM ah_sessions s JOIN ah_reader_version v ON v.attempt=s.projection_id
            AND v.source=s.id AND v.state='published'
            WHERE s.harness='codex' AND s.native_id=?1 ORDER BY s.id",
            [self.native_origin.as_str()],
            |r| {
                Ok(Origin {
                    revision: r.get(0)?,
                    records: r.get::<i64>(1)? as u64,
                    record_limit: r.get::<i64>(2)? as usize,
                    path: r.get(3)?,
                    attempt: r.get(4)?,
                    generation: r.get(5)?,
                })
            },
        )
    }

    /// Include each contributing version so an unchanged fork cannot reuse stale totals.
    pub fn dependency(&self, tx: &Session<'_>, digest: &mut Sha256) -> vault_store::Result<String> {
        for origin in self.origins(tx)? {
            digest.update(origin.attempt.to_le_bytes());
            digest.update(origin.generation.to_le_bytes());
        }
        Ok(format!("native/codex/{}", self.native_origin))
    }

    pub fn origin_keys(self, a: &Archive, job: &JobControl) -> Result<HashSet<Key>> {
        if self.keys == 0 {
            return Ok(HashSet::new());
        }
        let cutoff = self.time;
        let origins = a.store.read(DB, move |tx| self.origins(tx))?;
        let mut keys = HashSet::new();
        // The origin file is append-only, so what it held at the fork is the
        // records before the first one written after the fork's header.
        for origin in origins {
            let raw = a.raw_reader(origin.revision)?.with_scan_control(job);
            let mut reader = common::decoded_reader(Box::new(raw), &origin.path)?;
            let mut bytes = Vec::new();
            for n in 0..origin.records {
                job.cancel.check()?;
                let Some(line) = common::read_line(&mut *reader, &mut bytes, origin.record_limit)?
                else {
                    break;
                };
                let Ok(Some(row)) = line.object(&bytes, n) else { continue };
                let Some(time) = common::timestamp(&row["timestamp"]) else { continue };
                if time > cutoff {
                    break;
                }
                if let Some(key) = identity(&row)? {
                    keys.insert(key);
                }
            }
        }
        Ok(keys)
    }
}
