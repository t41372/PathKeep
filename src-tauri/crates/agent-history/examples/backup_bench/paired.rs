//! Same-inode release fixtures. Generation, parity and archive opening are outside
//! the capture timer. Each invocation uses a new encrypted archive unless reopening
//! a saved family archive with a different parser build.
use super::parity::snapshot;
use super::*;

struct ProgressGaps {
    at: Instant,
    last: String,
    committed: u64,
    last_frame: Option<Instant>,
    first_commit: bool,
    displayed_bytes: u64,
    longest: Duration,
    between: (String, String),
}

impl ProgressGaps {
    fn record(&mut self, phase: &str, now: Instant) {
        let gap = now.duration_since(self.at);
        if gap > self.longest {
            self.longest = gap;
            self.between.0.clone_from(&self.last);
            self.between.1 = phase.to_owned();
        }
        self.at = now;
        self.last.clear();
        self.last.push_str(phase);
    }
}

pub(super) fn run(base: &Path, fixture: &Path) -> Result<()> {
    let shape = env::var("BACKUP_ARCH_SHAPE").unwrap_or_else(|_| "default".into());
    let roots = [Harness::ClaudeCode, Harness::Codex]
        .map(|harness| SourceRoot { harness, root: fixture.join(harness.as_str()) });
    let marker = fixture.join("shape");
    if !fixture.exists() {
        fs::create_dir(fixture)?;
        if shape == "default" {
            // 2000 at the everyday tier; up to the full profiled shape at the Agent scale tier.
            let mb = env::var("BACKUP_ARCH_CLAUDE_MB").unwrap_or_else(|_| "2000".into()).parse()?;
            if !(1..=17_500).contains(&mb) {
                return Err("BACKUP_ARCH_CLAUDE_MB must be 1..17500".into());
            }
            generate(&roots, mb)?;
        } else {
            let mb = env::var("BACKUP_SPEED_MB").unwrap_or_else(|_| "4090".into()).parse()?;
            shapes::generate(&roots, &shape, mb)?;
        }
        if shape == "codex-real" {
            fs::write(fixture.join("equal-size-thread-pairs"), [])?;
        }
        fs::write(&marker, &shape)?;
        std::thread::sleep(Duration::from_secs(3));
    }
    if fs::read_to_string(marker)? != shape {
        return Err("fixture shape mismatch".into());
    }
    if shape == "codex-real" && !fixture.join("equal-size-thread-pairs").is_file() {
        return Err(
            "this codex-real fixture predates multi-source threads; choose a new fixture directory"
                .into(),
        );
    }
    // The perf harness keeps only the sources (scripts/fixtures/everyday-agents.mjs). Its
    // Agent scale tier would otherwise back up 17 GB into an archive it then deletes.
    if env::var_os("BACKUP_ARCH_GENERATE_ONLY").is_some() {
        return Ok(());
    }
    // Resolved as the app resolves a source folder, so a fixture can link to a tool's folder
    // elsewhere (the reviewed handle refuses a symbolic link).
    let selected = roots
        .into_iter()
        .filter(|r| r.root.is_dir())
        .map(|r| Ok(SourceRoot { harness: r.harness, root: normalized_root(&r.root)? }))
        .collect::<Result<Vec<_>>>()?;
    let path = env::var_os("BACKUP_ARCH_KEEP_ARCHIVE")
        .map_or_else(|| base.join("encrypted"), PathBuf::from);
    let (archive, store) = encrypted_archive(&path)?;
    let grants = selected
        .iter()
        .map(|r| Ok((r.root.clone(), directory_identity(&directory_handle(&r.root)?)?)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    if env::var_os("BACKUP_ARCH_SNAPSHOT_ONLY").is_some() {
        return snapshot(
            &archive,
            &store,
            Path::new(&env::var_os("BACKUP_ARCH_PARITY").ok_or("parity output required")?),
        );
    }
    let (mut expected, mut source_bytes) = (0_u64, 0_u64);
    for entry in selected.iter().flat_map(|root| walkdir::WalkDir::new(&root.root)) {
        let entry = entry?;
        if entry.file_type().is_file() {
            expected += 1;
            source_bytes += entry.metadata()?.len();
        }
    }
    println!("fixture files={expected} source_bytes={source_bytes}");
    let reopen = env::var_os("BACKUP_ARCH_REOPEN").is_some();
    // A saved archive that has not seen this fixture's tool yet (another tool's archive): its
    // backup is that tool's first, as when someone turns a second tool on later.
    let added = reopen && env::var_os("BACKUP_ARCH_ADD").is_some();
    let stages: &[&str] = if added {
        &["first"]
    } else if reopen {
        &["reread"]
    } else if env::var_os("BACKUP_ARCH_REREAD").is_some() {
        &["first", "unchanged", "reread"]
    } else {
        &["first", "unchanged"]
    };
    for &stage in stages {
        let progress = Arc::new(Mutex::new(ProgressGaps {
            at: Instant::now(),
            last: "start".into(),
            committed: 0,
            last_frame: None,
            first_commit: false,
            displayed_bytes: 0,
            longest: Duration::ZERO,
            between: Default::default(),
        }));
        let observer = progress.clone();
        let options = BackupOptions {
            max_record_bytes: BackupOptions::default().max_record_bytes
                - usize::from(stage == "reread" && !reopen),
            approved_directories: Some(grants.clone()),
            progress: Some(Arc::new(move |event| {
                let mut state = observer.lock().unwrap();
                state.committed += event.committed_bytes();
                let first = event.phase == "raw_committed" && !state.first_commit;
                state.first_commit |= first;
                let terminal = matches!(event.phase.as_str(), "finishing" | "index");
                if !matches!(
                    event.phase.as_str(),
                    "file_found"
                        | "raw_committed"
                        | "evidence_written"
                        | "new-root"
                        | "updated-root"
                        | "new-child"
                        | "reader_cleanup"
                        | "index_bytes"
                        | "index"
                        | "finishing"
                ) || (!first
                    && !terminal
                    && state.last_frame.is_some_and(|t| t.elapsed() < Duration::from_millis(100)))
                {
                    return;
                }
                state.last_frame = Some(Instant::now());
                let bytes = state.committed;
                if bytes != state.displayed_bytes {
                    state.displayed_bytes = bytes;
                    state.record(&event.phase, Instant::now());
                }
            })),
            ..Default::default()
        };
        let cancel = options.cancel.clone();
        let lease = archive.reserve_backup(options)?;
        let run = archive.start_backup_run()?;
        let _ = fs::write("/proc/self/clear_refs", "5");
        let start = Instant::now();
        let roles = [vault_store::Db::AgentHistoryEvidence, vault_store::Db::AgentHistoryReadModel];
        let before = roles.map(|db| store.metrics(db));
        let cpu = cpu_seconds()?;
        progress.lock().unwrap().at = start;
        println!("begin {stage} pid={}", std::process::id());
        let capture = || lease.execute(run, &selected, vec![]);
        let report = if env::var_os("BACKUP_ARCH_CANCEL").is_some() {
            let delay_ms = env::var("BACKUP_ARCH_CANCEL_AFTER_MS")
                .ok()
                .map(|value| value.parse::<u64>())
                .transpose()?
                .unwrap_or(3000);
            let requested = std::thread::scope(|scope| {
                let timer = scope.spawn(|| {
                    std::thread::sleep(Duration::from_millis(delay_ms));
                    let requested = Instant::now();
                    cancel.cancel();
                    requested
                });
                let result = capture();
                let end = Instant::now();
                (end - timer.join().unwrap(), result)
            });
            println!(
                "cancel_ms={:.3} result={:?}",
                requested.0.as_secs_f64() * 1000.,
                requested.1.as_ref().map(|r| &r.status)
            );
            // Inspect durable raw revisions and the serving catalog before a reader API
            // can repair anything after Stop.
            let saved = store.read(vault_store::Db::AgentHistoryEvidence, |tx| tx.query(
                "SELECT id,latest_revision_id FROM ah_sources WHERE kind='transcript' AND latest_revision_id IS NOT NULL",
                (), |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?))))?;
            let visible = store.read(vault_store::Db::AgentHistoryReadModel, |tx| tx.query(
                "SELECT m.source,v.revision FROM ah_reader_member m JOIN ah_reader_head h ON h.publication=m.publication
                JOIN ah_reader_version v ON v.token=m.version", (), |r| Ok((r.get::<String>(0)?,r.get::<i64>(1)?))))?
                .into_iter().collect::<std::collections::HashSet<_>>();
            let missing = saved.iter().filter(|row| !visible.contains(*row)).count();
            println!(
                "stopped_transcripts={} visible={} missing={missing}",
                saved.len(),
                saved.len() - missing
            );
            if missing > 0 {
                return Err("saved transcripts missing immediately after Stop".into());
            }
            return match requested.1 {
                Err(agent_history::Error::Cancelled) => Ok(()),
                Ok(r) if r.status == "interrupted" => Ok(()),
                _ => Err("capture did not acknowledge cancellation".into()),
            };
        } else if stage == "first" && env::var_os("BACKUP_ARCH_INTERACTIVE").is_some() {
            interactive::during(&archive, &store, capture)?
        } else {
            capture()?
        };
        let end = Instant::now();
        let end_cpu = cpu_seconds()?;
        println!("end {stage}");
        print_paths(&report);
        println!("writer windows={} groups={}", report.writer_windows, report.writer_groups);
        for (db, before) in roles.into_iter().zip(before) {
            let after = store.metrics(db);
            let reads = after.read_jobs - before.read_jobs;
            let writes = after.write_jobs - before.write_jobs;
            let rates = job_rates(reads, writes, report.captured);
            println!("jobs {db:?}: reads={reads} writes={writes} per_saved_file {rates}");
        }
        let mut state = progress.lock().unwrap();
        let tail = end.duration_since(state.at);
        println!(
            "displayed_bytes={} longest_gap_until_last_commit_s={:.4} terminal_gap_s={:.4}",
            state.displayed_bytes,
            state.longest.as_secs_f64(),
            tail.as_secs_f64()
        );
        state.record("end", end);
        let gap = state.longest;
        if state.displayed_bytes != report.bytes {
            return Err(format!(
                "displayed {} committed bytes, saved {}",
                state.displayed_bytes, report.bytes
            )
            .into());
        }
        println!("longest real progress gap from {} to {}", state.between.0, state.between.1);
        let status = fs::read_to_string("/proc/self/status")?;
        let rss = status.lines().find(|l| l.starts_with("VmHWM:")).ok_or("missing RSS")?;
        println!(
            "{stage} wall_s={:.4} cpu_s={:.4} gap_s={:.4} {rss} source_read={} saved={} unchanged={} status={}",
            (end - start).as_secs_f64(),
            end_cpu.0 - cpu.0 + end_cpu.1 - cpu.1,
            gap.as_secs_f64(),
            lease.source_bytes_read(),
            report.captured,
            report.unchanged,
            report.status
        );
        let saved = if stage == "first" { expected } else { 0 };
        if report.status != "complete"
            || report.bytes != if stage == "first" { source_bytes } else { 0 }
            || report.captured != saved
            || report.unchanged != expected - saved
        {
            return Err("unexpected capture receipts".into());
        }
    }
    if let Some(out) = env::var_os("BACKUP_ARCH_PARITY") {
        snapshot(&archive, &store, Path::new(&out))?;
    }
    Ok(())
}
