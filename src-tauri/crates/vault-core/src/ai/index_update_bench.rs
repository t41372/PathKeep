//! Responsibilities: measure index jobs as the queue runs them, admission, claim, progress
//! writes and publication included: the first build, the check that asks for no update when
//! nothing is new, and an update after a day of new pages. Each pass records what the process
//! sent to storage (Linux `/proc/self/io`, macOS `proc_pid_rusage`), so a run under
//! `strace -f -y` on Linux can attribute it per file, and the memory it held when the pass
//! ended and the most it held so far.
//! Not responsible for: the embedding service's speed (vectors are seeded) or fixture setup,
//! which is outside every measurement.
//! Failure modes: a pass measures less than a job does, an update reads or writes when nothing
//! changed, or a pass "succeeds" without its job finishing.
//!
//! From src-tauri: PATHKEEP_SEMANTIC_VISITS=100000 PATHKEEP_SEMANTIC_APPEND_VISITS=64
//! cargo test -p vault-core --release --lib semantic_index_update_benchmark -- --ignored --nocapture
//! PATHKEEP_SEMANTIC_ENCRYPTED=1 encrypts the archive; PATHKEEP_SEMANTIC_DIM sets the vector
//! width (the in-app model's is 256).
//!
//! At 14.4M visits seeding takes longer than every pass, so PATHKEEP_SEMANTIC_ROOT keeps the
//! archive in that folder, and each stage is its own process (its peak memory is its own):
//! PATHKEEP_SEMANTIC_STAGE=seed seeds it and stops; =plant adds the index of visits v0.5 would
//! have kept for every url row, as an upgraded archive has it, and stops; unset, the run times
//! what Archive v25 does once on upgrade (index every page's change number), then the passes,
//! the first one a move when v0.5's index is there. A run changes the archive, so measure a copy
//! (`cp -c -R` on APFS) and keep the seeded folder as it is.
use super::page_vectors::{Opened, Serving};
use super::seeded_engine::vector;
use super::test_archive::{
    SeedVisit, Seeded, base_config, embedding_provider, prepared_archive_with_key, seed_visits,
};
use super::{AiProviderRuntime, AiRunControl, IndexBuildLedger};
use crate::test_support::native::TestDatabase;
use crate::{AiIndexRequest, IndexBuildPhase, IndexBuildProgress, Vault, ai_queue};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use vault_store::{CancelToken, Db, Priority, params_owned as params};

