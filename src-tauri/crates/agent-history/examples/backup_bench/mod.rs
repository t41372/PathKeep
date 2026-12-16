//! End-to-end capture timing on synthetic, directory-bound tool roots. The parent owns
//! the temporary tree so a failed child leaves neither transcripts nor an archive.
//! Owner admission, IPC delivery and optional semantic jobs are outside the timer.

use agent_history::{
    Archive, Harness, SourceRoot,
    capture::{BackupOptions, directory_handle, directory_identity, normalized_root},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env, fs,
    fs::{File, OpenOptions},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[allow(dead_code)]
#[path = "../../tests/support/real_shape/text.rs"]
mod text;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MB: u64 = 1_000_000;

pub fn run() -> Result<()> {
    if env::args().nth(1).as_deref() == Some("--child") {
        return measure(&env::current_dir()?);
    }
    // A disk with room for the corpus and its archive (several GB by default).
    let base = env::var_os("BACKUP_SPEED_BASE").map(PathBuf::from).unwrap_or_else(env::temp_dir);
    fs::create_dir_all(&base)?;
    let tmp = tempfile::Builder::new().prefix("backup-speed-").tempdir_in(&base)?;
    let home = tmp.path().join("home");
    fs::create_dir(&home)?;
    let status = Command::new(env::current_exe()?)
        .arg("--child")
        .current_dir(tmp.path())
        .env("HOME", &home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("TMPDIR", tmp.path())
        .status()?;
    if !status.success() {
        return Err(format!("capture benchmark exited with {status}").into());
    }
    Ok(())
}

mod corpus;
mod interactive;
mod paired;
mod parity;
mod rollouts;
mod shapes;
use corpus::generate;

struct Session {
    tool: Harness,
    id: String,
    path: PathBuf,
    rng: text::Rng,
    turn: usize,
    launches: usize,
    attachments: Vec<String>,
    base: Option<(String, usize)>,
    first_launch: usize,
    agent: Option<(String, String)>,
    /// Codex writes the person's message twice: as model input and as the copy its
    /// own screen shows (`user_message`). A rollout without the copy is the old
    /// format, kept for one file in 16 so that path stays measured.
    ui_copy: bool,
}

impl Session {
    fn new(root: &SourceRoot, index: usize) -> Self {
        let mut rng = text::Rng::new(index as u64 * 2 + u64::from(root.harness == Harness::Codex));
        let id = rng.uuid();
        let relative = if root.harness == Harness::Codex {
            format!("sessions/2026/11/10/rollout-2026-11-10T12-00-00-{id}.jsonl.zst")
        } else {
            format!("projects/-synthetic-project-{}/{id}.jsonl", index % 16)
        };
        Self {
            tool: root.harness,
            id,
            path: root.root.join(relative),
            rng,
            turn: 0,
            launches: 0,
            attachments: Vec::new(),
            base: None,
            first_launch: 0,
            agent: None,
            ui_copy: index % 16 != 0,
        }
    }

    // Native envelopes follow the real_shape fixtures. Most bytes are command output.
    fn turn(&mut self, out: &mut impl Write) -> io::Result<()> {
        let stamp = chrono::DateTime::from_timestamp(1_794_312_000 + 43 * self.turn as i64, 0)
            .expect("synthetic timestamp")
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let call = format!("call-{}", self.turn);
        let prompt = self.rng.text(40, 240);
        let reply = self.rng.text(80, 800);
        let result = self.rng.text(1200, 16_000);
        if self.tool == Harness::Codex {
            if self.turn == 0 {
                let mut meta = rollout_header(&self.id, &stamp);
                if let Some((id, bytes)) = &self.base {
                    meta["payload"]["history_base"] =
                        json!({"thread_id":id,"end_ordinal_exclusive":1,"end_byte_offset":bytes});
                }
                row(out, meta)?;
                if !self.attachments.is_empty() {
                    let content = self
                        .attachments
                        .iter()
                        .map(|path| json!({"type":"local_image","path":path}))
                        .collect::<Vec<_>>();
                    row(
                        out,
                        json!({"type":"response_item","timestamp":stamp,"payload":{
                        "type":"message","role":"user","content":content}}),
                    )?;
                }
            }
            // Each turn opens with its settings, as Codex records them; PathKeep starts a
            // turn there and pairs the two copies of the message within it.
            row(
                out,
                json!({"type":"turn_context","timestamp":stamp,"payload":{
                "cwd":"/synthetic/backup-speed","model":"gpt-5-codex"}}),
            )?;
            row(
                out,
                json!({"type":"response_item","timestamp":stamp,"payload":{
                "type":"message","role":"user","content":[{"type":"input_text","text":prompt}]}}),
            )?;
            if self.ui_copy {
                row(
                    out,
                    json!({"type":"event_msg","timestamp":stamp,"payload":{
                    "type":"user_message","message":prompt,"images":[]}}),
                )?;
            }
            for item in [
                json!({"type":"function_call","name":"exec_command","call_id":call,"arguments":"{\"cmd\":\"cargo check\"}"}),
                json!({"type":"function_call_output","call_id":call,"output":result}),
                json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":reply}]}),
            ] {
                row(out, json!({"type":"response_item","timestamp":stamp,"payload":item}))?;
            }
        } else {
            let messages = [
                ("user", json!(prompt)),
                (
                    "assistant",
                    json!([{"type":"tool_use","id":call,"name":"Bash","input":{"command":"cargo check"}}]),
                ),
                ("user", json!([{"type":"tool_result","tool_use_id":call,"content":result}])),
                ("assistant", json!([{"type":"text","text":reply}])),
            ];
            for (n, (role, content)) in messages.into_iter().enumerate() {
                let seq = self.turn * 4 + n;
                let mut value = json!({"type":role,"sessionId":self.id,"uuid":format!("{}-{seq}",self.id),
                    "parentUuid":seq.checked_sub(1).map(|i| format!("{}-{i}",self.id)),
                    "timestamp":stamp,"cwd":"/synthetic/backup-speed","message":{"role":role,"content":content}});
                if n == 1 && self.turn == 0 && self.launches > 0 {
                    value["message"]["content"].as_array_mut().unwrap().extend(
                        (self.first_launch..self.first_launch+self.launches).map(|id|
                            json!({"type":"tool_use","id":format!("launch-{id}"),"name":"Agent","input":{"prompt":"inspect module"}})));
                }
                if let Some((parent, agent)) = &self.agent {
                    value["sessionId"] = json!(parent);
                    value["agentId"] = json!(agent);
                    value["isSidechain"] = json!(true);
                }
                if n == 2 {
                    value["toolUseResult"] =
                        json!({"stdout":result,"stderr":"","interrupted":false});
                }
                row(out, value)?;
            }
        }
        self.turn += 1;
        Ok(())
    }

    fn create(&mut self, target: u64) -> Result<()> {
        fs::create_dir_all(self.path.parent().unwrap())?;
        let file = File::create_new(&self.path)?;
        if self.path.extension().is_some_and(|e| e == "zst") {
            let mut out = zstd::Encoder::new(file, 3)?;
            // Flush blocks inside a single native frame to budget *compressed* bytes.
            loop {
                self.turn(&mut out)?;
                out.flush()?;
                if out.get_ref().metadata()?.len() >= target {
                    break;
                }
            }
            out.finish()?;
        } else {
            let mut out = BufWriter::new(file);
            loop {
                self.turn(&mut out)?;
                if out.get_ref().metadata()?.len() + out.buffer().len() as u64 >= target {
                    break;
                }
            }
            out.flush()?;
        }
        Ok(())
    }

    fn append(&mut self) -> Result<()> {
        let file = OpenOptions::new().append(true).open(&self.path)?;
        if self.path.extension().is_some_and(|e| e == "zst") {
            let mut out = zstd::Encoder::new(file, 3)?;
            self.turn(&mut out)?;
            out.finish()?;
        } else {
            let mut out = BufWriter::new(file);
            self.turn(&mut out)?;
            out.flush()?;
        }
        Ok(())
    }
}

fn rollout_header(id: &str, stamp: &str) -> Value {
    json!({"timestamp":stamp,"type":"session_meta","payload":{
        "id":id,"cwd":"/synthetic/backup-speed","timestamp":stamp,"source":"cli"}})
}

fn row(out: &mut impl Write, value: Value) -> io::Result<()> {
    serde_json::to_writer(&mut *out, &value)?;
    out.write_all(b"\n")
}

// Only the append experiment needs per-file timing: the other 1,233
// transcripts are unchanged and still contribute to whole-backup wall time.
#[derive(Default)]
struct AppendTiming {
    file_start: Option<Instant>,
    bytes: u64,
    raw: Duration,
    published: Duration,
}
impl AppendTiming {
    fn observe(&mut self, p: &agent_history::capture::BackupProgress) {
        match p.phase.as_str() {
            "file_found" => self.file_start = Some(Instant::now()),
            "raw_committed" => {
                self.bytes = p.bytes;
                self.raw = self.file_start.expect("found transcript").elapsed();
            }
            "updated-root" => self.published = self.file_start.expect("found transcript").elapsed(),
            _ => {}
        }
    }
}

// Match Vault::storage_config and Vault::attach_conversations for the roles used
// by capture. In particular, standalone archives omit the desktop pair seals.
fn encrypted_archive(root: &Path) -> Result<(Arc<Archive>, Arc<vault_store::Store>)> {
    use agent_history::{AgentHistoryResources, schema_steps};
    use vault_crypto::{Envelope, KdfParams, TempCryptIo};
    use vault_layout::ArtifactId;
    use vault_store::{Config, Db, Store};

    let password = b"synthetic speed bench";
    let key = if env::var_os("BACKUP_ARCH_REOPEN").is_some() {
        Envelope::parse(&fs::read(root.join("bench.envelope"))?)?.unwrap(password)?
    } else {
        fs::create_dir(root)?;
        let (envelope, key) = Envelope::create(password, KdfParams::RECOMMENDED)?;
        if env::var_os("BACKUP_ARCH_KEEP_ARCHIVE").is_some() {
            fs::write(root.join("bench.envelope"), envelope.to_bytes())?;
        }
        key
    };
    let roles = [Db::AgentHistoryEvidence, Db::AgentHistoryReadModel];
    let mut config = Config::new(root);
    config.databases = vec![Db::Scratch, roles[0], roles[1]];
    config.pair_seals = true;
    for db in roles {
        config.migrations.register(db, schema_steps(db));
    }
    config.keys =
        Db::ALL.map(|db| Some(*key.derive(vault_layout::database_spec(db).key).expose_bytes()));
    config.io = Some(TempCryptIo::new(&key).map_err(io::Error::other)?);
    let index = ArtifactId::AgentHistorySearch;
    let resources = AgentHistoryResources {
        search_path: vault_layout::path(root, index),
        search_key: Some(key.derive(vault_layout::spec(index).file_key.expect("search purpose"))),
    };
    let store = Arc::new(Store::open(config)?);
    let archive =
        Arc::new(Archive::from_store_controlled(store.clone(), resources, &Default::default())?);
    archive.enable_idle_reader_collection();
    Ok((archive, store))
}

/// One first backup of copies of real tool folders: `<source>/claude-code` stands for
/// `~/.claude` and `<source>/codex` for `~/.codex`; either may be absent. What slows a
/// backup down (hundreds of subagents under one conversation, very long lines) is hard
/// to invent, so this times the folders people have. Only sizes and the backup's own
/// counts are printed, never what the files say.
fn measure_folders(base: &Path, source: &Path) -> Result<()> {
    let roots: Vec<SourceRoot> = [(Harness::ClaudeCode, "claude-code"), (Harness::Codex, "codex")]
        .into_iter()
        .map(|(harness, dir)| SourceRoot { harness, root: source.join(dir) })
        .filter(|root| root.root.is_dir())
        .collect();
    if roots.is_empty() {
        return Err("BACKUP_SPEED_SOURCE holds neither claude-code nor codex".into());
    }
    let (archive, store) = encrypted_archive(&base.join("encrypted"))?;
    // Names each statement that opened an ephemeral table (a new temporary file per run) and
    // how often. Every statement is explained once more while this is on, so keep the folders
    // small; the time printed then means nothing.
    let census = env::var_os("BACKUP_SPEED_EPHEMERAL").is_some();
    let dbs = [vault_store::Db::AgentHistoryEvidence, vault_store::Db::AgentHistoryReadModel];
    if census {
        for db in dbs {
            store.capture_query_plans(db, true)?;
        }
    }
    let mut grants = BTreeMap::new();
    for r in &roots {
        grants.insert(normalized_root(&r.root)?, directory_identity(&directory_handle(&r.root)?)?);
    }
    let lease = archive.reserve_backup(BackupOptions {
        approved_directories: Some(grants.clone()),
        ..Default::default()
    })?;
    let run = archive.start_backup_run()?;
    println!("begin first pid={}", std::process::id());
    let cpu = cpu_seconds()?;
    let start = Instant::now();
    let report = lease.execute(run, &roots, vec![])?;
    let wall = start.elapsed().as_secs_f64();
    let (user, system) = cpu_seconds()?;
    println!(
        "cpu user_s={:.3} system_s={:.3} files/s={:.3}",
        user - cpu.0,
        system - cpu.1,
        report.captured as f64 / wall
    );
    println!(
        "first wall_s={wall:.3} source_bytes={} saved_files={} MB/s={:.3} captured={} unchanged={} revision_bytes={} issues={} status={}",
        report.bytes,
        report.captured,
        report.bytes as f64 / MB as f64 / wall,
        report.captured,
        report.unchanged,
        report.bytes,
        report.issues.len(),
        report.status
    );
    print_paths(&report);
    // What the backup could not save, by code and by the kind of place, never the place:
    // folder names other than the tools' own become `*`, and paths in details `<path>`.
    let mut issues = BTreeMap::<String, u64>::new();
    let warnings = report.capture_outcome.iter().flat_map(|o| &o.warnings).map(|w| &w.diagnostic);
    for (kind, issue) in
        report.issues.iter().map(|i| ("issue", i)).chain(warnings.map(|w| ("warning", w)))
    {
        const KNOWN: [&str; 7] = [
            "projects",
            "subagents",
            "tool-results",
            "workflows",
            "sessions",
            "archived_sessions",
            "uploads",
        ];
        let shape = issue.path.as_deref().map_or("-".to_owned(), |path| {
            let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
            let last = parts.len().saturating_sub(1);
            parts
                .iter()
                .enumerate()
                .map(|(i, part)| match (i == last, part.rsplit_once('.')) {
                    _ if KNOWN.contains(part) => (*part).to_owned(),
                    (true, Some((_, ext))) if ext.len() <= 8 => format!("*.{ext}"),
                    _ => "*".to_owned(),
                })
                .collect::<Vec<_>>()
                .join("/")
        });
        let detail = issue.detail.as_deref().map_or(String::new(), |d| {
            d.split_whitespace()
                .map(|w| if w.contains(['/', '\\']) { "<path>" } else { w })
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(160)
                .collect()
        });
        *issues.entry(format!("{kind} {} | {shape} | {detail}", issue.code)).or_default() += 1;
    }
    for (issue, n) in &issues {
        println!("{n:6} {issue}");
    }
    // Every note the run counted, by tool and code; the samples above stop at 128.
    let run = report.run_id;
    let notes = store.read(vault_store::Db::AgentHistoryEvidence, move |s| {
        s.query(
            "SELECT tool,code,sum(seen) FROM ah_run_note_counts WHERE run_id=?1 GROUP BY tool,code",
            [run],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<i64>(2)?)),
        )
    })?;
    for (tool, code, seen) in notes {
        println!("{seen:6} note {tool} {code}");
    }
    // On a busy computer a small job costs mostly the wait for its thread, so the number of
    // jobs a file sends says as much about speed there as the time measured here does.
    for db in dbs {
        let m = store.metrics(db);
        let rates = job_rates(m.read_jobs, m.write_jobs, report.captured);
        println!(
            "jobs {db:?}: reads={} writes={} per_saved_file {rates} passive_checkpoints={} truncate_checkpoints={}",
            m.read_jobs, m.write_jobs, m.passive_checkpoints, m.truncate_checkpoints
        );
    }
    // The same folders again, untouched: what a scheduled backup costs when nothing changed.
    // Files settle their unchanged facts only once their change time is past two seconds.
    drop(lease);
    std::thread::sleep(std::time::Duration::from_secs(3));
    let lease = archive.reserve_backup(BackupOptions {
        approved_directories: Some(grants.clone()),
        ..Default::default()
    })?;
    let run = archive.start_backup_run()?;
    let start = Instant::now();
    let again = lease.execute(run, &roots, vec![])?;
    println!(
        "unchanged wall_s={:.3} captured={} unchanged={} status={}",
        start.elapsed().as_secs_f64(),
        again.captured,
        again.unchanged,
        again.status
    );
    print_paths(&again);
    if census {
        for db in dbs {
            let mut runs = BTreeMap::<String, u64>::new();
            for sql in store.take_ephemeral_tables(db)? {
                *runs.entry(sql.split_whitespace().collect::<Vec<_>>().join(" ")).or_default() += 1;
            }
            let mut runs = runs.into_iter().collect::<Vec<_>>();
            runs.sort_by_key(|row| std::cmp::Reverse(row.1));
            println!("ephemeral {db:?}: {} runs", runs.iter().map(|r| r.1).sum::<u64>());
            for (sql, n) in runs {
                println!("  {n:7} {}", sql.chars().take(220).collect::<String>());
            }
        }
    }
    Ok(())
}

