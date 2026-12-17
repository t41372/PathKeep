//! Responsibilities: measure the real semantic pipeline with ordinary archive/index files, in a
//! plain or an encrypted archive, at a chosen vector width.
//! Not responsible for: embedding model speed, production changes, or substituting fake storage.
//!
//! Stage probes call the same private functions as History and cross-check the public result.
//! Seeded codes are uniform, so they barely compress: an encrypted run decrypts about as many
//! bytes as the codes hold, a little more than real vectors' pieces take.
//!
//! From src-tauri: PATHKEEP_SEMANTIC_STAGE_BENCH=1 PATHKEEP_SEMANTIC_OUT=<file.jsonl>
//! cargo test -p vault-core --release --lib semantic_stage_benchmark -- --ignored --nocapture
//! PATHKEEP_SEMANTIC_VISITS sets the visits, PATHKEEP_SEMANTIC_PAGES the pages they fall on
//! (half as many by default; the search benchmark's 14.4M visits fall on 2.9M pages),
//! PATHKEEP_SEMANTIC_DIM the vector width (the in-app model's is 256),
//! PATHKEEP_SEMANTIC_ENCRYPTED=1 encrypts the archive. PATHKEEP_SEMANTIC_ROOT keeps the seeded
//! archive in that folder and measures it again on the next run, without seeding.
//! PATHKEEP_SEMANTIC_PLANS=1 first times ways of reading the scope's visits, three runs each,
//! with their query plans: what the scope pass reads and what it was compared with.

use super::*;
use crate::ai::test_archive::build_seeded;
use anyhow::{Context, ensure};
use serde::Serialize;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::time::Instant;
use vault_store::{Db, Priority, params};

const QUERIES: usize = 20;

/// Pages written per transaction: one transaction for 14.4M visits would hold the whole
/// archive's dirty pages until it commits.
const SEED_BATCH: i64 = 50_000;

/// `visits` spread over `pages`, one URL each: page `id` has the visits from
/// `(id-1)*visits/pages+1` on, spread over one day. With twice as many visits as pages, page `id`
/// has visits `2id-1` and `2id`, which `related_pages_bench` relies on.
pub(in crate::ai) async fn seed(
    vault: &Vault,
    visits: i64,
    pages: i64,
    provider: &AiProviderRuntime,
    dim: usize,
) -> Result<()> {
    ensure!(0 < pages && pages <= visits, "every page needs a visit");
    // Search documents/outbox are produced by the same refresh path used by archive writes.
    vault.store().write(Db::Archive, Priority::Batch, |s| {
        s.execute("INSERT INTO source_profiles(id,profile_key,browser_kind,profile_name,profile_path,discovered_at) VALUES(1,'chrome:Default','chrome','Default','/fixture','now')", ())?;
        Ok(())
    })?;
    let span = 730 * 86_400_000_i64;
    let first_visit = move |id: i64| (id - 1) * visits / pages + 1;
    for batch in (1..=pages).step_by(SEED_BATCH as usize) {
        vault.store().write(Db::Archive, Priority::Batch, move |s| {
            let mut page=s.prepare("INSERT INTO pages(id,url,canonical_url,registrable_domain) VALUES(?1,?2,?2,?3)")?;
            let mut url=s.prepare("INSERT INTO urls(id,page_id,url,title,first_visit_ms,first_visit_iso,last_visit_ms,last_visit_iso,source_profile_id,created_by_run_id,source_url_id) VALUES(?1,?1,?2,?3,?4,?6,?5,?7,1,0,?1)")?;
            let mut visit=s.prepare("INSERT INTO visits(id,url_id,source_visit_id,visit_time_ms,visit_time_iso,source_profile_id,created_by_run_id) VALUES(?1,?2,?1,?3,?4,1,0)")?;
            for id in batch..(batch + SEED_BATCH).min(pages + 1) {
                let domain=format!("site{}.example",id%2000);
                let address=format!("https://{domain}/page/{id}");
                let first=1_704_067_200_000+(id-1)*span/pages;
                let (from, to) = (first_visit(id), first_visit(id + 1) - 1);
                let count = to - from + 1;
                let time = |n: i64| first + (n - from) * 86_400_000 / (count - 1).max(1);
                let iso = |ms: i64| chrono::DateTime::from_timestamp_millis(ms).unwrap().to_rfc3339();
                page.execute(params![id,address.as_str(),domain])?;
                url.execute(params![id,address,format!("Page {id} topic{}",id%20),first,time(to),iso(first),iso(time(to))])?;
                for vid in from..=to {
                    visit.execute(params![vid,id,time(vid),iso(time(vid))])?;
                }
                crate::archive::search_documents::refresh(s,id)?;
            }
            Ok(())
        })?;
    }
    vault.store().write(Db::Archive, Priority::Batch, move |s| {
        for (name,value) in [("visits",visits),("urls",pages),("sourceProfiles",1),("sourceVisits:1",visits)] {
            s.execute("INSERT INTO archive_totals(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",params![name,value])?;
        }
        Ok(())
    })?;
    vault.search().cycle()?;
    // The index the queue builds, of vectors pointing anywhere: the stages are measured, not
    // a model.
    build_seeded(vault, provider, dim, false).await?;
    Ok(())
}