fn size(name: &str, default: i64) -> Result<i64> {
    match std::env::var(name) {
        Ok(value) => value.parse().with_context(|| format!("{name} must be an integer")),
        Err(std::env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(error).context(name.to_owned()),
    }
}

/// Three visits per page, distributed across distinct subjects, paths and titles.
fn seed(vault: &Vault, first: i64, end: i64) {
    const SUBJECTS: [(&str, &str, &str); 5] = [
        ("docs", "storage", "Database recovery guide"),
        ("recipes", "baking", "Sourdough kitchen notes"),
        ("maps", "trails", "Local hiking routes"),
        ("library", "astronomy", "Deep sky observing log"),
        ("music", "concerts", "Chamber music program"),
    ];
    for start in (first..end).step_by(8192) {
        let visits = (start..end.min(start.saturating_add(8192)))
            .map(|id| {
                let page = (id - 1) / 3;
                let (host, section, subject) = SUBJECTS[page as usize % SUBJECTS.len()];
                let url = format!("https://{host}.example/{section}/{page}");
                let title = format!("{subject} {page} | {section}");
                SeedVisit::unix_ms(id, "chrome:Default", &url, Some(&title), 1_700_000_000_000 + id)
            })
            .collect();
        seed_visits(vault, visits);
    }
}

/// Revert one synthetic import so visibility, cached totals and search documents agree.
fn hide_fixture_visits(vault: &Vault, physical: i64, hidden: i64) -> Result<()> {
    let batch = vault.write(Db::Archive, Priority::Batch, move |s| {
        let batch = s.query_one(
            "INSERT INTO import_batches(source_kind,source_path,profile_id,created_at,status,summary_json,visible_items)
             VALUES('takeout','benchmark','chrome:Default','2026-11-18T00:00:00Z','imported','{}',?1) RETURNING id",
            [hidden], |r| Ok(r.get::<i64>(0)?),
        )?;
        let tagged = s.execute(
            "UPDATE visits SET import_batch_id=?1 WHERE id % 50=0 OR id=?2",
            params![batch, physical],
        )?;
        ensure!(tagged == hidden as u64, "unexpected hidden fixture size");
        Ok(batch)
    })?;
    crate::revert_import_batch(vault, batch)?;
    vault.search().cycle()?;
    Ok(())
}

/// What the worker gives a build: the job's stop check and its progress writes, which a
/// build pays for at every progress callback.
struct QueueProbe {
    vault: Vault,
    job: i64,
    started: Instant,
    first_page: OnceLock<Duration>,
    ledger_writes: AtomicU64,
}

impl AiRunControl for QueueProbe {
    fn checkpoint(&self, _detail: &str) -> Result<()> {
        Ok(())
    }
}

impl IndexBuildLedger for QueueProbe {
    fn job_id(&self) -> Option<i64> {
        Some(self.job)
    }

    fn record(&self, progress: IndexBuildProgress, saved: bool) -> Result<()> {
        if matches!(progress.phase, IndexBuildPhase::Pages | IndexBuildPhase::Changes) {
            self.first_page.get_or_init(|| self.started.elapsed());
        }
        let outcome = ai_queue::persist_index_progress(&self.vault, self.job, progress, saved)?;
        ensure!(outcome == ai_queue::ProgressPersistOutcome::Persisted, "the job is not ours");
        self.ledger_writes.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

#[derive(Serialize)]
struct Measurement {
    pass: &'static str,
    visible_visits: i64,
    hidden_visits: i64,
    /// Pages and vectors the published index holds.
    pages: u64,
    vectors: u64,
    /// Vectors the service made in this pass.
    made: u64,
    wall_ms: f64,
    /// From the request to the first progress of a phase that reads pages; `None` when the
    /// pass read none.
    first_page_ms: Option<f64>,
    ledger_callback_writes: u64,
    successor_admitted: bool,
    /// A job was asked for: an update with nothing new asks for none, and the pass is the check.
    asked: bool,
    /// Bytes the index's files take after the pass.
    index_bytes: u64,
    /// Bytes the process sent to storage during the pass; `None` off Linux and macOS.
    written_bytes: Option<u64>,
    /// Memory in use when the pass ended, and the most the process held so far (`memory`).
    memory_bytes: Option<u64>,
    peak_memory_bytes: Option<u64>,
}

/// Bytes the process sent to storage so far. Linux: `write_bytes - cancelled_write_bytes` from
/// `/proc/self/io`, the measure the speed runs use. macOS: the disk writes the kernel counts for
/// the process (`ri_diskio_byteswritten`), so a Mac run reads close to, not the same as, Linux.
fn written() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        Some(usage()?.ri_diskio_byteswritten)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let io = std::fs::read_to_string("/proc/self/io").ok()?;
        let field = |name: &str| {
            io.lines().find_map(|line| line.strip_prefix(name)?.trim().parse::<u64>().ok())
        };
        Some(field("write_bytes:")?.saturating_sub(field("cancelled_write_bytes:")?))
    }
}

/// The memory the process uses now and the most it used so far, in bytes: on macOS the
/// footprint Activity Monitor shows, elsewhere the resident set. The target machine has 8 GB,
/// so a pass is judged by the most it held, not only by its time.
fn memory() -> Option<(u64, u64)> {
    #[cfg(target_os = "macos")]
    {
        let usage = usage()?;
        Some((usage.ri_phys_footprint, usage.ri_lifetime_max_phys_footprint))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let kib = |name: &str| {
            status.lines().find_map(|line| {
                line.strip_prefix(name)?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()
            })
        };
        Some((kib("VmRSS:")? * 1024, kib("VmHWM:")? * 1024))
    }
}

#[cfg(target_os = "macos")]
fn usage() -> Option<libc::rusage_info_v4> {
    let mut usage = unsafe { std::mem::zeroed::<libc::rusage_info_v4>() };
    // SAFETY: a valid v4 output buffer and the current process id.
    let status = unsafe {
        libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V4,
            (&mut usage as *mut libc::rusage_info_v4).cast(),
        )
    };
    (status == 0).then_some(usage)
}