fn measure(base: &Path) -> Result<()> {
    if let Some(source) = env::var_os("BACKUP_SPEED_SOURCE") {
        return measure_folders(base, Path::new(&source));
    }
    if let Some(fixture) = env::var_os("BACKUP_ARCH_FIXTURE") {
        return paired::run(base, Path::new(&fixture));
    }
    let mb = env::var("BACKUP_SPEED_MB").unwrap_or_else(|_| "2000".into()).parse::<u64>()?;
    if !(1..=17_500).contains(&mb) {
        return Err("BACKUP_SPEED_MB must be 1..17500".into());
    }
    let roots = [Harness::ClaudeCode, Harness::Codex]
        .map(|harness| SourceRoot { harness, root: base.join(harness.as_str()) });
    let shape = env::var("BACKUP_ARCH_SHAPE").ok();
    let corpus = match &shape {
        Some(kind) => shapes::generate(&roots, kind, mb)?,
        None => generate(&roots, mb)?,
    };
    let selected: Vec<_> = roots.iter().filter(|r| r.root.exists()).cloned().collect();
    let mut files = corpus.transcripts;
    let mut largest_file = (0, 0);
    let mut largest_bytes = 0;
    for (tool, group) in files.iter().enumerate() {
        if group.is_empty() {
            continue;
        }
        let mut sizes = Vec::new();
        for (i, file) in group.iter().enumerate() {
            let bytes = fs::metadata(&file.path)?.len();
            if bytes > largest_bytes {
                largest_bytes = bytes;
                largest_file = (tool, i);
            }
            sizes.push(bytes);
        }
        sizes.sort_unstable();
        println!(
            "{} files={} bytes={} p50={} p90={} p99={} max={} over_10MB={}",
            roots[tool].harness.as_str(),
            sizes.len(),
            sizes.iter().sum::<u64>(),
            sizes[sizes.len() / 2],
            sizes[sizes.len() * 9 / 10],
            sizes[sizes.len() * 99 / 100],
            sizes.last().unwrap(),
            sizes.iter().filter(|&&s| s > 10 * MB).count()
        );
    }
    let (archive, store) = encrypted_archive(&base.join("encrypted"))?;
    let append_largest = env::var_os("BACKUP_SPEED_APPEND_LARGEST").is_some();
    let stages: &[&str] = if shape.is_some() {
        &["first", "unchanged"]
    } else if append_largest {
        &["first", "append-largest", "append-largest", "append-largest"]
    } else {
        &["first", "unchanged", "changed"]
    };
    for &stage in stages {
        if stage == "append-largest" {
            files[largest_file.0][largest_file.1].append()?;
        }
        let mut changed = 0;
        if stage == "changed" {
            for (root, group) in roots.iter().zip(&mut files) {
                let original = group.len();
                for i in 0..10.min(original) {
                    group[i * original / 10.min(original)].append()?;
                    let mut new = Session::new(root, original + i);
                    new.create(244_000)?;
                    group.push(new);
                    changed += 2;
                }
            }
        }
        let sizes = files
            .iter()
            .flatten()
            .map(|s| fs::metadata(&s.path).map(|m| m.len()))
            .collect::<io::Result<Vec<_>>>()?;
        let timing = Arc::new(Mutex::new(AppendTiming::default()));
        let observer = timing.clone();
        let mut grants = BTreeMap::new();
        for r in &selected {
            grants.insert(
                normalized_root(&r.root)?,
                directory_identity(&directory_handle(&r.root)?)?,
            );
        }
        let lease = archive.reserve_backup(BackupOptions {
            approved_directories: Some(grants),
            progress: Some(Arc::new(move |p| {
                if stage == "append-largest" {
                    observer.lock().unwrap().observe(&p);
                }
            })),
            ..Default::default()
        })?;
        let run = archive.start_backup_run()?;
        // Linux resets VmHWM to current RSS; elsewhere peak memory is not reported. The
        // archive and its warm caches stay open across all three calls, as in one session.
        let _ = fs::write("/proc/self/clear_refs", "5");
        println!("begin {stage} pid={}", std::process::id());
        let roles = [vault_store::Db::AgentHistoryEvidence, vault_store::Db::AgentHistoryReadModel];
        let before = roles.map(|db| store.metrics(db));
        let cpu = cpu_seconds()?;
        let start = Instant::now();
        let capture = || lease.execute(run, &selected, vec![]);
        let report = if stage == "first" && env::var_os("BACKUP_ARCH_INTERACTIVE").is_some() {
            interactive::during(&archive, &store, capture)?
        } else {
            capture()?
        };
        let wall = start.elapsed().as_secs_f64();
        println!("end {stage}");
        print_paths(&report);
        let native = lease.phase_times();
        println!(
            "native membership={:.6} reader={:.6}",
            native.membership.as_secs_f64(),
            native.reader_publication.as_secs_f64()
        );
        let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
        let rss = status.lines().find(|l| l.starts_with("VmHWM:")).unwrap_or("VmHWM: n/a");
        let (user, system) = cpu_seconds()?;
        println!("cpu user_s={:.3} system_s={:.3}", user - cpu.0, system - cpu.1);
        for (db, before) in roles.into_iter().zip(before) {
            let after = store.metrics(db);
            let (r, w) = (after.read_jobs - before.read_jobs, after.write_jobs - before.write_jobs);
            let rates = job_rates(r, w, report.captured);
            println!(
                "jobs {db:?}: reads={r} writes={w} per_saved_file {rates} passive_checkpoints={} truncate_checkpoints={}",
                after.passive_checkpoints - before.passive_checkpoints,
                after.truncate_checkpoints - before.truncate_checkpoints
            );
        }
        println!("source_read_bytes={}", lease.source_bytes_read());
        let source = sizes.iter().sum::<u64>() + corpus.other_bytes;
        let file_count = sizes.len() as u64 + corpus.other_files;
        println!(
            "{stage} wall_s={wall:.3} source_bytes={source} MB/s={:.3} files/s={:.3} {rss} captured={} unchanged={} revision_bytes={} status={}",
            source as f64 / MB as f64 / wall,
            file_count as f64 / wall,
            report.captured,
            report.unchanged,
            report.bytes,
            report.status
        );
        if stage == "append-largest" {
            let time = timing.lock().unwrap();
            println!(
                "largest_bytes={} largest_file_s={:.3} largest_raw_s={:.3}",
                time.bytes,
                time.published.as_secs_f64(),
                time.raw.as_secs_f64()
            );
        }
        let expected = match stage {
            "first" => file_count,
            "changed" => changed,
            "append-largest" => 1,
            _ => 0,
        };
        if report.status != "complete"
            || report.captured != expected
            || report.unchanged != file_count - expected
        {
            return Err(format!("unexpected capture outcome: {:?}", report.issues).into());
        }
    }
    Ok(())
}

