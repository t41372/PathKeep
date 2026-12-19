//! Responsibilities: review browsing indexes and remove the selected entries and ledger rows.
//! Not responsible for: receipts, settings and the Agent index (the worker coordinates them).
//! Failure modes:
//! - Free refuses a backup or a queued or running index job. A change to the archive,
//!   Intelligence or the files expires its review. Free cancels paused work as it clears the ledger.
//! - Selective deletion refuses a backup or a linked index folder. A changed selected ledger
//!   row expires the receipt. File changes expire it except for entries whose writer we stop.
//!   An unrelated build can keep writing.
//! - A claimed job can still write after cancellation. Wait for it without a database session
//!   or publication lock, then cancel late updates and settle the ledger under the writer permit.
//! - Only file work holds SWITCH. Never wait for a database connection under it, since a
//!   search holding that connection may be waiting for SWITCH. Removal takes its write lock.
use super::{SWITCH, piece_files};
use crate::{
    EmbeddingIndexRef, Vault, ai_queue, ai_sidecar, ai_sidecar::provider_table_name, semantic_index,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use vault_store::{Db, Priority, Session, params_owned as params};

/// What a review of the index saw, local to the archive it was made on.
pub struct KeptIndex {
    pub bytes: u64,
    files: u64,
    archive: Arc<()>,
    writes: i64,
}

/// Refusals the command layer turns into the same codes as freeing the Agent index.
#[derive(Debug, thiserror::Error)]
pub enum RemovalRefusal {
    #[error("archive-busy")]
    Busy,
    #[error("preview-expired")]
    Expired,
}

/// Intelligence's change counter on its writer connection, or none while an index build is
/// queued or running.
fn database_stamp(s: &Session<'_>) -> Result<Option<i64>> {
    let (active, writes) = s.query_one(
        "SELECT EXISTS(SELECT 1 FROM ai_jobs WHERE state IN ('queued','running')
            AND job_type IN ('index-build','index-clear')), total_changes()",
        (),
        |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
    )?;
    Ok((active == 0).then_some(writes))
}

/// Refuse a displaced parent before looking inside an index root.
fn check_root(v: &Vault, path: &Path) -> Result<()> {
    let parent = path.parent().context("semantic index path has no parent")?;
    if parent.try_exists()? {
        let root = &v.paths().app_root;
        ensure!(
            parent.canonicalize()? == root.canonicalize()?.join(parent.strip_prefix(root)?),
            "semantic index parent is linked outside its archive"
        );
    }
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        meta => ensure!(!meta?.is_symlink(), "linked semantic index directory"),
    }
    Ok(())
}

fn inventory(v: &Vault) -> Result<(u64, u64)> {
    for root in ai_sidecar::storage_roots(v.paths()) {
        check_root(v, &root)?;
    }
    piece_files::inventory(ai_sidecar::storage_roots(v.paths()))
}

fn remove_files(paths: impl IntoIterator<Item = PathBuf>) -> Result<u64> {
    let _lock = SWITCH.write().unwrap();
    let mut bytes = 0;
    for path in paths {
        bytes += piece_files::inventory([path.clone()])?.0;
        if path.is_file() {
            crate::durable_io::remove_file_durably(&path)?;
        } else if path.try_exists()? {
            vault_fs::remove_dir_all(&path)?;
        }
    }
    Ok(bytes)
}

/// Removes the browsing semantic index when the archive is handed to PathKeep 0.5.0: every
/// model's index of pages, which 0.5.0 cannot read, count or free, and a v0.5 index under
/// `derived/vectors/` this version had not finished moving, which 0.5.0 cannot keep without the
/// per-visit rows Intelligence version 6 dropped. 0.5.0 builds its own after its next backup.
/// Under the publication lock, so no search reads a piece while it goes. A folder linked outside
/// the archive is removed as a link, never followed.
pub(crate) fn remove_for_older_version(paths: &crate::ProjectPaths) -> Result<()> {
    let _lock = SWITCH.write().unwrap();
    for id in [vault_layout::ArtifactId::SemanticIndex, vault_layout::ArtifactId::Vectors] {
        let index = paths.artifact_path(id);
        match fs::symlink_metadata(&index) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
            Ok(meta) if meta.is_dir() => vault_fs::remove_dir_all(&index)?,
            Ok(_) => fs::remove_file(&index)?,
        }
    }
    Ok(())
}