#[derive(Serialize)]
struct Probe {
    query: String,
    lexical_ms: f64,
    semantic_ms: f64,
    scope_ms: f64,
    rank_fuse_ms: f64,
    first_page_ms: f64,
    total_ms: f64,
    public_ms: f64,
    pages: usize,
    public_items_match: bool,
}
fn release_cursor(vault: &Vault, cursor: Option<&str>) -> Result<()> {
    if let Some(cursor) = cursor {
        let (session, _) = cursor.split_once(':').context("invalid search cursor")?;
        vault.search_sessions().cancel(session)?;
    }
    Ok(())
}

fn elapsed(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}

fn measured_page(
    vault: &Vault,
    config: &AppConfig,
    provider: &AiProviderRuntime,
    request: &AiSearchRequest,
    vector: &[f32],
) -> Result<(Probe, Vec<i64>)> {
    let total = Instant::now();
    let scope = ranked_query(config, Some(provider), request)?;
    let mut session = SearchSession::start(vault, scope.clone())?;
    let ranks = lexical_ranks(&mut session)?;
    let cancel = session.cancel_token()?;
    let lexical_ms = elapsed(total);
    let start = Instant::now();
    let mut notes = Vec::new();
    let serving =
        semantic_index(vault, provider, &cancel, &mut notes)?.context("empty seeded index")?;
    ensure!(
        crate::ai::search::serving_drift(&serving, provider, vector.len()).is_none(),
        "seeded index drifted"
    );
    let semantic = SemanticScores { scores: serving.scores(vector, &cancel)?, serving };
    ensure!(notes.is_empty(), "seeded semantic stage degraded: {notes:?}");
    let semantic_ms = elapsed(start);
    let start = Instant::now();
    let ranks = scope_pass(&mut session, ranks, semantic)?;
    let scope_ms = elapsed(start);
    let start = Instant::now();
    let scores = rank_and_fuse(vault, config, &session, ranks)?;
    let rank_fuse_ms = elapsed(start);
    let start = Instant::now();
    let step = install_first_page(vault, scope, session, scores, notes, Default::default())?;
    let pages = step.count.value as usize;
    // Include the same 50-row response hydration/conversion used by History.
    let items = step
        .items
        .iter()
        .map(|hit| {
            history_entry_to_search_entry(
                &hit.visit,
                hit.score,
                hit.reason.as_deref().unwrap_or("lexical"),
            )
        })
        .collect::<Vec<_>>();
    let ids = items.iter().map(|hit| hit.history_id).collect();
    let first_page_ms = elapsed(start);
    let total_ms = elapsed(total);
    release_cursor(vault, step.cursor.as_deref())?;
    Ok((
        Probe {
            query: request.query.clone(),
            lexical_ms,
            semantic_ms,
            scope_ms,
            rank_fuse_ms,
            first_page_ms,
            total_ms,
            public_ms: 0.,
            pages,
            public_items_match: false,
        },
        ids,
    ))
}