fn bytes_under(path: &std::path::Path) -> Result<u64> {
    if !path.try_exists()? {
        return Ok(0);
    }
    if path.is_file() {
        return Ok(std::fs::metadata(path)?.len());
    }
    let mut total = 0;
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        total += if kind.is_dir() { bytes_under(&entry.path())? } else { entry.metadata()?.len() };
    }
    Ok(total)
}

struct Pass {
    name: &'static str,
    visible: i64,
    hidden: i64,
    automatic: bool,
    /// Vectors the pass must make.
    made: Option<u64>,
}

async fn run_job(
    vault: &Vault,
    provider: &AiProviderRuntime,
    dim: usize,
    pass: Pass,
) -> Result<Measurement> {
    let before = written();
    let started = Instant::now();
    let Some(job) = ai_queue::request_index_job(vault, &AiIndexRequest::default(), pass.automatic)?
    else {
        ensure!(pass.automatic && pass.made == Some(0), "{}: no job was asked for", pass.name);
        let ran = Ran { made: 0, first_page: None, ledger_writes: 0, successor_admitted: false };
        return measured(vault, provider, &pass, started.elapsed(), before, ran, false);
    };
    let claimed = ai_queue::claim_next_ai_job(vault, 300)?.context("no claimable index job")?;
    ensure!(claimed.id == job.id, "claimed another job");
    let ai_queue::AiJobPayload::Index { request, .. } = claimed.payload else {
        anyhow::bail!("claimed a non-index job");
    };
    let probe = Arc::new(QueueProbe {
        vault: vault.clone(),
        job: job.id,
        started,
        first_page: OnceLock::new(),
        ledger_writes: AtomicU64::new(0),
    });
    // Like the in-app model: a service's build also writes each answered batch beside the index.
    let engine = Seeded {
        provider: provider.config.id.clone(),
        model: provider.config.default_model.clone(),
        dim,
        in_process: true,
    };
    let report = super::indexing::build_ai_index_on(
        vault,
        provider,
        engine,
        &request,
        Some(probe.clone()),
        Some(probe.clone()),
    )
    .await?;
    let elapsed = started.elapsed();

    ensure!(ai_queue::load_ai_job(vault, job.id)?.state == "succeeded", "job did not publish");
    if let Some(made) = pass.made {
        ensure!(report.made == made, "{}: made {} vectors, not {made}", pass.name, report.made);
    }
    let id = job.id;
    let successor_admitted = vault.read(Db::Intelligence, move |s| {
        Ok(s.query_one(
            "SELECT EXISTS(SELECT 1 FROM ai_jobs WHERE job_type='index-build' AND id>?1)",
            [id],
            |r| Ok(r.get::<i64>(0)? != 0),
        )?)
    })?;
    let ran = Ran {
        made: report.made,
        first_page: probe.first_page.get().copied(),
        ledger_writes: probe.ledger_writes.load(Ordering::Relaxed),
        successor_admitted,
    };
    measured(vault, provider, &pass, elapsed, before, ran, true)
}

/// What a pass's job did.
struct Ran {
    made: u64,
    first_page: Option<Duration>,
    ledger_writes: u64,
    successor_admitted: bool,
}