/// The bytes `remove_for_older_version` would remove, for the handoff's preview. Only metadata,
/// and a folder linked outside the archive counts as its link.
pub(crate) fn bytes_for_older_version(paths: &crate::ProjectPaths) -> Result<u64> {
    let mut bytes = 0;
    for id in [vault_layout::ArtifactId::SemanticIndex, vault_layout::ArtifactId::Vectors] {
        let index = paths.artifact_path(id);
        if !index.try_exists()? {
            continue;
        }
        for entry in walkdir::WalkDir::new(&index).follow_root_links(false) {
            let meta = entry?.metadata()?;
            if meta.is_file() {
                bytes += meta.len();
            }
        }
    }
    Ok(bytes)
}

/// Reviews what freeing would remove.
pub fn kept_browsing_index(v: &Vault) -> Result<KeptIndex> {
    let _backup = v.begin_backup().map_err(|_| RemovalRefusal::Busy)?;
    let archive = v.store().read_token(Db::Archive)?;
    let writes = v
        .write(Db::Intelligence, Priority::Interactive, database_stamp)?
        .ok_or(RemovalRefusal::Busy)?;
    let (bytes, files) = inventory(v)?;
    Ok(KeptIndex { bytes, files, archive, writes })
}

/// Removes what `kept` reviewed, once `authorize` (which checks the user's settings and holds
/// them still) allows it.
pub fn free_browsing_index(
    v: &Vault,
    kept: &KeptIndex,
    authorize: impl FnOnce() -> Result<crate::ControlGate>,
) -> Result<()> {
    let _backup = v.begin_backup().map_err(|_| RemovalRefusal::Busy)?;
    let files_match = inventory(v)? == (kept.bytes, kept.files)
        && Arc::ptr_eq(&v.store().read_token(Db::Archive)?, &kept.archive);
    let reviewed = kept.writes;
    let control = authorize()?;
    v.write(Db::Intelligence, Priority::Interactive, move |s| {
        let Some(writes) = database_stamp(s)? else { return Ok(Err(RemovalRefusal::Busy)) };
        if !files_match || writes != reviewed {
            return Ok(Err(RemovalRefusal::Expired));
        }
        ai_queue::store::clear_index_jobs(s)?;
        s.execute("DELETE FROM ai_index_ledger", ())?;
        Ok(Ok(()))
    })??;
    drop(control);
    // Only files under the lock: a search holding a database connection may be waiting for it.
    // A build that read the manifests before this can no longer publish over what is removed.
    remove_files(ai_sidecar::storage_roots(v.paths()))?;
    ensure!(inventory(v)?.0 == 0, "semantic index bytes remain after removal");
    Ok(())
}

/// Separates folders that share a model stem from the old archive-wide sidecar.
#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IndexKind {
    Pages,
    Visits,
    Legacy,
}

/// One directory the person can select. Paths and stamps stay with the receipt in the owner.
pub struct ReviewedIndex {
    pub id: String,
    pub kind: IndexKind,
    pub chosen: bool,
    pub serving: bool,
    pub role: &'static str,
    pub build_state: Option<String>,
    pub pair: Option<EmbeddingIndexRef>,
    pub bytes: u64,
    pub pages: Option<u64>,
    pub url_rows: Option<u64>,
    path: PathBuf,
    stem: Option<String>,
    files: u64,
    ledger: Option<String>,
}

struct Row {
    pair: EmbeddingIndexRef,
    kind: IndexKind,
    stamp: String,
}

/// There is one row per model, even while both formats are on disk. Its version tells us
/// which folder owns it. A job's heartbeat or a write to another model must not expire it.
fn ledger(s: &Session<'_>) -> Result<HashMap<String, Row>> {
    let rows = s.query(
        "SELECT provider_id,model,index_version,
            json_array(sidecar_table,index_version,state,source_watermark,last_run_id,
                build_started_at,build_finished_at,last_indexed_at,last_cleared_at,
                last_failure_at,failure_reason)
         FROM ai_index_ledger",
        (),
        |r| {
            let pair = EmbeddingIndexRef { provider_id: r.get(0)?, model: r.get(1)? };
            let kind = if r.get::<String>(2)? == crate::ai::PER_VISIT_LEDGER_VERSION {
                IndexKind::Visits
            } else {
                IndexKind::Pages
            };
            Ok((
                provider_table_name(&pair.provider_id, &pair.model),
                Row { pair, kind, stamp: r.get(3)? },
            ))
        },
    )?;
    Ok(rows.into_iter().collect())
}