#[derive(Serialize)]
struct Memory {
    current_bytes: u64,
    peak_bytes: u64,
    method: &'static str,
}
fn memory() -> Memory {
    #[cfg(target_os = "macos")]
    {
        let mut usage = unsafe { std::mem::zeroed::<libc::rusage_info_v4>() };
        // SAFETY: a valid v4 output buffer and the current process id.
        assert_eq!(
            unsafe {
                libc::proc_pid_rusage(
                    libc::getpid(),
                    libc::RUSAGE_INFO_V4,
                    (&mut usage as *mut libc::rusage_info_v4).cast(),
                )
            },
            0
        );
        Memory {
            current_bytes: usage.ri_phys_footprint,
            peak_bytes: usage.ri_lifetime_max_phys_footprint,
            method: "proc_pid_rusage v4 physical footprint, process lifetime peak",
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut usage = unsafe { std::mem::zeroed::<libc::rusage>() };
        assert_eq!(unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) }, 0);
        Memory {
            current_bytes: usage.ru_maxrss as u64 * 1024,
            peak_bytes: usage.ru_maxrss as u64 * 1024,
            method: "getrusage process max RSS (not current RSS)",
        }
    }
    #[cfg(not(unix))]
    {
        Memory { current_bytes: 0, peak_bytes: 0, method: "unavailable on this host" }
    }
}
/// Bytes the files under `path` take.
fn disk_bytes(path: &Path) -> Result<u64> {
    let mut total = 0;
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        total += if entry.file_type()?.is_dir() {
            disk_bytes(&entry.path())?
        } else {
            entry.metadata()?.len()
        };
    }
    Ok(total)
}
/// The scope pass's read of every visible visit, timed in other orders on the same archive:
/// the same rows, the visits alone, and the same answer grouped per url row
/// (PATHKEEP_SEMANTIC_PLANS=1). Each runs three times; the first warms the cache.
fn plans(vault: &Vault, out: &Path, visits: i64, mode: &str) -> Result<()> {
    const PLANS: [(&str, &str); 6] = [
        (
            "visits by time, then their url rows (the scope pass)",
            "SELECT u.page_id,v.visit_time_ms,v.url_id FROM visits v INDEXED BY idx_visits_visible_time_id CROSS JOIN urls u ON u.id=v.url_id WHERE v.reverted_at IS NULL AND v.id<=?1",
        ),
        (
            "url rows, then their visits",
            "SELECT u.page_id,v.visit_time_ms,u.id FROM urls u CROSS JOIN visits v INDEXED BY idx_visits_visible_url_time ON v.url_id=u.id WHERE v.reverted_at IS NULL AND v.id<=?1",
        ),
        (
            "visits by url alone, from their index",
            "SELECT v.url_id,v.visit_time_ms,v.id FROM visits v INDEXED BY idx_visits_visible_url_time WHERE v.reverted_at IS NULL AND v.id<=?1",
        ),
        (
            "visits by url, counted per url row",
            "SELECT v.url_id,count(*),max(v.visit_time_ms) FROM visits v INDEXED BY idx_visits_visible_url_time WHERE v.reverted_at IS NULL AND v.id<=?1 GROUP BY v.url_id",
        ),
        (
            "visits by url, counted per url row with first visits",
            "SELECT v.url_id,count(*)+min(v.visit_time_ms),max(v.visit_time_ms) FROM visits v INDEXED BY idx_visits_visible_url_time WHERE v.reverted_at IS NULL AND v.id<=?1 GROUP BY v.url_id",
        ),
        (
            "url rows alone, from their page index",
            "SELECT u.id,u.page_id,0 FROM urls u INDEXED BY idx_urls_page_id WHERE u.id<=?1",
        ),
    ];
    println!("| read | rows | runs ms | plan |\n|---|---:|---|---|");
    for (name, sql) in PLANS {
        let explain = format!("EXPLAIN QUERY PLAN {sql}");
        let plan = vault
            .store()
            .read(Db::Archive, move |s| {
                s.query(&explain, params![visits], |r| Ok(r.get::<String>(3)?))
            })?
            .join(" | ");
        let (mut runs, mut rows) = (Vec::new(), 0);
        for _ in 0..3 {
            let start = Instant::now();
            let (read, _sum) = vault.store().read(Db::Archive, move |s| {
                let (mut read, mut sum) = (0u64, 0i64);
                s.for_each(sql, params![visits], |r| {
                    read += 1;
                    sum = sum
                        .wrapping_add(r.get::<i64>(0)?)
                        .wrapping_add(r.get::<i64>(1)?)
                        .wrapping_add(r.get::<i64>(2)?);
                    Ok(())
                })?;
                Ok((read, sum))
            })?;
            runs.push(elapsed(start));
            rows = read;
        }
        println!("| {name} | {rows} | {:.0} / {:.0} / {:.0} | {plan} |", runs[0], runs[1], runs[2]);
        append(
            out,
            &serde_json::json!({"kind":"plan","visits":visits,"mode":mode,"name":name,"rows":rows,"runs_ms":runs,"plan":plan}),
        )?;
    }
    Ok(())
}
fn append(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    serde_json::to_writer(&mut file, value)?;
    writeln!(file)?;
    Ok(())
}

