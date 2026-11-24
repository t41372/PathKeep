//! Responsibilities: hold the agent archive to its size budget, per role and per source
//! byte, on a corpus shaped like real Claude Code and Codex transcripts; and check that
//! only what was said (the person's prompts, the assistant's replies, its thinking text
//! and the commands it ran in the tool's own shell) reaches the search index, and that no
//! other content (tool input and output, injected text, attachments, logged requests,
//! images, signatures, encrypted reasoning) reaches the read model. The budgets and the
//! scope are docs/architecture/agent-archive-size-tradeoff.md §3 and §4.
//! Not responsible for: the onboarding estimate's coefficients (preview_growth.rs), or
//! how the corpus is written and measured (support/real_shape/).
#[path = "support/real_shape/mod.rs"]
mod real_shape;

use agent_history::{Archive, Harness, SourceRoot};
use real_shape::{CLAUDE_SHARES, SUBAGENT_SHARE};
use real_shape::{Corpus, Marker, Sizes, finder, measure, tiny};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use vault_layout::{ArtifactId, path};

const SEED: u64 = 0x5eed_0a4c_41ce_2026;
const ROLES: [&str; 3] = ["evidence", "read model", "search"];
/// Bytes of growth per on-disk source byte (trade-off §4).
const CLAUDE_BUDGET: [f64; 3] = [0.35, 0.24, 0.04];
const CODEX_BUDGET: [f64; 3] = [1.15, 0.38, 0.08];
/// A one-message backup must cost under this share of every budget, so the ratios
/// measure the corpus and not the archive's fixed cost.
const FIXED_SHARE: f64 = 0.05;
/// Minimum decoded bytes per cohort. The writer finishes the current session,
/// so the last rollout can take the cohort past its target. The fixed-cost check
/// below verifies that each role measures corpus growth at this size.
const BUDGET_SIZES: Sizes = Sizes { claude: 24_000_000, codex: 26_000_000, other: 1_000_000 };
/// The markers sit in each tool's first session, so a small corpus is enough.
const SENTINEL_SIZES: Sizes = Sizes { claude: 4_000_000, codex: 3_000_000, other: 400_000 };
const PASSWORD: &[u8] = b"fixture";
const PROJECT: &str = "/home/dev/ledger";

fn role(id: usize) -> ArtifactId {
    [
        ArtifactId::AgentHistoryEvidence,
        ArtifactId::AgentHistoryReadModel,
        ArtifactId::AgentHistorySearch,
    ]
    .into_iter()
    .nth(id)
    .unwrap()
}

fn tree(p: &Path) -> u64 {
    if !p.exists() {
        return 0;
    }
    if p.is_file() {
        return p.metadata().unwrap().len();
    }
    fs::read_dir(p).unwrap().map(|f| tree(&f.unwrap().path())).sum()
}

/// A database file and its companions (`-wal`, `-shm`, `-journal`), or a directory.
fn files_of(root: &Path, id: usize) -> Vec<PathBuf> {
    let main = path(root, role(id));
    if main.is_dir() {
        return vec![main];
    }
    let name = main.file_name().unwrap().to_string_lossy().into_owned();
    let Ok(entries) = fs::read_dir(main.parent().unwrap()) else { return Vec::new() };
    entries
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(&name))
        .collect()
}

/// Bytes on disk of each role, companions included; free pages are inside the files.
fn sizes(root: &Path) -> [u64; 3] {
    std::array::from_fn(|id| files_of(root, id).iter().map(|p| tree(p)).sum())
}

/// Free pages of an unencrypted database, which its file size already counts.
fn free_bytes(db: &Path) -> Option<u64> {
    let c = rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .ok()?;
    let pages: i64 = c.query_row("PRAGMA freelist_count", [], |r| r.get(0)).ok()?;
    let size: i64 = c.query_row("PRAGMA page_size", [], |r| r.get(0)).ok()?;
    Some((pages * size) as u64)
}