/// A v0.5 lineage can outlive its ledger row. Read just the bounded header.
fn visit_pair(path: &Path) -> Option<EmbeddingIndexRef> {
    walkdir::WalkDir::new(path)
        .follow_root_links(false)
        .max_depth(2)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| {
            e.file_type().is_file() && e.path().extension().is_some_and(|ext| ext == "pkvec")
        })
        .find_map(|e| super::visits::identity(e.path()))
}

/// Includes empty folders and indexes whose provider is gone or whose manifest cannot be read.
pub fn review_indexes(v: &Vault) -> Result<Vec<ReviewedIndex>> {
    let config = v.config().clone();
    let (rows, state) = v.read(Db::Intelligence, move |s| {
        Ok((ledger(s)?, semantic_index::load_state_from(s, &config)?))
    })?;
    let mut indexes = Vec::new();
    for (kind, root) in
        [(IndexKind::Pages, super::root(v)), (IndexKind::Visits, v.paths().vectors_dir.clone())]
    {
        let visits = kind == IndexKind::Visits;
        check_root(v, &root)?;
        if !root.try_exists()? {
            continue;
        }
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            ensure!(!file_type.is_symlink(), "linked semantic index directory");
            if !file_type.is_dir() {
                continue;
            }
            let stem = entry.file_name().to_string_lossy().into_owned();
            let row = rows.get(&stem);
            let path = entry.path();
            let (bytes, files, generation) = {
                let _lock = SWITCH.read().unwrap();
                let (bytes, files) = piece_files::inventory([path.clone()])?;
                let generation = if visits { None } else { generation(v, &path) };
                (bytes, files, generation)
            };
            let pair = row
                .map(|r| r.pair.clone())
                .or_else(|| {
                    if visits {
                        visit_pair(&path)
                    } else {
                        generation.as_ref().map(|g| EmbeddingIndexRef {
                            provider_id: g.provider.clone(),
                            model: g.model.clone(),
                        })
                    }
                })
                .or_else(|| configured_pair(v, &stem));
            let matches = pair.is_some() && pair == state.chosen;
            // After the first batch the page ledger still points to the visit source.
            // Losing either folder must stop the move before it sends any more pages.
            let moves = visits
                && matches
                && !state.chosen_complete
                && pair.as_ref().is_some_and(|p| super::copies_visits(v, &p.provider_id, &p.model));
            let chosen = (!visits && matches) || moves;
            let serving = !visits && pair.is_some() && pair == state.serving;
            let role = if moves {
                "older-to-move"
            } else if chosen && !state.chosen_complete {
                "building"
            } else if serving {
                "serving"
            } else {
                "unused"
            };
            indexes.push(ReviewedIndex {
                id: format!("{}-{stem}", if visits { "visits" } else { "pages" }),
                kind,
                pair,
                chosen,
                serving,
                role,
                build_state: state.build.as_ref().filter(|_| chosen).map(|b| b.state.clone()),
                pages: generation.as_ref().map(|g| g.pages),
                url_rows: generation.map(|g| g.urls),
                bytes,
                files,
                path,
                stem: Some(stem),
                ledger: row.filter(|r| chosen || r.kind == kind).map(|r| r.stamp.clone()),
            });
        }
    }
    let legacy = &v.paths().semantic_index_dir;
    check_root(v, legacy)?;
    let (bytes, files) = piece_files::inventory([legacy.clone()])?;
    if bytes > 0 {
        indexes.push(ReviewedIndex {
            id: "legacy".into(),
            kind: IndexKind::Legacy,
            role: "unused",
            chosen: false,
            serving: false,
            pair: None,
            pages: None,
            url_rows: None,
            build_state: None,
            bytes,
            files,
            path: legacy.clone(),
            stem: None,
            ledger: None,
        });
    }
    Ok(indexes)
}

/// Even before the first batch, a configured model can be recognized by its folder name.
fn configured_pair(v: &Vault, stem: &str) -> Option<EmbeddingIndexRef> {
    let p = v
        .config()
        .ai
        .embedding_providers
        .iter()
        .find(|p| provider_table_name(&p.id, &p.default_model) == stem)?;
    Some(EmbeddingIndexRef { provider_id: p.id.clone(), model: p.default_model.clone() })
}

fn generation(v: &Vault, path: &Path) -> Option<super::Generation> {
    let sealed = super::files_at(v, path.to_owned());
    [super::CURRENT, super::BUILDING]
        .into_iter()
        .find_map(|name| super::stored(&sealed, name).ok().flatten())
        .map(|m| m.generation)
}

