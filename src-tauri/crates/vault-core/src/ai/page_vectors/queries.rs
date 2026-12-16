//! Responsibilities: the keyword searches the browsing index holds vectors for: every distinct
//! normalized keyword search of the current Insights generations whose visit is still shown.
//! Whether those searches changed since an index read them, and adding the vectors an index
//! lacks to the piece a build writes.
//! Not responsible for: which searches a reader lists (`similar_searches`, `search_groups`),
//! extracting searches from visits (Insights).
//! Failure modes: a search's vector reads the normalized words alone, the way the old index did,
//! so the readers' scores stay comparable; a search the service returned nothing for is not
//! sent again; searches of an undone import keep their vector, which no reader looks up.
use super::pass::Open;
use super::{BATCH, Manifest, pieces, query_key};
use crate::ai::EmbeddingProvider;
use anyhow::Result;
use vault_crypto::SealedFiles;
use vault_store::{CancelToken, Db, OptionalRow, params_owned as params};

/// Searches read at once.
const PAGE: i64 = 1024;

/// What the keyword searches are read from: each browser profile's Insights generation and the
/// newest search in it. An ordinary backup's Insights build adds its searches to the generation
/// already shown, so the generation alone does not tell that there are new ones.
pub(crate) fn stamp(vault: &crate::Vault) -> Result<String> {
    vault.read(Db::Intelligence, |s| {
        let generations = s.query(
            "SELECT profile_id,navigation FROM intelligence_generations ORDER BY profile_id",
            (),
            |row| Ok((row.get::<String>(0)?, row.get::<i64>(1)?)),
        )?;
        let mut profiles = Vec::with_capacity(generations.len());
        for (profile, generation) in generations {
            let newest = s
                .query_one(
                    "SELECT visit_id FROM search_events_rows INDEXED BY idx_search_events_profile_visit
                     WHERE profile_id=?1 AND generation=?2 ORDER BY visit_id DESC LIMIT 1",
                    params![profile.clone(), generation],
                    |row| Ok(row.get::<i64>(0)?),
                )
                .optional()?
                .unwrap_or(0);
            profiles.push(format!("{profile}:{generation}:{newest}"));
        }
        Ok(profiles.join(","))
    })
}

/// The keys of every keyword search `index` has a vector for or was told has none.
fn held(files: &SealedFiles, index: &Manifest) -> Result<(Vec<[u8; 32]>, Vec<u64>)> {
    let mut keys = Vec::new();
    let mut skips = Vec::new();
    for piece in &index.pieces {
        keys.extend(pieces::query_keys(files, piece)?);
        skips.extend(pieces::skips(files, piece)?);
    }
    keys.sort_unstable();
    skips.sort_unstable();
    Ok((keys, skips))
}

/// Adds to `open` a vector for each current keyword search `index` lacks. Returns how many it
/// sent to the service.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn refresh(
    vault: &crate::Vault,
    files: &SealedFiles,
    index: &Manifest,
    engine: &impl EmbeddingProvider,
    open: &mut Open<'_>,
    dimension: &mut usize,
    cancel: &CancelToken,
    checkpoint: &impl Fn() -> Result<()>,
) -> Result<u64> {
    let (held, skips) = held(files, index)?;
    let mut after = String::new();
    let mut sent = 0;
    loop {
        checkpoint()?;
        cancel.check()?;
        let cursor = after.clone();
        // Insights can still serve an undone import until its background rebuild finishes.
        let searches = vault.read(Db::Intelligence, move |s| {
            Ok(s.query(
                "SELECT e.normalized_query
                 FROM search_events_rows e INDEXED BY idx_search_events_query_time
                 CROSS JOIN archive.visits v ON v.id=e.visit_id
                 WHERE e.query_kind='keyword' AND e.normalized_query>?1 AND v.reverted_at IS NULL
                   AND e.generation IN (SELECT navigation FROM intelligence_generations)
                 GROUP BY e.normalized_query ORDER BY e.normalized_query LIMIT ?2",
                params![cursor, PAGE],
                |row| Ok(row.get::<String>(0)?),
            )?)
        })?;
        let Some(last) = searches.last() else { break };
        after = last.clone();
        let missing: Vec<String> = searches
            .into_iter()
            .filter(|words| {
                let key = query_key(words);
                held.binary_search(&key).is_err()
                    && skips.binary_search(&pieces::prefix(&key)).is_err()
            })
            .collect();
        // Asked before each batch and while the service works.
        let stop = || -> Result<()> {
            checkpoint()?;
            cancel.check()?;
            Ok(())
        };
        for batch in missing.chunks(BATCH) {
            let records = open.request(engine, batch, dimension, &stop).await?;
            for (words, record) in batch.iter().zip(records) {
                open.query(&query_key(words), record)?;
            }
            sent += batch.len() as u64;
        }
    }
    Ok(sent)
}