#[tokio::test]
#[ignore = "opt-in semantic stage benchmark; use --release --ignored --nocapture"]
async fn semantic_stage_benchmark() -> Result<()> {
    if std::env::var("PATHKEEP_SEMANTIC_STAGE_BENCH").as_deref() != Ok("1") {
        eprintln!("SKIP: set PATHKEEP_SEMANTIC_STAGE_BENCH=1");
        return Ok(());
    }
    let visits = std::env::var("PATHKEEP_SEMANTIC_VISITS")
        .unwrap_or_else(|_| "264388".into())
        .parse::<i64>()?;
    ensure!(visits > 0, "PATHKEEP_SEMANTIC_VISITS must be positive");
    let pages = match std::env::var("PATHKEEP_SEMANTIC_PAGES") {
        Ok(pages) => pages.parse::<i64>()?,
        Err(_) => (visits + 1) / 2,
    };
    let out = std::env::var_os("PATHKEEP_SEMANTIC_OUT")
        .context("set PATHKEEP_SEMANTIC_OUT to a JSONL file")?;
    let out = Path::new(&out);
    let dim =
        std::env::var("PATHKEEP_SEMANTIC_DIM").unwrap_or_else(|_| "256".into()).parse::<usize>()?;
    ensure!(dim > 0, "PATHKEEP_SEMANTIC_DIM must be positive");
    let encrypted = std::env::var("PATHKEEP_SEMANTIC_ENCRYPTED").as_deref() == Ok("1");
    let provider = AiProviderRuntime {
        config: crate::AiProviderConfig {
            id: "semantic-stage-bench".into(),
            name: "Benchmark in-process provider".into(),
            purpose: crate::AiProviderPurpose::Embedding,
            enabled: true,
            base_url: Some("http://127.0.0.1:1/v1".into()),
            default_model: "stage-unit".into(),
            dimensions: Some(dim as u32),
            ..Default::default()
        },
        api_key: None,
    };
    let mut config = AppConfig::default();
    config.ai.embedding_providers = vec![provider.config.clone()];
    config.ai.embedding_provider_id = Some(provider.config.id.clone());
    if encrypted {
        config.archive_mode = crate::ArchiveMode::Encrypted;
    }
    let key = encrypted.then_some([7; 32]);
    let vault = match std::env::var_os("PATHKEEP_SEMANTIC_ROOT") {
        Some(root) => {
            let paths = crate::project_paths_with_root(Path::new(&root));
            if !paths.config_path.exists() {
                std::fs::create_dir_all(Path::new(&root))?;
                let control = AppConfig { initialized: true, git_enabled: false, ..config.clone() };
                std::fs::write(&paths.config_path, crate::config::encode_config(&control, None)?)?;
            }
            Vault::open(paths, config.clone(), key)?
        }
        None => Vault::open_temp_with_key(key)?.with_config(config.clone()),
    };
    let paths = vault.paths();
    let seed_start = Instant::now();
    let seeded = vault.store().read(Db::Archive, |s| {
        s.query("SELECT count(*) FROM visits", (), |r| Ok(r.get::<i64>(0)?))
    })?;
    if seeded.first() == Some(&0) {
        seed(&vault, visits, pages, &provider, dim).await?;
    } else {
        ensure!(seeded.first() == Some(&visits), "the kept archive holds {seeded:?} visits");
    }
    let mode = if encrypted { "encrypted" } else { "plaintext" };
    let index_bytes = disk_bytes(&crate::ai::page_vectors::root(&vault))?;
    println!(
        "\nSemantic stages: visits={visits}, pages={pages}, dim={dim}, queries={QUERIES}, {mode} real Vault, index {:.1} MiB on disk, seed {:.2}s",
        index_bytes as f64 / 1048576.,
        seed_start.elapsed().as_secs_f64()
    );
    println!(
        "Stage queries use precomputed vectors. Public semantic_search_history uses the existing cfg(test) external embedding stub; no inference or transport measured. Warm OS cache; no cache flushing. Peak includes archive/index seeding and all 40 searches; separate process per visit count."
    );
    ensure!(crate::semantic_index::load_state(&vault)?.chosen_complete, "ledger is not complete");
    if std::env::var("PATHKEEP_SEMANTIC_PLANS").as_deref() == Ok("1") {
        plans(&vault, out, visits, mode)?;
    }
    let mut probes = Vec::new();
    for number in 0..QUERIES {
        let request = AiSearchRequest {
            query: format!("topic{number}"),
            limit: Some(50),
            ..Default::default()
        };
        let vector = embed_query(paths, &provider, &request.query, EmbeddingRole::Query).await?;
        let (mut probe, ids) = measured_page(&vault, &config, &provider, &request, &vector)?;
        let start = Instant::now();
        let public =
            crate::semantic_search_history(&vault, paths, &config, None, Some(&provider), &request)
                .await?;
        probe.public_ms = elapsed(start);
        ensure!(probe.pages == pages as usize, "semantic search lost archive coverage");
        release_cursor(&vault, public.next_cursor.as_deref())?;
        ensure!(public.note_codes.is_empty(), "public search degraded: {:?}", public.note_codes);
        ensure!(public.total == probe.pages, "public result count differs");
        probe.public_items_match =
            ids == public.items.iter().map(|item| item.history_id).collect::<Vec<_>>();
        ensure!(probe.public_items_match, "public ranking differs");
        append(
            out,
            &serde_json::json!({"kind":"probe","visits":visits,"dim":dim,"mode":mode,"probe":probe}),
        )?;
        probes.push(probe);
    }
    println!("| stage | median ms | max ms |\n|---|---:|---:|");
    let mut summary = serde_json::Map::new();
    for (name, select) in [
        ("lexical ranks + session", (|p: &Probe| p.lexical_ms) as fn(&Probe) -> f64),
        ("semantic scores", |p: &Probe| p.semantic_ms),
        ("scope pass", |p: &Probe| p.scope_ms),
        ("rank + fuse + stars", |p: &Probe| p.rank_fuse_ms),
        ("install + first page", |p: &Probe| p.first_page_ms),
        ("total (embedding excluded)", |p: &Probe| p.total_ms),
        ("public entry (test stub embedding)", |p: &Probe| p.public_ms),
    ] {
        let mut samples = probes.iter().map(select).collect::<Vec<_>>();
        samples.sort_by(f64::total_cmp);
        let median = (samples[QUERIES / 2 - 1] + samples[QUERIES / 2]) / 2.;
        let max = *samples.last().unwrap();
        println!("| {name} | {median:.2} | {max:.2} |");
        summary.insert(name.into(), serde_json::json!({"median_ms":median,"max_ms":max}));
    }
    // A profile filter leaves the whole-archive read: the scope pass reads visits by profile.
    let mut filtered = Vec::new();
    for number in 0..3 {
        let request = AiSearchRequest {
            query: format!("topic{number}"),
            limit: Some(50),
            profile_id: Some("chrome:Default".into()),
            ..Default::default()
        };
        let start = Instant::now();
        let public =
            crate::semantic_search_history(&vault, paths, &config, None, Some(&provider), &request)
                .await?;
        filtered.push(elapsed(start));
        release_cursor(&vault, public.next_cursor.as_deref())?;
        ensure!(public.total == pages as usize, "the profile filter lost pages");
    }
    filtered.sort_by(f64::total_cmp);
    println!(
        "| public entry, one profile (3 searches) | {:.2} | {:.2} |",
        filtered[1], filtered[2]
    );
    summary.insert(
        "public entry, one profile".into(),
        serde_json::json!({"median_ms":filtered[1],"max_ms":filtered[2]}),
    );
    let memory = memory();
    println!(
        "Physical footprint: current {:.2} MB; peak {:.2} MB ({})",
        memory.current_bytes as f64 / 1e6,
        memory.peak_bytes as f64 / 1e6,
        memory.method
    );
    append(
        out,
        &serde_json::json!({"kind":"summary","visits":visits,"pages":pages,"dim":dim,"mode":mode,"index_bytes":index_bytes,"queries":QUERIES,"stages":summary,"memory":memory,"embedding":"precomputed for stages; existing cfg(test) stub for public cross-check"}),
    )?;
    Ok(())
}