/// File checks precede cancellation. Track which selected page folders have a visit
/// source left on disk, so the ledger transactions make the same decision about reuse.
fn check_files(v: &Vault, selected: &[ReviewedIndex]) -> Result<HashSet<String>> {
    let _lock = SWITCH.read().unwrap();
    let mut retained = HashSet::new();
    for index in selected {
        check_root(v, &index.path)?;
        if !index.path.try_exists()? {
            return Err(RemovalRefusal::Expired.into());
        }
        if !index.chosen
            && piece_files::inventory([index.path.clone()])? != (index.bytes, index.files)
        {
            return Err(RemovalRefusal::Expired.into());
        }
        if index.kind == IndexKind::Pages
            && let Some(stem) = &index.stem
            && v.paths().vectors_dir.join(stem).is_dir()
        {
            retained.insert(stem.clone());
        }
    }
    for index in selected.iter().filter(|i| i.kind == IndexKind::Visits) {
        if let Some(stem) = &index.stem {
            retained.remove(stem);
        }
    }
    Ok(retained)
}

/// Check the entire selection before stopping any job. A claimed job can recreate a ready
/// row while it stops, letting a backup queue another update. Close that window under the
/// execution permit before removing the files.
pub fn delete_indexes(
    v: &Vault,
    selected: Vec<ReviewedIndex>,
    execution: &crate::ai::SemanticWorkGate,
) -> Result<u64> {
    let _backup = v.begin_backup().map_err(|_| RemovalRefusal::Busy)?;
    let retained = check_files(v, &selected)?;
    let remove_pages = selected.iter().any(|i| i.chosen && i.kind == IndexKind::Pages);
    let config = v.config().clone();
    let (paths, running) = v.write(Db::Intelligence, Priority::Interactive, move |s| {
        let mut rows = ledger(s)?;
        for index in &selected {
            let row = index
                .stem
                .as_ref()
                .and_then(|stem| rows.get(stem))
                .filter(|r| index.chosen || r.kind == index.kind);
            if row.map(|r| &r.stamp) != index.ledger.as_ref() {
                return Ok(Err(RemovalRefusal::Expired));
            }
        }
        // Only the page folder can retire a page ledger. A visit-only removal after
        // conversion stops the move but leaves the partial pages and their row.
        for index in &selected {
            let Some(stem) = &index.stem else { continue };
            let Some(row) = rows.get(stem) else { continue };
            if index.kind == IndexKind::Pages || row.kind == IndexKind::Visits {
                forget(s, &row.pair, retained.contains(stem))?;
                rows.remove(stem);
            }
        }
        let mut running = None;
        if selected.iter().any(|i| i.chosen)
            && let Some(pair) = semantic_index::chosen(&config)
            && let Some(id) = ai_queue::index_control::stop_for_removal(s, &config, &pair)?
        {
            let stem = provider_table_name(&pair.provider_id, &pair.model);
            running = Some((id, pair, retained.contains(&stem)));
        }
        let paths = selected.into_iter().map(|i| i.path).collect::<Vec<_>>();
        Ok(Ok((paths, running)))
    })??;

    // Only the selected writer needs to drain. Do not hold SWITCH or a session while waiting.
    let _writer = if let Some((id, pair, keep_visits)) = running {
        let permit = execution.enter();
        let config = v.config().clone();
        v.write(Db::Intelligence, Priority::Interactive, move |s| {
            ai_queue::store::mark_running_ai_job_cancelled(s, id, None)?;
            ai_queue::index_control::stop_for_removal(s, &config, &pair)?;
            if remove_pages {
                forget(s, &pair, keep_visits)?;
            }
            Ok(())
        })?;
        Some(permit)
    } else {
        None
    };
    remove_files(paths)
}

/// The only ledger row for a model doubles as its v0.5 lineage pointer. A retained pointer
/// lets a manual build copy the vectors, but an incomplete row cannot authorize an update.
fn forget(s: &Session<'_>, pair: &EmbeddingIndexRef, keep_visits: bool) -> Result<()> {
    if keep_visits
        && s.execute(
            "UPDATE ai_index_ledger SET state='incomplete', index_version=?3
         WHERE provider_id=?1 AND model=?2 AND sidecar_table<>''",
            params![pair.provider_id, pair.model, crate::ai::PER_VISIT_LEDGER_VERSION],
        )? > 0
    {
        return Ok(());
    }
    s.execute(
        "DELETE FROM ai_index_ledger WHERE provider_id=?1 AND model=?2",
        params![pair.provider_id, pair.model],
    )?;
    Ok(())
}