/// Compact a private copy after dropping the event table (SQLite drops its
/// indexes with it). Keep the cohort's page encryption for the measured copy.
fn without_events(root: &Path, encrypted: bool, markers: &[Marker], codex: bool) -> (u64, String) {
    use vault_store::{Config, Db, Priority, Store};
    let copy = tempfile::tempdir().unwrap();
    let role = Db::AgentHistoryReadModel;
    let mut cfg = Config::new(copy.path());
    cfg.databases = vec![Db::Scratch, role];
    cfg.migrations.register(role, agent_history::schema_steps(role));
    let directory = cfg.paths.get(role).parent().unwrap();
    fs::create_dir_all(directory).unwrap();
    for file in files_of(root, 1) {
        fs::copy(&file, directory.join(file.file_name().unwrap())).unwrap();
    }
    let key = encrypted.then(|| {
        let bytes =
            vault_crypto::read_envelope_file(&root.join("agent-history-key.envelope")).unwrap();
        let master = vault_crypto::Envelope::parse(&bytes).unwrap().unwrap(PASSWORD).unwrap();
        *master.derive(vault_layout::database_spec(role).key).expose_bytes()
    });
    cfg.keys[role as usize] = key;
    let store = Store::open(cfg).unwrap();
    // Charge each compressed span/continuation blob once across published owners.
    let (stored,versions)=store.read(role,|s| {
        let bytes=s.query_one("SELECT coalesce(sum(length(data)),0) FROM ah_reader_blob WHERE hash IN (
            SELECT p.hash FROM ah_reader_page p JOIN ah_reader_version v ON v.token=p.owner
            WHERE v.state='published' AND p.family IN (3000+v.renderer,2000+v.renderer))",(),|r|Ok(r.get::<i64>(0)?))?;
        let versions=s.query("SELECT revision,records,record_limit,decoded_limit FROM ah_reader_version WHERE state='published'",(),|r|
            Ok((r.get::<i64>(0)?,r.get::<i64>(1)? as u64,r.get::<i64>(2)? as usize,r.get::<i64>(3)? as u64)))?;
        Ok((bytes,versions))
    }).unwrap();
    let mut text = 0;
    let mut records = 0;
    let mut eligible_records = 0;
    if !versions.is_empty() {
        let archive = Archive::open(root, if encrypted { PASSWORD } else { b"" }).unwrap();
        for (id, count, limit, decoded) in versions {
            records += count;
            archive
                .scan_interpreted_revision(
                    id,
                    &agent_history::ParseContext { max_record_bytes: limit, ..Default::default() },
                    &agent_history::read_model::JobControl {
                        max_decoded_bytes: decoded,
                        ..Default::default()
                    },
                    &mut |r| {
                        let bytes = r
                            .parts
                            .iter()
                            .filter_map(|p| p.text.as_ref())
                            .map(String::len)
                            .sum::<usize>();
                        text += bytes;
                        eligible_records += usize::from(bytes != 0);
                        Ok(())
                    },
                )
                .unwrap();
        }
    }
    let mut spans = format!(
        "{stored} unique compressed span and continuation bytes, {:.3} per physical record ({records}), {:.3} per eligible record ({eligible_records}), {:.3} per eligible text byte ({text})",
        stored as f64 / records.max(1) as f64,
        stored as f64 / eligible_records.max(1) as f64,
        stored as f64 / text.max(1) as f64
    );
    store.write(role, Priority::Batch, |s| s.execute("DROP TABLE ah_events", ())).unwrap();
    let compact = copy.path().join("compacted.db");
    store
        .pause()
        .unwrap()
        .copy_database(role, compact.clone(), key, Default::default(), |_| {})
        .unwrap();
    if records > 0 {
        let words = markers
            .iter()
            .filter(|m| m.class.kept_out_of_read_model())
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>();
        let forbidden = finder(&words, false);
        let (facts,checkpoints)=store.read(role,move|s|{
            let bytes=|family:i64|s.query_one("SELECT coalesce(sum(length(data)),0) FROM ah_reader_blob WHERE hash IN
                (SELECT p.hash FROM ah_reader_page p JOIN ah_reader_version v ON v.token=p.owner WHERE v.state='published' AND p.family=?1+v.renderer)",[family],|r|Ok(r.get::<i64>(0)?));
            let mut page=Vec::new();
            let mut previous=None;
            s.for_each("SELECT p.owner,p.family,p.first_rank,b.data FROM ah_reader_page p JOIN ah_reader_version v ON v.token=p.owner JOIN ah_reader_blob b ON b.hash=p.hash WHERE p.family IN (4000+v.renderer,5000+v.renderer) ORDER BY p.owner,p.family,p.first_rank,p.part",(),|r|{
                let address=(r.get::<String>(0)?,r.get::<i64>(1)?,r.get::<i64>(2)?);
                if previous.as_ref()!=Some(&address){assert!(!forbidden.is_match(&page),"cold sentinel in fact pages");page.clear();previous=Some(address);}
                page.extend(zstd::stream::decode_all(r.get::<Vec<u8>>(3)?.as_slice()).unwrap());
                Ok(())
            })?;
            assert!(!forbidden.is_match(&page),"cold sentinel in last fact page");
            Ok((bytes(4000)?,bytes(5000)?))
        }).unwrap();
        store.write(role,Priority::Batch,|s|{
            s.execute("DELETE FROM ah_reader_blob WHERE hash IN (SELECT p.hash FROM ah_reader_page p JOIN ah_reader_version v ON v.token=p.owner WHERE p.family IN (4000+v.renderer,5000+v.renderer)) AND NOT EXISTS(SELECT 1 FROM ah_reader_page q JOIN ah_reader_version v ON v.token=q.owner WHERE q.hash=ah_reader_blob.hash AND q.family NOT IN (4000+v.renderer,5000+v.renderer))",())?;
            s.execute("DELETE FROM ah_reader_page WHERE EXISTS(SELECT 1 FROM ah_reader_version v WHERE v.token=owner AND family IN (4000+v.renderer,5000+v.renderer))",())
        }).unwrap();
        let stripped = copy.path().join("without-facts.db");
        store
            .pause()
            .unwrap()
            .copy_database(role, stripped.clone(), key, Default::default(), |_| {})
            .unwrap();
        let extra = tree(&compact).saturating_sub(tree(&stripped));
        let per = |bytes: u64| bytes as f64 / records as f64;
        spans.push_str(&format!(", record facts {facts} ({:.3} B/record), checkpoints {checkpoints} ({:.3} B/record), compacted family cost {extra} ({:.3} B/record)",per(facts as u64),per(checkpoints as u64),per(extra)));
        if codex {
            assert!(
                per(extra) * 80_110.0 <= 4.82 * 1_048_576.0,
                "Codex exceeds §8 remaining headroom: {spans}"
            );
        }
    }
    (tree(&compact), spans)
}

fn create(root: &Path, encrypted: bool) {
    let archive = if encrypted {
        Archive::create_with_params(
            root,
            PASSWORD,
            vault_crypto::KdfParams { memory_kib: 32, iterations: 1, lanes: 1 },
        )
        .unwrap()
    } else {
        Archive::create_unencrypted(root).unwrap()
    };
    archive.synchronize_search().unwrap();
}

/// One backup as the app runs it: open, back up, bring search up to date, close.
fn backup(root: &Path, encrypted: bool, roots: &[SourceRoot], conversations: usize) {
    let archive = Archive::open(root, if encrypted { PASSWORD } else { b"" }).unwrap();
    let report = archive.backup(roots, &Default::default()).unwrap();
    assert_eq!(report.status, "complete", "{:?}", report.issues);
    let counts = archive.chat_counts(&Default::default()).unwrap();
    assert_eq!(counts["savedRoots"], conversations, "every conversation was saved: {counts}");
    archive.synchronize_search().unwrap();
}

/// Growth of each role when a one-message session is backed up into a new archive.
fn fixed_cost(dir: &Path, encrypted: bool) -> [u64; 3] {
    let root = dir.join("fixed-archive");
    create(&root, encrypted);
    let before = sizes(&root);
    backup(&root, encrypted, &[tiny(dir)], 1);
    let after = sizes(&root);
    let grown = std::array::from_fn(|i| after[i] - before[i]);
    fs::remove_dir_all(&root).unwrap();
    grown
}

/// Fails, naming each class, when the corpus is not shaped like the measured transcripts.
/// A drifted corpus makes the budget measure the generator, not the archive.
fn check_shape(corpus: &Corpus) {
    let claude = measure(&corpus.claude.root, Harness::ClaudeCode);
    let codex = measure(&corpus.codex.root, Harness::Codex);
    println!("Claude Code corpus: {}", claude.table());
    println!("Codex corpus: {}", codex.table());
    let mut drift = claude.drift(&CLAUDE_SHARES, Some(SUBAGENT_SHARE), 1.0);
    drift.extend(codex.codex_drift().into_iter().map(|d| format!("Codex: {d}")));
    assert!(
        drift.is_empty(),
        "the generator drifted from the measured shape; fix the generator, not the budget:\n{}",
        drift.join("\n")
    );
    let unwritten = corpus.unwritten();
    assert!(unwritten.is_empty(), "the generator did not write these markers: {unwritten:?}");
}

/// Exercise the measured Codex shape even while the archive budgets are pending.
#[test]
fn codex_rollouts_match_the_measured_byte_and_record_distributions() {
    let dir = tempfile::tempdir().unwrap();
    let corpus =
        Corpus::write(dir.path(), SEED, Sizes { claude: 0, codex: BUDGET_SIZES.codex, other: 0 });
    let codex = measure(&corpus.codex.root, Harness::Codex);
    println!("{}", codex.table());
    let drift = codex.codex_drift();
    assert!(drift.is_empty(), "{}", drift.join("\n"));
}

struct Group {
    name: &'static str,
    roots: Vec<SourceRoot>,
    conversations: usize,
    budget: Option<[f64; 3]>,
    archive: PathBuf,
    before: [u64; 3],
    /// The whole archive folder, to show growth outside the three roles.
    before_all: u64,
    before_without_events: u64,
}

fn run_budget(encrypted: bool) {
    let dir = tempfile::tempdir().unwrap();
    let mut corpus = Corpus::write(&dir.path().join("sources"), SEED, BUDGET_SIZES);
    check_shape(&corpus);
    corpus.rewind();
    let fixed = fixed_cost(dir.path(), encrypted);

    let mut groups = vec![
        Group {
            name: "Claude Code",
            roots: vec![corpus.claude.clone()],
            conversations: corpus.claude_conversations,
            budget: Some(CLAUDE_BUDGET),
            archive: dir.path().join("claude-archive"),
            before: [0; 3],
            before_all: 0,
            before_without_events: 0,
        },
        Group {
            name: "Codex",
            roots: vec![corpus.codex.clone()],
            conversations: corpus.codex_conversations,
            budget: Some(CODEX_BUDGET),
            archive: dir.path().join("codex-archive"),
            before: [0; 3],
            before_all: 0,
            before_without_events: 0,
        },
        // No budget: printed so a change to them is seen.
        Group {
            name: "pi and DeepSeek",
            roots: vec![corpus.pi.clone(), corpus.deepseek.clone()],
            conversations: corpus.other_conversations,
            budget: None,
            archive: dir.path().join("other-archive"),
            before: [0; 3],
            before_all: 0,
            before_without_events: 0,
        },
    ];
    for group in &mut groups {
        create(&group.archive, encrypted);
        group.before = sizes(&group.archive);
        group.before_without_events = without_events(&group.archive, encrypted, &[], false).0;
        group.before_all = tree(&group.archive);
    }
    // The first backup, then one per round of appends: a transcript that grows across
    // the 4 MiB slice boundary, and DeepSeek frames appended to a zstd file.
    let mut backups = 0;
    loop {
        for group in &groups {
            backup(&group.archive, encrypted, &group.roots, group.conversations);
        }
        backups += 1;
        if !corpus.grow() {
            break;
        }
    }

    let mut too_small = Vec::new();
    let mut over = Vec::new();
    for group in &groups {
        let after = sizes(&group.archive);
        let source: u64 = group.roots.iter().map(|r| tree(&r.root)).sum();
        let mut line = format!(
            "{} ({}, {backups} backups): {source} source bytes on disk",
            group.name,
            if encrypted { "encrypted" } else { "unencrypted" }
        );
        for id in 0..3 {
            let grown = after[id] - group.before[id];
            let ratio = grown as f64 / source as f64;
            line.push_str(&format!(
                "; {} {grown} bytes = {ratio:.3} per source byte (fixed cost {})",
                ROLES[id], fixed[id]
            ));
            if id < 2 {
                for file in files_of(&group.archive, id) {
                    let name = file.file_name().unwrap().to_string_lossy().into_owned();
                    line.push_str(&format!(", {name} {}", tree(&file)));
                    if !encrypted && name.ends_with(".db") {
                        if let Some(free) = free_bytes(&file) {
                            line.push_str(&format!(" ({free} in free pages)"));
                        }
                    }
                }
            }
            if id == 1 {
                let (compacted, spans) = without_events(
                    &group.archive,
                    encrypted,
                    &corpus.markers,
                    group.name == "Codex",
                );
                let remainder = compacted - group.before_without_events;
                line.push_str(&format!(", {spans}"));
                line.push_str(&format!(
                    ", {remainder} bytes of compacted growth without ah_events and its indexes"
                ));
            }
            let Some(budget) = group.budget else { continue };
            line.push_str(&format!(", budget {:.2}", budget[id]));
            if fixed[id] as f64 > FIXED_SHARE * budget[id] * source as f64 {
                too_small.push(format!(
                    "{} {}: a one-message backup adds {} bytes, over {:.0} % of the budget on {source} source bytes",
                    group.name,
                    ROLES[id],
                    fixed[id],
                    FIXED_SHARE * 100.0
                ));
            }
            if ratio > budget[id] {
                over.push(format!(
                    "{} {}: {ratio:.3} bytes per source byte, over the budget of {:.2} ({grown} of {source})",
                    group.name, ROLES[id], budget[id]
                ));
            }
        }
        let roles: u64 = (0..3).map(|id| after[id] - group.before[id]).sum();
        let outside = tree(&group.archive) as i64 - group.before_all as i64 - roles as i64;
        line.push_str(&format!("; {outside} bytes elsewhere in the archive folder"));
        println!("{line}");
    }
    assert!(
        too_small.is_empty(),
        "the corpus is too small to measure the budget:\n{}",
        too_small.join("\n")
    );
    assert!(over.is_empty(), "over the size budget:\n{}", over.join("\n"));
}

#[test]
#[ignore = "WORK-AH-ARCHIVE-SIZE: red until the read model's content copies are removed"]
fn claude_and_codex_shaped_archives_stay_within_the_size_budget() {
    run_budget(false);
}

#[test]
#[ignore = "WORK-AH-ARCHIVE-SIZE: red until the read model's content copies are removed"]
fn encrypted_archives_stay_within_the_size_budget() {
    run_budget(true);
}

/// Where each marker was found: marker text to the places that hold it.
type Found = BTreeMap<String, BTreeSet<String>>;

fn note(found: &mut Found, finder: &regex::bytes::Regex, bytes: &[u8], place: &str) {
    for hit in finder.find_iter(bytes) {
        let word = String::from_utf8_lossy(hit.as_bytes()).to_lowercase();
        found.entry(word).or_default().insert(place.to_owned());
    }
}

/// Every TEXT and BLOB value of every table of the read model, zstd pages decoded.
fn scan_read_model(root: &Path, words: &[&str], copy: &Path) -> (Found, Vec<String>) {
    // A copy, so SQLite may write the shared-memory file a WAL database needs.
    fs::create_dir_all(copy).unwrap();
    for file in files_of(root, 1) {
        fs::copy(&file, copy.join(file.file_name().unwrap())).unwrap();
    }
    let db = copy.join(path(root, role(1)).file_name().unwrap());
    let c = rusqlite::Connection::open(&db).unwrap();
    let finder = finder(words, false);
    let mut found = Found::new();
    let (mut values, mut pages) = (0u64, 0u64);
    let mut unreadable = Vec::new();
    let tables: Vec<String> = c
        .prepare(
            "SELECT name FROM sqlite_schema WHERE type='table' AND sql NOT LIKE 'CREATE VIRTUAL%'",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    for table in tables {
        let mut statement = c.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let columns: Vec<String> = statement.column_names().into_iter().map(String::from).collect();
        let mut rows = statement.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for (i, column) in columns.iter().enumerate() {
                let place = format!("{table}.{column}");
                match row.get_ref(i).unwrap() {
                    rusqlite::types::ValueRef::Text(bytes) => {
                        values += 1;
                        note(&mut found, &finder, bytes, &place)
                    }
                    rusqlite::types::ValueRef::Blob(bytes) => {
                        values += 1;
                        note(&mut found, &finder, bytes, &place);
                        if bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
                            pages += 1;
                            match zstd::stream::decode_all(bytes) {
                                Ok(plain) => note(&mut found, &finder, &plain, &place),
                                Err(error) => unreadable.push(format!("{place}: {error}")),
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    println!("read model: {values} text and blob values, {pages} of them zstd pages");
    (found, unreadable)
}

/// Every term of every text and string field in every segment of the search index.
fn scan_index(root: &Path, markers: &[Marker]) -> Found {
    let index = tantivy::Index::open_in_dir(path(root, role(2))).unwrap();
    let reader =
        index.reader_builder().reload_policy(tantivy::ReloadPolicy::Manual).try_into().unwrap();
    let searcher = reader.searcher();
    let schema = index.schema();
    let words: Vec<&str> = markers.iter().map(|m| m.text.as_str()).collect();
    let finder = finder(&words, true);
    let mut found = Found::new();
    for (field, entry) in schema.fields() {
        if !matches!(entry.field_type(), tantivy::schema::FieldType::Str(_)) {
            continue;
        }
        for segment in searcher.segment_readers() {
            let inverted = segment.inverted_index(field).unwrap();
            let mut terms = inverted.terms().stream().unwrap();
            while terms.advance() {
                note(&mut found, &finder, terms.key(), &format!("field {}", entry.name()));
            }
        }
    }
    found
}

#[test]
#[ignore = "WORK-AH-ARCHIVE-SIZE: red until the read model's content copies are removed"]
fn only_what_was_said_reaches_the_read_model_and_the_index() {
    let dir = tempfile::tempdir().unwrap();
    let mut corpus = Corpus::write(&dir.path().join("sources"), SEED, SENTINEL_SIZES);
    let unwritten = corpus.unwritten();
    assert!(unwritten.is_empty(), "the generator did not write these markers: {unwritten:?}");
    corpus.rewind();
    let root = dir.path().join("archive");
    create(&root, false);
    let roots =
        [corpus.claude.clone(), corpus.codex.clone(), corpus.pi.clone(), corpus.deepseek.clone()];
    let conversations =
        corpus.claude_conversations + corpus.codex_conversations + corpus.other_conversations;
    loop {
        backup(&root, false, &roots, conversations);
        if !corpus.grow() {
            break;
        }
    }

    let mut words: Vec<&str> = corpus.markers.iter().map(|m| m.text.as_str()).collect();
    words.push(PROJECT);
    let (stored, unreadable) = scan_read_model(&root, &words, &dir.path().join("read-model-copy"));
    // The read model keeps project data (trade-off §3, decision 2); a scan that does not
    // find a project folder is not reading it.
    assert!(stored.contains_key(PROJECT), "the scan did not find {PROJECT} in the read model");
    let indexed = scan_index(&root, &corpus.markers);
    let mut failures: Vec<String> = unreadable
        .into_iter()
        .map(|u| format!("a zstd page did not decode, so the scan is incomplete: {u}"))
        .collect();
    for marker in &corpus.markers {
        let key = marker.text.to_lowercase();
        let what = format!(
            "{:?} {} ({:?}) \"{}\"",
            marker.harness, marker.place, marker.class, marker.text
        );
        let in_store = stored.get(&key);
        let in_index = indexed.get(&key);
        if marker.class.searchable() {
            // Search must find what was said. Whether the read model keeps this text or
            // reads it from evidence is the implementation's choice, so it is only printed.
            match in_index {
                Some(indexed) => println!("{what}: read model {in_store:?}, index {indexed:?}"),
                None => failures.push(format!("{what} is not in the search index")),
            }
        } else {
            match in_store {
                Some(places) if marker.class.kept_out_of_read_model() => {
                    failures.push(format!("{what} is in the read model: {places:?}"))
                }
                Some(places) => println!("{what}: metadata the read model may keep, in {places:?}"),
                None => {}
            }
            if let Some(places) = in_index {
                failures.push(format!("{what} is in the search index: {places:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} problems:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn records_search_reads_only_authored_spans_in_each_harness() {
    use agent_history::search::ScreenQuery;
    use real_shape::Class;
    let dir = tempfile::tempdir().unwrap();
    let corpus = Corpus::write(dir.path(), SEED, SENTINEL_SIZES);
    assert!(corpus.unwritten().is_empty());
    let archive = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    archive
        .backup(&[corpus.claude, corpus.codex, corpus.pi, corpus.deepseek], &Default::default())
        .unwrap();
    for marker in corpus.markers {
        let role = match marker.class {
            Class::ShellCommand if marker.place == "bashExecution.command" => "user",
            Class::Person => "user",
            Class::Thinking => "thinking",
            _ => "agent",
        };
        let mut q = ScreenQuery::all(marker.text.clone());
        if marker.class.searchable() {
            q.roles = serde_json::from_value(serde_json::json!([role])).unwrap();
        }
        let mut body_hit = false;
        let mut hits = 0;
        archive
            .stream_conversations(None, &q, &Default::default(), |kind, frame| {
                if kind == "groups" {
                    for card in frame["items"].as_array().unwrap() {
                        assert_eq!(card["harness"], marker.harness.as_str());
                        body_hit |=
                            card["snippets"].as_array().unwrap().iter().any(|p| p["role"] == role);
                    }
                }
                if kind == "finished" {
                    hits = frame["hits"].as_u64().unwrap();
                    assert_eq!(
                        frame["conversations"],
                        u64::from(marker.class.searchable()),
                        "{}",
                        marker.place
                    );
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(body_hit, marker.class.searchable(), "{}", marker.place);
        if marker.class == Class::ShellCommand {
            q.roles = if role == "user" {
                vec![agent_history::search::Role::Agent, agent_history::search::Role::Thinking]
            } else {
                vec![agent_history::search::Role::User, agent_history::search::Role::Thinking]
            };
            archive
                .stream_conversations(None, &q, &Default::default(), |kind, frame| {
                    if kind == "finished" {
                        assert_eq!(frame["hits"], 0, "{}", marker.place);
                    }
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(
            hits > 0,
            marker.class.searchable(),
            "{:?} {:?} {}",
            marker.harness,
            marker.class,
            marker.place
        );
    }
}
