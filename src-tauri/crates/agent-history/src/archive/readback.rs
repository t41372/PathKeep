//! Authenticate a private Evidence commit before it can become a source head.
//! Each reader job copies a bounded page. The verifier owns inflation and hashing.
use super::{Archive, RevisionInfo, SLICE_BYTES, reader};
use crate::{Error, Result};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::Arc};
use vault_store::{CancelToken, Db, OptionalRow, Session, params};

#[derive(Debug, Clone)]
pub(crate) struct VerifiedRevision(RevisionInfo);
impl VerifiedRevision {
    pub(crate) fn info(&self) -> &RevisionInfo {
        &self.0
    }
}

/// Hashes identify chunks that failed their own authentication. A manifest-only
/// mismatch has no safe replacement key.
pub(crate) type Verification = std::result::Result<VerifiedRevision, Vec<String>>;

#[derive(Default)]
struct Cursor {
    file: usize,
    ordinal: i64,
    count: i64,
}
enum Entry {
    Slice { offset: i64, length: i64, hash: String, stored: Option<(String, Vec<u8>)> },
    End,
    Invalid,
}

impl Cursor {
    fn next_file(&mut self) {
        self.file += 1;
        self.ordinal = 0;
        self.count = 0;
    }
    fn page(
        &mut self,
        tx: &Session<'_>,
        files: &[RevisionInfo],
        stop: &CancelToken,
    ) -> vault_store::Result<Vec<(usize, Entry)>> {
        let mut page = Vec::new();
        let mut bytes = 0usize;
        let mut header=tx.prepare("SELECT next_ordinal FROM ah_revisions r WHERE id=?1 AND source_id=?2
            AND digest=?3 AND byte_len=?4 AND staged_byte_len=?4 AND capture_format=?5
            AND state='sealing' AND bytes_retained=1 AND manifest_revision_id IS NULL AND typeof(next_ordinal)='integer'
            AND NOT EXISTS(SELECT 1 FROM ah_revision_chunks m WHERE m.revision_id=r.id AND m.ordinal<0)
            AND NOT EXISTS(SELECT 1 FROM ah_revision_chunks m WHERE m.revision_id=r.id AND m.ordinal>r.next_ordinal-1)")?;
        let mut slice = tx.prepare(
            "SELECT m.byte_offset,m.byte_len,m.chunk_hash,c.codec,c.data
            FROM (SELECT ordinal,byte_offset,byte_len,chunk_hash FROM ah_revision_chunks
                INDEXED BY sqlite_autoindex_ah_revision_chunks_1
                WHERE revision_id=?1 AND ordinal>?2-1 ORDER BY ordinal LIMIT 1) m
            LEFT JOIN ah_chunks c ON c.hash=m.chunk_hash AND typeof(c.codec)='text' AND typeof(c.data)='blob' AND length(c.data)<=?3
            WHERE m.ordinal=?2 AND typeof(m.byte_offset)='integer' AND typeof(m.byte_len)='integer'
            AND typeof(m.chunk_hash)='text'",
        )?;
        while bytes < SLICE_BYTES
            && page.len() < 128
            && let Some(info) = files.get(self.file)
        {
            stop.check()?;
            if self.ordinal == 0 {
                let count = header
                    .query_one(
                        params![
                            info.id,
                            info.source_id.as_str(),
                            info.digest.as_str(),
                            info.byte_len as i64,
                            info.capture_format.as_str()
                        ],
                        |r| Ok(r.get::<i64>(0)?),
                    )
                    .optional()?;
                let Some(count) = count.filter(|n| *n >= 0) else {
                    page.push((self.file, Entry::Invalid));
                    self.next_file();
                    continue;
                };
                self.count = count;
            }
            if self.ordinal == self.count {
                page.push((self.file, Entry::End));
                self.next_file();
            } else {
                let row = slice
                    .query_one(params![info.id, self.ordinal, (2 * SLICE_BYTES) as i64], |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get::<Option<String>>(3)?,
                            r.get::<Option<Vec<u8>>>(4)?,
                        ))
                    })
                    .optional()?;
                let Some((offset, length, hash, codec, data)) = row else {
                    page.push((self.file, Entry::Invalid));
                    self.next_file();
                    continue;
                };
                bytes += data.as_ref().map_or(0, Vec::len);
                page.push((
                    self.file,
                    Entry::Slice { offset, length, hash, stored: codec.zip(data) },
                ));
                self.ordinal += 1;
            }
        }
        Ok(page)
    }
}

impl Archive {
    pub(crate) fn verify_seals(
        &self,
        files: Vec<RevisionInfo>,
        stop: &CancelToken,
        progress: impl Fn(i64, u64),
    ) -> Result<HashMap<i64, Verification>> {
        let mut results = HashMap::new();
        if files.is_empty() {
            return Ok(results);
        }
        let _job = self.jobs.track(stop)?;
        let _one = self.readback_gate.lock().expect("archive verifier");
        let files = Arc::new(files);
        let mut cursor = Cursor::default();
        let mut position = 0u64;
        let mut digest = Sha256::new();
        let mut damaged = false;
        let mut chunks = Vec::new();
        while cursor.file < files.len() {
            stop.check().map_err(|_| Error::Cancelled)?;
            let batch = files.clone();
            let token = stop.clone();
            let (next, page) = self.store.read(Db::AgentHistoryEvidence, move |tx| {
                let page = cursor.page(tx, &batch, &token)?;
                Ok((cursor, page))
            })?;
            cursor = next;
            for (index, entry) in page {
                stop.check().map_err(|_| Error::Cancelled)?;
                let info = &files[index];
                match entry {
                    Entry::Slice { offset, length, hash, stored } => {
                        damaged |= offset < 0 || offset as u64 != position;
                        let decoded = stored.and_then(|(codec, data)| {
                            reader::decode_chunk(&hash, data, length, &codec, |_, _| {
                                stop.check().map_err(std::io::Error::other)
                            })
                            .ok()
                        });
                        match decoded {
                            Some(bytes) => {
                                damaged |= length != bytes.len() as i64;
                                position += bytes.len() as u64;
                                digest.update(bytes);
                                progress(info.id, position);
                            }
                            None => {
                                stop.check().map_err(|_| Error::Cancelled)?;
                                damaged = true;
                                chunks.push(hash);
                            }
                        }
                    }
                    Entry::End | Entry::Invalid => {
                        let hash = std::mem::take(&mut digest).finalize();
                        let proof = if matches!(entry, Entry::End)
                            && !damaged
                            && position == info.byte_len
                            && hex::encode(hash) == info.digest
                        {
                            Ok(VerifiedRevision(info.clone()))
                        } else {
                            chunks.sort_unstable();
                            chunks.dedup();
                            Err(std::mem::take(&mut chunks))
                        };
                        results.insert(info.id, proof);
                        position = 0;
                        damaged = false;
                    }
                }
            }
        }
        stop.check().map_err(|_| Error::Cancelled)?;
        Ok(results)
    }

    pub(super) fn verify_seal(
        &self,
        info: RevisionInfo,
        stop: &CancelToken,
    ) -> Result<VerifiedRevision> {
        let id = info.id;
        self.verify_seals(vec![info], stop, |_, _| {})?
            .remove(&id)
            .expect("sealed revision")
            .map_err(|chunks| Error::DamagedManifest { revision: id, chunks })
    }
}