fn measured(
    vault: &Vault,
    provider: &AiProviderRuntime,
    pass: &Pass,
    elapsed: Duration,
    before: Option<u64>,
    ran: Ran,
    asked: bool,
) -> Result<Measurement> {
    let written_bytes = before.zip(written()).map(|(a, b)| b.saturating_sub(a));
    let (memory_bytes, peak_memory_bytes) = memory().unzip();
    let (id, model) = (&provider.config.id, &provider.config.default_model);
    let Opened::Serving(serving) = Serving::open(vault, id, model, &CancelToken::new())? else {
        anyhow::bail!("{}: no index serves after the job", pass.name);
    };
    ensure!(serving.generation.complete, "{}: the index is not complete", pass.name);
    let ms = |d: Duration| d.as_micros() as f64 / 1000.0;
    Ok(Measurement {
        pass: pass.name,
        visible_visits: pass.visible,
        hidden_visits: pass.hidden,
        pages: serving.generation.pages,
        vectors: serving.generation.vectors,
        made: ran.made,
        wall_ms: ms(elapsed),
        first_page_ms: ran.first_page.map(ms),
        ledger_callback_writes: ran.ledger_writes,
        successor_admitted: ran.successor_admitted,
        asked,
        index_bytes: crate::ai_sidecar::storage_roots(vault.paths())
            .map(|root| bytes_under(&root))
            .sum::<Result<u64>>()?,
        written_bytes,
        memory_bytes,
        peak_memory_bytes,
    })
}

/// The bench's archive: a temporary one, or the one kept in PATHKEEP_SEMANTIC_ROOT.
fn archive(encrypted: bool) -> Result<(Vault, Option<TestDatabase>)> {
    let key = encrypted.then_some([7; 32]);
    let Some(root) = std::env::var_os("PATHKEEP_SEMANTIC_ROOT") else {
        let (paths, mut config, db) = prepared_archive_with_key(key);
        config.ai.auto_index_after_backup = true;
        crate::save_config(&crate::ControlGate::acquire(&paths), &config)?;
        let vault = db.vault.with_config(config);
        return Ok((vault, Some(db)));
    };
    let mut config = base_config();
    if encrypted {
        config.archive_mode = crate::ArchiveMode::Encrypted;
    }
    config.ai.auto_index_after_backup = true;
    let root = std::path::PathBuf::from(root);
    let paths = crate::project_paths_with_root(&root);
    if !paths.config_path.exists() {
        std::fs::create_dir_all(&root)?;
        std::fs::write(&paths.config_path, crate::config::encode_config(&config, None)?)?;
    }
    Ok((Vault::open(paths, config, key)?, None))
}

/// The index of visits v0.5 would have kept: a vector for each content, the one the seeded
/// service gives its text. The fixture's three url rows of a page share a content.
fn plant_v05(vault: &Vault, provider: &AiProviderRuntime, dim: usize) -> Result<usize> {
    let model = &provider.config.default_model;
    let mut seen = std::collections::HashSet::new();
    let records = super::page_vectors::v05_texts_for_tests(vault, model)?
        .into_iter()
        .filter(|(key, _)| seen.insert(key.clone()))
        .map(|(key, text)| {
            let digest = Sha256::digest(text.as_bytes());
            Ok((key.parse::<u64>()?, vector(u64::from_le_bytes(digest[..8].try_into()?), dim)))
        })
        .collect::<Result<Vec<_>>>()?;
    super::page_vectors::plant_v05_for_tests(vault, &provider.config.id, model, &records)?;
    Ok(records.len())
}