fn print_paths(report: &agent_history::capture::BackupReport) {
    println!(
        "paths batch_files={} batch_bytes={} batch_transcript_bytes={} per_file_files={} per_file_bytes={}",
        report.batch_files,
        report.batch_bytes,
        report.batch_transcript_bytes,
        report.captured - report.batch_files,
        report.bytes - report.batch_bytes
    );

    let grouped = report.batch_files + report.grouped_unchanged_files;
    let bytes = report.batch_bytes + report.grouped_unchanged_bytes;
    println!(
        "observed_paths batch_files={grouped} batch_bytes={bytes} per_file_files={} per_file_bytes={}",
        report.captured + report.unchanged - grouped,
        report.bytes + report.unchanged_bytes - bytes
    );
}

fn job_rates(reads: u64, writes: u64, saved: u64) -> String {
    if saved == 0 {
        return "reads=n/a writes=n/a".into();
    }
    format!("reads={:.3} writes={:.3}", reads as f64 / saved as f64, writes as f64 / saved as f64)
}

#[cfg(unix)]
fn cpu_seconds() -> io::Result<(f64, f64)> {
    let mut usage = std::mem::MaybeUninit::uninit();
    // SAFETY: getrusage initializes the pointed-to rusage on success.
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let usage = unsafe { usage.assume_init() };
    let seconds = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
    Ok((seconds(usage.ru_utime), seconds(usage.ru_stime)))
}
#[cfg(windows)]
fn cpu_seconds() -> io::Result<(f64, f64)> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: the pseudo-handle of the current process is always valid, and each pointer names
    // one FILETIME that the call fills.
    if unsafe { GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // FILETIME counts 100-nanosecond intervals.
    let seconds = |t: &FILETIME| {
        ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) as f64 / 1e7
    };
    Ok((seconds(user), seconds(kernel)))
}