#[tokio::test]
#[ignore = "local semantic index update benchmark; use --ignored --nocapture"]
async fn semantic_index_update_benchmark() -> Result<()> {
    let n = size("PATHKEEP_SEMANTIC_VISITS", 1024)?;
    let k = size("PATHKEEP_SEMANTIC_APPEND_VISITS", 64)?;
    ensure!(n > 0 && k >= 0, "need positive visible visits and a nonnegative append count");
    let hidden = 1 + (n - 1) / 49;
    let physical = n.checked_add(hidden).context("initial visit count overflow")?;
    let end =
        physical.checked_add(k).and_then(|v| v.checked_add(1)).context("visit ID overflow")?;
    ensure!(end <= 253_402_300_799_999 - 1_700_000_000_000, "fixture timestamps exceed year 9999");
    let dim = size("PATHKEEP_SEMANTIC_DIM", 256)? as usize;
    let encrypted = std::env::var("PATHKEEP_SEMANTIC_ENCRYPTED").as_deref() == Ok("1");
    let stage = std::env::var("PATHKEEP_SEMANTIC_STAGE").unwrap_or_default();
    let (vault, _temporary) = archive(encrypted)?;
    let provider = embedding_provider();
    let seeded = vault.read(Db::Archive, |s| {
        Ok(s.query_one("SELECT count(*) FROM visits", (), |r| Ok(r.get::<i64>(0)?))?)
    })?;
    if seeded == 0 {
        seed(&vault, 1, physical + 1);
        hide_fixture_visits(&vault, physical, hidden)?;
    } else {
        ensure!(seeded == physical, "the kept archive holds {seeded} visits, not {physical}");
    }
    println!(); // libtest can leave the test name on the current line.
    match stage.as_str() {
        "" => {}
        "seed" => return Ok(()),
        "plant" => {
            let records = plant_v05(&vault, &provider, dim)?;
            println!("{}", serde_json::json!({ "pass": "planted", "records": records }));
            return Ok(());
        }
        other => anyhow::bail!("PATHKEEP_SEMANTIC_STAGE is seed, plant or unset, not {other}"),
    }
    // What Archive v25 does once on upgrade.
    let started = Instant::now();
    vault.write(Db::Archive, Priority::Batch, |s| {
        s.execute("DROP INDEX idx_search_page_changes_seq", ())?;
        s.execute("CREATE INDEX idx_search_page_changes_seq ON search_page_changes(last_seq)", ())?;
        Ok(())
    })?;
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let (memory_bytes, peak_memory_bytes) = memory().unzip();
    println!(
        "{}",
        serde_json::json!({
            "pass": "archive_v25_index",
            "wall_ms": ms,
            "memory_bytes": memory_bytes,
            "peak_memory_bytes": peak_memory_bytes,
        })
    );
    // With v0.5's index there, the first build moves its vectors and makes none.
    let moving = crate::semantic_index::load_state(&vault)?.older_to_move;
    let name = if moving { "moved" } else { "initial" };
    let first = Pass { name, visible: n, hidden, automatic: false, made: moving.then_some(0) };
    let fill = run_job(&vault, &provider, dim, first).await?;
    println!("{}", serde_json::to_string(&fill)?);
    ensure!(
        (moving || fill.made == fill.vectors) && !fill.successor_admitted,
        "initial fill did not settle"
    );
    // Each page with a shown visit is one text. The day's visits land on new pages, and on the
    // last page the archive had, which is new to the index too when its only visit is one the
    // reverted import hid: `hide_fixture_visits` hides every 50th visit and the last. Worked out
    // from the day's pages alone: a set of every shown page held millions at 14.4M, in the
    // memory of the passes measured after it.
    let page = |id: i64| (id - 1) / 3;
    let shown = |p: i64| (3 * p + 1..=3 * p + 3).any(|id| id < physical && id % 50 != 0);
    let new_pages = (physical + 1..end)
        .map(page)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .filter(|&p| !shown(p))
        .count() as u64;
    for (name, appended, made) in [("unchanged", 0, 0), ("after_append", k, new_pages)] {
        if appended > 0 {
            seed(&vault, physical + 1, end);
        }
        let pass = Pass { name, visible: n + appended, hidden, automatic: true, made: Some(made) };
        let measurement = run_job(&vault, &provider, dim, pass).await?;
        println!("{}", serde_json::to_string(&measurement)?);
        ensure!(!measurement.successor_admitted, "update did not converge");
        ensure!(measurement.asked == (appended > 0), "{name}: asked for: {}", measurement.asked);
    }
    Ok(())
}
