//! Responsibilities: prove what the browsing semantic index promises
//! (`docs/architecture/semantic-index-incremental-tradeoff.md` §6–7): an index kept up to date
//! by updates is the index a build from nothing makes of the same archive, every write that
//! changes a url row's text numbers its page after the position an update read, and a build
//! killed at any write ends as one never killed.
//! Not responsible for: the embedding engines (the test engine is the real static engine over a
//! small byte-level vocabulary), ranking search results, the queue that starts builds.
//!
//! Written down before these tests, the ways the index could go wrong:
//! 1. A write changes a url row's text without numbering its page, so no update reads it: a
//!    backup adding a row, a visit or a title; a Takeout import, its undo and its restore; a
//!    browser visit hiding a Takeout copy of it; page content fetched. A restored archive must
//!    change the feed's origin instead, so every page is read.
//! 2. An update keeps a stale vector: a title changed, content came, a row's last visible
//!    visit was undone, a page changed several times between two updates.
//! 3. An update drops a vector a url row still reads: two rows share a text and one changes; a
//!    text seen before comes back (undo, then restore).
//! 4. A merge, of some pieces or of all, points an entry at another vector, or loses an entry
//!    saying a row has none.
//! 5. Counts (pages, url rows) differ from a build from nothing.
//! 6. An update with nothing to do reads or writes the index anyway, or a visit to a page
//!    whose text is unchanged costs a vector.
//! 7. A build killed while it writes a piece, replaces a manifest or merges leaves an index
//!    that serves wrong vectors, or that the next build does not finish.
//! 8. An encrypted archive's index files hold what they hold in the clear.
use super::*;
use crate::ai::embedding_prompt::{PromptProfile, embedded_text_tag};
use crate::{AiIndexRequest, AiProviderConfig, AiProviderPurpose, AiProviderRuntime, Vault};
use browser_history_fixtures::{
    ChromiumHistoryFixture, ChromiumUrlRow, ChromiumVisitRow, TakeoutBrowserHistoryFixture,
    TakeoutBrowserRecord,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use vault_store::{Db, Priority};

/// Moving a model's v0.5 index into its first index of pages.
#[path = "stops_tests.rs"]
mod stops;
#[path = "visits_tests.rs"]
mod visits;

const MODEL: &str = crate::DEFAULT_STATIC_MODEL_REPO;
/// Kept up to date by updates.
const UPDATED: &str = "updated";
/// Built from nothing after every step.
const FRESH: &str = "fresh";
const PASSWORD: &str = "index test password";
/// The first visit's time; every other is after it.
const T0: i64 = 1_800_000_000_000;
const DAY: i64 = 86_400_000;

fn provider(id: &str) -> AiProviderRuntime {
    AiProviderRuntime {
        config: AiProviderConfig {
            id: id.into(),
            name: id.into(),
            enabled: true,
            purpose: AiProviderPurpose::Embedding,
            default_model: MODEL.into(),
            base_url: Some(crate::ai::STATIC_INAPP_BASE_URL.into()),
            ..Default::default()
        },
        api_key: None,
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

/// Runs the build the queue runs, for one provider.
fn index_build(vault: &Vault, id: &str, request: AiIndexRequest) -> crate::AiIndexReport {
    runtime().block_on(crate::build_ai_index(vault, &provider(id), &request)).unwrap()
}

fn archive_config(encrypted: bool) -> crate::AppConfig {
    crate::AppConfig {
        initialized: true,
        git_enabled: false,
        archive_mode: if encrypted {
            crate::ArchiveMode::Encrypted
        } else {
            crate::ArchiveMode::Plaintext
        },
        ..Default::default()
    }
}

/// A real archive under `root`, with its key envelope when encrypted.
fn create_vault(root: &Path, encrypted: bool) -> Vault {
    let paths = crate::project_paths_with_root(root);
    crate::config::ensure_paths(&paths).unwrap();
    let config = archive_config(encrypted);
    crate::save_config(&crate::ControlGate::acquire(&paths), &config).unwrap();
    open_vault(root, encrypted)
}
fn open_vault(root: &Path, encrypted: bool) -> Vault {
    let paths = crate::project_paths_with_root(root);
    let config = crate::load_config(&paths).unwrap();
    if encrypted {
        Vault::open_password(paths, config, PASSWORD, None).unwrap().0
    } else {
        Vault::open(paths, config, None).unwrap()
    }
}

/// One Chrome profile whose History file grows the way Chrome's does: url rows keep their ids,
/// a visit updates its row's title and last visit, visit ids only grow.
struct Chrome {
    dir: tempfile::TempDir,
    urls: BTreeMap<String, ChromiumUrlRow>,
    visits: Vec<ChromiumVisitRow>,
}
impl Chrome {
    fn new() -> Self {
        Self { dir: tempfile::tempdir().unwrap(), urls: BTreeMap::new(), visits: Vec::new() }
    }
    fn visit(&mut self, url: &str, title: &str, at: i64) {
        let next = self.urls.len() as i64 + 1;
        let row = self.urls.entry(url.to_owned()).or_insert_with(|| ChromiumUrlRow {
            id: next,
            url: url.to_owned(),
            title: None,
            visit_count: 0,
            typed_count: 0,
            last_visit_unix_ms: at,
            hidden: false,
        });
        row.title = Some(title.to_owned());
        row.visit_count += 1;
        row.last_visit_unix_ms = row.last_visit_unix_ms.max(at);
        let url_id = row.id;
        self.visits.push(ChromiumVisitRow {
            id: self.visits.len() as i64 + 1,
            url_id,
            visit_time_unix_ms: at,
            from_visit: None,
            transition: Some(1),
            visit_duration_micros: None,
            is_known_to_sync: false,
            visited_link_id: None,
            external_referrer_url: None,
            app_id: None,
        });
    }
    fn back_up(&self, vault: &Vault) {
        let history = self.dir.path().join("History");
        let _ = std::fs::remove_file(&history);
        let mut fixture = ChromiumHistoryFixture::new();
        for url in self.urls.values() {
            fixture = fixture.add_url(url.clone());
        }
        for visit in &self.visits {
            fixture = fixture.add_visit(visit.clone());
        }
        fixture.write(&history).unwrap();
        let profile = crate::models::BrowserProfile {
            profile_id: "chrome:index-test".into(),
            profile_name: "index-test".into(),
            browser_family: "chromium".into(),
            browser_name: "Chrome".into(),
            profile_path: self.dir.path().display().to_string(),
            history_path: Some(history.display().to_string()),
            history_exists: true,
            history_readable: true,
            history_file_name: "History".into(),
            user_name: None,
            favicons_path: None,
            access_issue: None,
            browser_version: None,
            history_bytes: 0,
            favicons_bytes: 0,
            supporting_bytes: 0,
            retention_boundary: Default::default(),
        };
        crate::archive::run_backup_profiles(
            vault,
            None,
            &CancelToken::new(),
            vec![profile],
            |_| {},
        )
        .unwrap();
    }
}

/// Imports a Takeout export of `records` (url, title, time) and returns its import batch.
fn import_takeout(vault: &Vault, records: &[(&str, &str, i64)]) -> i64 {
    let source = tempfile::tempdir().unwrap();
    let mut history = TakeoutBrowserHistoryFixture::new();
    for &(url, title, at) in records {
        history = history.add_record(TakeoutBrowserRecord {
            url: url.into(),
            title: Some(title.into()),
            visit_time_unix_ms: at,
            page_transition: Some("LINK".into()),
            client_id: None,
            favicon_url: None,
            ptoken: None,
        });
    }
    history.write(&source.path().join("Chrome/BrowserHistory.json")).unwrap();
    crate::import_takeout(
        vault,
        &crate::TakeoutRequest { source_path: source.path().display().to_string(), dry_run: false },
    )
    .unwrap();
    vault
        .read(Db::Archive, |s| {
            Ok(s.query_one("SELECT MAX(id) FROM import_batches", (), |r| Ok(r.get::<i64>(0)?))?)
        })
        .unwrap()
}

/// Content fetched for a page, as the readable-content plugin stores it.
fn fetch_content(vault: &Vault, url: &str, title: &str, text: &str) {
    let canonical = crate::pages::canonical_key(url);
    let enrichment = crate::enrichment::EnrichmentResult {
        status: "success".into(),
        final_url: Some(url.into()),
        language: Some("en".into()),
        readable_title: Some(title.into()),
        readable_text: Some(text.into()),
        snippets: Vec::new(),
        extraction: serde_json::json!({ "strategy": "test" }),
        enrichment_summary: crate::enrichment::build_enrichment_summary(Some(text)),
        extractor_version: Some(1),
    };
    let paths = vault.paths().clone();
    vault
        .write(Db::Intelligence, Priority::Batch, move |s| {
            crate::enrichment::store_enrichment(
                &paths,
                s,
                &canonical,
                crate::models::READABLE_CONTENT_PLUGIN_ID,
                &enrichment,
            )
        })
        .unwrap();
}

/// The key of every url row's text as the archive has it now; `None` for a row the index does
/// not count.
fn texts(vault: &Vault) -> BTreeMap<i64, Option<[u8; 32]>> {
    let pages = vault
        .read(Db::Archive, |s| {
            Ok(s.query("SELECT id FROM pages ORDER BY id", (), |r| Ok(r.get::<i64>(0)?))?)
        })
        .unwrap();
    let prompt = PromptProfile::for_model(MODEL);
    let format = embedded_text_tag(MODEL);
    texts::read(vault, &prompt, &format, &pages, false)
        .unwrap()
        .into_iter()
        .map(|row| (row.url, row.text.map(|text| text.key)))
        .collect()
}
fn page_of_rows(vault: &Vault) -> BTreeMap<i64, i64> {
    vault
        .read(Db::Archive, |s| {
            Ok(s.query("SELECT id,page_id FROM urls", (), |r| {
                Ok((r.get::<i64>(0)?, r.get::<i64>(1)?))
            })?)
        })
        .unwrap()
        .into_iter()
        .collect()
}

/// A published index as searches read it: its counts, and the key and values of the vector
/// each url row reads. Vector numbers are left out: two builds number them differently.
#[derive(Debug, PartialEq)]
struct Served {
    pages: u64,
    urls: u64,
    complete: bool,
    rows: BTreeMap<i64, ([u8; 32], Vec<u32>)>,
}
fn served(vault: &Vault, id: &str) -> Served {
    let generation = current(vault, id, MODEL).unwrap().expect("an index is published");
    let urls: Vec<i64> = page_of_rows(vault).into_keys().collect();
    let mut rows = BTreeMap::new();
    if let Some(serving) = Serving::open(vault, id, MODEL, &CancelToken::new()).unwrap().serving() {
        for url in urls {
            if let Some(n) = serving.url_vector(url) {
                let key = serving.vector_keys(&[n]).unwrap()[0];
                let values = serving.vectors(&[n]).unwrap().remove(0);
                rows.insert(url, (key, values.into_iter().map(f32::to_bits).collect()));
            }
        }
    }
    Served { pages: generation.pages, urls: generation.urls, complete: generation.complete, rows }
}
fn pieces(vault: &Vault, id: &str) -> usize {
    stored(&files(vault, id, MODEL), CURRENT).unwrap().map_or(0, |m| m.pieces.len())
}

/// The updated index equals one built from nothing of the same archive, and both read the
/// archive's texts now.
fn assert_up_to_date(vault: &Vault, step: &str) {
    clear(vault, FRESH, MODEL).unwrap();
    index_build(vault, FRESH, AiIndexRequest::default());
    let updated = served(vault, UPDATED);
    let fresh = served(vault, FRESH);
    let texts = texts(vault);
    let keys: BTreeMap<i64, [u8; 32]> =
        texts.iter().filter_map(|(url, key)| key.map(|key| (*url, key))).collect();
    let pages: BTreeSet<i64> = {
        let page_of = page_of_rows(vault);
        keys.keys().map(|url| page_of[url]).collect()
    };
    assert_eq!(
        updated.rows.iter().map(|(url, (key, _))| (*url, *key)).collect::<BTreeMap<_, _>>(),
        keys,
        "{step}: a url row reads the vector of another text than the archive has"
    );
    assert_eq!((updated.pages, updated.urls), (pages.len() as u64, keys.len() as u64), "{step}");
    assert!(updated.complete, "{step}");
    assert_eq!(updated, fresh, "{step}: the updated index differs from one built from nothing");
}

/// Where both feeds stand, and the text of every url row: what an update would start from.
struct Before {
    heads: feeds::Positions,
    texts: BTreeMap<i64, Option<[u8; 32]>>,
}
fn before(vault: &Vault) -> Before {
    Before { heads: feeds::heads(vault).unwrap(), texts: texts(vault) }
}
/// Every url row whose text changed since `before` is on a page the feeds name after it, or
/// a feed is in another database, so an update reads every page.
fn assert_numbered(vault: &Vault, before: &Before, step: &str) {
    let after = texts(vault);
    let Some((_, changed)) = feeds::changed(vault, &before.heads).unwrap() else { return };
    let changed: BTreeSet<i64> = changed.into_iter().collect();
    let page_of = page_of_rows(vault);
    for (url, now) in &after {
        let was = before.texts.get(url).copied().flatten();
        if was != *now {
            assert!(
                changed.contains(&page_of[url]),
                "{step}: url row {url} changed its text, and no feed names page {} after the \
                 position an update read",
                page_of[url]
            );
        }
    }
    for (url, was) in &before.texts {
        assert!(after.contains_key(url) || was.is_none(), "{step}: url row {url} went away");
    }
}

fn site(n: usize) -> String {
    format!("https://site{n}.example/page")
}
fn title(n: usize) -> String {
    format!("alpha word{} beta word{}", n % 97, (n * 7) % 89)
}

/// Every step of a life of an archive, each followed by an update: the index equals one built
/// from nothing, and every change was numbered.
fn life_of_an_archive(encrypted: bool) {
    let root = tempfile::tempdir().unwrap();
    let vault = create_vault(root.path(), encrypted);
    let mut chrome = Chrome::new();
    let mut at = T0;
    let mut tick = || {
        at += 60_000;
        at
    };
    let merged_all = std::cell::Cell::new(false);
    let merged_some = std::cell::Cell::new(false);
    let step = |vault: &Vault, name: &str, write: &mut dyn FnMut(&Vault)| {
        let before = before(vault);
        let pieces_before = pieces(vault, UPDATED);
        write(vault);
        assert_numbered(vault, &before, name);
        index_build(vault, UPDATED, AiIndexRequest::default());
        let pieces_after = pieces(vault, UPDATED);
        if pieces_after < pieces_before {
            if pieces_after == 1 {
                merged_all.set(true);
            } else {
                merged_some.set(true);
            }
        }
        assert_up_to_date(vault, name);
    };

    // A first backup, and the first build of it.
    for n in 1..=150 {
        chrome.visit(&site(n), &title(n), tick());
        chrome.visit(&site(n), &title(n), tick());
    }
    chrome.back_up(&vault);
    index_build(&vault, UPDATED, AiIndexRequest::default());
    assert_up_to_date(&vault, "first build");

    // Nothing changed: no vector made, no file of the index written.
    let listing = |vault: &Vault| -> BTreeMap<PathBuf, (u64, std::time::SystemTime)> {
        let mut out = BTreeMap::new();
        let mut dirs = vec![files(vault, UPDATED, MODEL).path().to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let entry = entry.unwrap();
                let meta = entry.metadata().unwrap();
                if meta.is_dir() {
                    dirs.push(entry.path());
                } else {
                    out.insert(entry.path(), (meta.len(), meta.modified().unwrap()));
                }
            }
        }
        out
    };
    let untouched = listing(&vault);
    let report = index_build(&vault, UPDATED, AiIndexRequest::default());
    assert_eq!(report.made, 0, "an update with nothing to do made vectors");
    assert_eq!(listing(&vault), untouched, "an update with nothing to do wrote the index");

    // A Takeout export: one visit Chrome already has (hidden behind it), one of a page Chrome
    // has under the same title (the two rows share a text), one of a page only it has.
    let shared = 2;
    let takeout = |n: usize| (site(n), title(n));
    let (only, only_title) = ("https://only-takeout.example/".to_owned(), "gamma takeout only");
    let first_chrome_visit = chrome.visits[0].visit_time_unix_ms;
    let batch = {
        let (one, one_title) = takeout(1);
        let (two, two_title) = takeout(shared);
        let mut batch = 0;
        step(&vault, "takeout import", &mut |vault| {
            batch = import_takeout(
                vault,
                &[
                    (one.as_str(), one_title.as_str(), first_chrome_visit),
                    (two.as_str(), two_title.as_str(), T0 + 30 * DAY),
                    (only.as_str(), only_title, T0 + 31 * DAY),
                ],
            )
        });
        batch
    };

    // Chrome renames the shared page and a visit comes to a page whose text is unchanged: the
    // Takeout row keeps the old text and its vector.
    step(&vault, "title changed, page visited again", &mut |vault| {
        chrome.visit(&site(shared), "alpha renamed delta", tick());
        chrome.visit(&site(3), &title(3), tick());
        chrome.visit(&site(151), &title(151), tick());
        chrome.back_up(vault);
    });

    // Content fetched for a page with two url rows.
    step(&vault, "content fetched", &mut |vault| {
        fetch_content(vault, &site(1), "Readable one", "beta gamma readable text of one");
    });

    // The import undone, then restored: its texts come back.
    step(&vault, "import undone", &mut |vault| {
        crate::revert_import_batch(vault, batch).unwrap();
    });
    step(&vault, "import restored", &mut |vault| {
        crate::restore_import_batch(vault, batch).unwrap();
    });

    // One page changed again and again between two updates.
    step(&vault, "one page changed again and again", &mut |vault| {
        chrome.visit(&site(5), "first new title", tick());
        chrome.back_up(vault);
        fetch_content(vault, &site(5), "Readable five", "first content of five");
        chrome.visit(&site(5), "second new title", tick());
        chrome.back_up(vault);
        fetch_content(vault, &site(5), "Readable five again", "second content of five");
    });

    // Small updates, one after another: some pieces merge.
    for round in 0..12 {
        step(&vault, format!("small update {round}").as_str(), &mut |vault| {
            chrome.visit(&site(200 + round), &title(200 + round), tick());
            chrome.visit(&site(10 + round), &format!("renamed in round {round}"), tick());
            chrome.back_up(vault);
        });
    }
    // A large one: every piece merges.
    step(&vault, "large update", &mut |vault| {
        for n in 300..600 {
            chrome.visit(&site(n), &title(n), tick());
        }
        chrome.back_up(vault);
    });
    assert!(merged_some.get(), "no update merged some of the pieces");
    assert!(merged_all.get(), "no update merged every piece");

    // A restored safety copy: another archive, so every page is checked.
    let saved = vault.paths().raw_snapshots_dir.join("maintenance/index-test");
    crate::maintenance::snapshot(&vault, &saved).unwrap();
    step(&vault, "visits after the safety copy", &mut |vault| {
        chrome.visit(&site(700), &title(700), tick());
        chrome.visit(&site(4), "renamed after the copy", tick());
        chrome.back_up(vault);
    });
    let restored = crate::maintenance::restore_snapshot(
        &vault,
        &saved,
        encrypted.then_some(PASSWORD),
        Default::default(),
    )
    .unwrap();
    let vault = restored.vault;
    let before_restore_texts = texts(&vault);
    assert!(!before_restore_texts.is_empty());
    index_build(&vault, UPDATED, AiIndexRequest::default());
    assert_up_to_date(&vault, "safety copy restored");

    if encrypted {
        assert_sealed(&vault);
    }
    vault.close().unwrap();
}

/// No file of an encrypted archive's index holds, in the clear, what reading it gives.
fn assert_sealed(vault: &Vault) {
    let keyed = files(vault, UPDATED, MODEL);
    let manifest = keyed.read(None, CURRENT).unwrap();
    let raw = std::fs::read(keyed.path().join(CURRENT)).unwrap();
    assert!(!contains(&raw, b"publication"), "the manifest is in the clear");
    assert!(manifest.starts_with(b"{"), "the manifest reads back");
    let index = stored(&keyed, CURRENT).unwrap().unwrap();
    for piece in &index.pieces {
        for entry in std::fs::read_dir(keyed.path().join(&piece.name)).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            let plain = keyed.read(Some(&piece.name), &name).unwrap();
            let raw = std::fs::read(keyed.path().join(&piece.name).join(&name)).unwrap();
            if plain.len() >= 32 {
                assert!(!contains(&raw, &plain[..32]), "{}/{name} is in the clear", piece.name);
            }
        }
    }
}
fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

#[test]
fn updates_keep_the_index_a_build_from_nothing_makes() {
    life_of_an_archive(false);
}

#[test]
fn updates_keep_an_encrypted_archive_s_index_a_build_from_nothing_makes() {
    life_of_an_archive(true);
}

/// What a child process builds before it is killed.
#[derive(Clone, Copy, Debug)]
enum Killed {
    /// The first build of the archive.
    FirstBuild,
    /// An update that merges pieces.
    Update,
    /// A rebuild, which fills `building` and then takes `current`'s place.
    Rebuild,
}
impl Killed {
    fn name(self) -> &'static str {
        match self {
            Killed::FirstBuild => "first-build",
            Killed::Update => "update",
            Killed::Rebuild => "rebuild",
        }
    }
}

/// An archive and, for an update and a rebuild, an index of it with pieces to merge and
/// changes after it; closed, so a copy of the folder is the whole state.
fn killed_state(root: &Path, killed: Killed) {
    let vault = create_vault(root, false);
    let mut chrome = Chrome::new();
    let mut at = T0;
    for n in 1..=120 {
        at += 60_000;
        chrome.visit(&site(n), &title(n), at);
    }
    chrome.back_up(&vault);
    if !matches!(killed, Killed::FirstBuild) {
        index_build(&vault, UPDATED, AiIndexRequest::default());
        for round in 0..6 {
            at += 60_000;
            chrome.visit(&site(200 + round), &title(200 + round), at);
            chrome.back_up(&vault);
            index_build(&vault, UPDATED, AiIndexRequest::default());
        }
        for n in 300..520 {
            at += 60_000;
            chrome.visit(&site(n), &title(n), at);
        }
        at += 60_000;
        chrome.visit(&site(7), "renamed before the kill", at);
        chrome.back_up(&vault);
    }
    vault.close().unwrap();
}

/// Failure modes: a backup that brought nothing asks for an update, which reads and publishes
/// nothing yet runs, and records a run, after every backup; an index with something to read is
/// left behind: a page visited again or retitled, a page's readable text fetched, keyword
/// searches of a new Insights generation; a build the person asks for is refused because
/// nothing changed.
#[test]
fn an_update_after_a_backup_is_asked_for_only_when_there_is_something_to_read() {
    let root = tempfile::tempdir().unwrap();
    let vault = create_vault(root.path(), false);
    let mut chrome = Chrome::new();
    for i in 0..20 {
        chrome.visit(&site(i), &title(i), T0 + i as i64 * 1_000);
    }
    chrome.back_up(&vault);
    let mut config = vault.config().clone();
    config.ai.enabled = true;
    config.ai.semantic_index_enabled = true;
    config.ai.auto_index_after_backup = true;
    config.ai.embedding_provider_id = Some(UPDATED.into());
    config.ai.embedding_providers = vec![provider(UPDATED).config];
    let vault = vault.with_config(config);
    index_build(&vault, UPDATED, AiIndexRequest::default());
    // Whether an update after a backup is asked for; one asked for is cancelled again, so the
    // next question is not answered by the job already queued.
    let asked = |what: &str| {
        let job =
            crate::ai_queue::request_index_job(&vault, &AiIndexRequest::default(), true).unwrap();
        if let Some(job) = &job {
            crate::ai_queue::cancel_ai_job(&vault, job.id).unwrap();
        }
        eprintln!("{what}: {}", if job.is_some() { "asked for" } else { "not asked for" });
        job.is_some()
    };
    let mut at = T0 + DAY;

    assert!(!asked("nothing since the build"));
    chrome.back_up(&vault);
    assert!(!asked("a backup that brought nothing"));
    let asked_by_the_person =
        crate::ai_queue::request_index_job(&vault, &AiIndexRequest::default(), false).unwrap();
    let job = asked_by_the_person.expect("the person asks for one");
    crate::ai_queue::cancel_ai_job(&vault, job.id).unwrap();

    at += 60_000;
    chrome.visit(&site(3), &title(3), at);
    chrome.back_up(&vault);
    assert!(asked("a page visited again"));
    index_build(&vault, UPDATED, AiIndexRequest::default());
    assert!(!asked("read"));

    at += 60_000;
    chrome.visit(&site(4), "a title of its own now", at);
    chrome.back_up(&vault);
    assert!(asked("a page retitled"));
    index_build(&vault, UPDATED, AiIndexRequest::default());

    fetch_content(&vault, &site(5), "Readable five", "the readable text of page five");
    assert!(asked("a readable text fetched"));
    index_build(&vault, UPDATED, AiIndexRequest::default());
    assert!(!asked("read"));

    vault
        .write(Db::Intelligence, Priority::Batch, |s| {
            s.execute(
                "INSERT INTO intelligence_generations(profile_id,navigation,time_zone)
                 VALUES('chrome:index-test',1,'UTC')",
                (),
            )?;
            Ok(())
        })
        .unwrap();
    assert!(asked("a new Insights generation"));
    index_build(&vault, UPDATED, AiIndexRequest::default());
    assert!(!asked("read"));
}

/// Failure modes: after a restore puts another archive in place, the opening asks for nothing,
/// so semantic search says its index is being checked while nothing checks it until the next
/// backup; an opening asks for an update of an index already current with this archive; or one
/// asks while updates after backups are off.
#[test]
fn opening_a_restored_archive_asks_for_the_check_of_its_index() {
    let root = tempfile::tempdir().unwrap();
    let vault = create_vault(root.path(), false);
    let mut chrome = Chrome::new();
    for i in 0..20 {
        chrome.visit(&site(i), &title(i), T0 + i as i64 * 1_000);
    }
    chrome.back_up(&vault);
    let configured = |vault: &Vault, after_backups: bool| {
        let mut config = vault.config().clone();
        config.ai.enabled = true;
        config.ai.semantic_index_enabled = true;
        config.ai.auto_index_after_backup = after_backups;
        config.ai.embedding_provider_id = Some(UPDATED.into());
        config.ai.embedding_providers = vec![provider(UPDATED).config];
        vault.with_config(config)
    };
    let vault = configured(&vault, true);
    index_build(&vault, UPDATED, AiIndexRequest::default());
    assert_eq!(crate::ai_queue::resume_index_work(&vault).unwrap(), 0, "the index is current");

    let saved = vault.paths().raw_snapshots_dir.join("maintenance/opening-test");
    crate::maintenance::snapshot(&vault, &saved).unwrap();
    let restored =
        crate::maintenance::restore_snapshot(&vault, &saved, None, Default::default()).unwrap();
    let off = configured(&restored.vault, false);
    assert_eq!(crate::ai_queue::resume_index_work(&off).unwrap(), 0, "updates after backups off");
    let vault = configured(&restored.vault, true);
    assert_eq!(crate::ai_queue::resume_index_work(&vault).unwrap(), 1, "the opening asks");
    assert_eq!(crate::ai_queue::resume_index_work(&vault).unwrap(), 1, "and only once");
    assert_eq!(crate::ai_queue_status(&vault).unwrap().index_queued, 1);
    vault.close().unwrap();
}

/// Failure modes: an update after a backup reads every page of an index made from older page
/// text, sending every page to the service when no one asked for a rebuild; it marks the index
/// as made the current way, so the note that only a rebuild updates it goes away while its old
/// vectors stay; a page that changed is not taken in; Rebuild leaves the older index serving,
/// or its note.
#[test]
fn an_index_of_older_page_text_takes_changes_until_the_person_rebuilds_it() {
    let root = tempfile::tempdir().unwrap();
    let vault = create_vault(root.path(), false);
    let mut chrome = Chrome::new();
    for i in 0..12 {
        chrome.visit(&site(i), &title(i), T0 + i as i64 * 1_000);
    }
    chrome.back_up(&vault);
    index_build(&vault, UPDATED, AiIndexRequest::default());
    let index = files(&vault, UPDATED, MODEL);
    let mut older = stored(&index, CURRENT).unwrap().unwrap();
    older.generation.text_format = "older".into();
    index.write(None, CURRENT, &serde_json::to_vec(&older).unwrap()).unwrap();
    let staleness = || search_staleness(&vault, UPDATED, MODEL).unwrap();
    assert_eq!(staleness(), Some(crate::AiSemanticStaleness::TextFormat));

    chrome.visit("https://later.example/page", "A page of a later day", T0 + DAY);
    chrome.back_up(&vault);
    let update = index_build(&vault, UPDATED, AiIndexRequest::default());
    assert_eq!(update.made, 1, "the update read more than the new page");
    let updated = current(&vault, UPDATED, MODEL).unwrap().unwrap();
    assert_eq!(updated.text_format, "older", "an update changed the index's text format");
    assert_eq!(updated.pages, older.generation.pages + 1, "the new page was not taken in");
    assert_eq!(staleness(), Some(crate::AiSemanticStaleness::TextFormat));

    let rebuild = AiIndexRequest { full_rebuild: true, ..Default::default() };
    let rebuilt = index_build(&vault, UPDATED, rebuild);
    assert_eq!(rebuilt.made, updated.pages, "the rebuild did not read every page");
    let generation = current(&vault, UPDATED, MODEL).unwrap().unwrap();
    assert_eq!(generation.text_format, embedded_text_tag(MODEL));
    assert_eq!(staleness(), None);
}

/// Stops a build at its first check once `building` names a piece, as a person who pauses or
/// cancels a rebuild half way does. A rebuild writes `building` when it starts, before it
/// read a page.
struct StopOnceBuilding(SealedFiles);
impl crate::ai::AiRunControl for StopOnceBuilding {
    fn checkpoint(&self, _detail: &str) -> anyhow::Result<()> {
        let started = stored(&self.0, BUILDING)?.is_some_and(|m| !m.pieces.is_empty());
        anyhow::ensure!(!started, "stopped half way");
        Ok(())
    }
}

/// Starts a rebuild of `provider`'s index and stops it once `building` is on disk; returns
/// that manifest's path.
fn stop_a_rebuild(vault: &Vault, provider: &AiProviderRuntime, dim: usize) -> PathBuf {
    use crate::ai::seeded_engine::Seeded;
    let index = files(vault, &provider.config.id, MODEL);
    let building = index.path().join(BUILDING);
    let engine = Seeded {
        provider: provider.config.id.clone(),
        model: MODEL.into(),
        dim,
        in_process: false,
    };
    let rebuild = AiIndexRequest { full_rebuild: true, ..Default::default() };
    let stop: std::sync::Arc<dyn crate::ai::AiRunControl> =
        std::sync::Arc::new(StopOnceBuilding(index));
    let stopped = runtime().block_on(crate::ai::indexing::build_ai_index_on(
        vault,
        provider,
        engine,
        &rebuild,
        Some(stop),
        None,
    ));
    assert!(stopped.is_err() && building.exists(), "the rebuild stopped half way");
    building
}

/// The piece directories on disk, and those `current` names.
fn pieces_on_disk_and_named(index: &SealedFiles) -> (Vec<String>, Vec<String>) {
    let mut named: Vec<String> =
        stored(index, CURRENT).unwrap().unwrap().pieces.into_iter().map(|p| p.name).collect();
    named.sort();
    let mut on_disk = crate::ai::piece_files::directories(index.path()).unwrap();
    on_disk.sort();
    (on_disk, named)
}

/// Failure modes: a cancelled rebuild's manifest or pieces stay and hold their space; the
/// index it would have replaced changes; a check of every page after a restore, which the
/// next update has to finish, is removed as if it were a rebuild.
#[test]
fn a_cancelled_rebuild_is_discarded_and_the_index_it_would_have_replaced_stays() {
    const DIM: usize = 16;
    let root = tempfile::tempdir().unwrap();
    let vault = create_vault(root.path(), false);
    let mut chrome = Chrome::new();
    for i in 0..PAGES + 40 {
        chrome.visit(&site(i), &title(i), T0 + i as i64 * 1_000);
    }
    chrome.back_up(&vault);
    let provider = provider(UPDATED);
    runtime()
        .block_on(crate::ai::seeded_engine::build_seeded(&vault, &provider, DIM, false))
        .unwrap();
    let index = files(&vault, UPDATED, MODEL);
    let serving = manifest_bytes(&index, CURRENT).unwrap();
    let building = stop_a_rebuild(&vault, &provider, DIM);
    let (on_disk, named) = pieces_on_disk_and_named(&index);
    assert!(on_disk.len() > named.len(), "the stopped rebuild wrote no piece");

    assert!(discard_rebuild(&vault, UPDATED, MODEL).unwrap(), "the rebuild was not found");
    assert!(!building.exists(), "the rebuild's manifest stayed");
    assert_eq!(manifest_bytes(&index, CURRENT).unwrap(), serving, "the serving index changed");
    let (on_disk, named) = pieces_on_disk_and_named(&index);
    assert_eq!(on_disk, named, "the rebuild's pieces stayed");
    assert!(!discard_rebuild(&vault, UPDATED, MODEL).unwrap(), "a second discard found one");

    // A check of every page is the update's own work, not a rebuild.
    stop_a_rebuild(&vault, &provider, DIM);
    let mut check = stored(&index, BUILDING).unwrap().unwrap();
    check.fill.as_mut().unwrap().reuse = true;
    index.write(None, BUILDING, &serde_json::to_vec(&check).unwrap()).unwrap();
    assert!(!discard_rebuild(&vault, UPDATED, MODEL).unwrap(), "a check was discarded");
    assert!(building.exists(), "a check of every page was removed");
}

/// Failure modes: an update after a rebuild the person cancelled takes the rebuild up again
/// and sends the service every page it had not read; the cancelled rebuild's manifest or pieces
/// stay on disk; the index it would have replaced stops serving, or is replaced.
#[test]
fn an_update_does_not_take_up_a_rebuild_that_was_cancelled() {
    use crate::ai::seeded_engine::build_seeded;
    const DIM: usize = 16;
    let root = tempfile::tempdir().unwrap();
    let vault = create_vault(root.path(), false);
    let mut chrome = Chrome::new();
    for i in 0..PAGES + 40 {
        chrome.visit(&site(i), &title(i), T0 + i as i64 * 1_000);
    }
    chrome.back_up(&vault);
    let provider = provider(UPDATED);
    let built = |rebuild| runtime().block_on(build_seeded(&vault, &provider, DIM, rebuild));
    built(false).unwrap();
    let before = current(&vault, UPDATED, MODEL).unwrap().unwrap();
    let index = files(&vault, UPDATED, MODEL);
    let building = stop_a_rebuild(&vault, &provider, DIM);

    // Its job cancelled, the next backup's update reads what the backup brought, nothing else.
    chrome.visit("https://later.example/page", "A page of a later day", T0 + DAY);
    chrome.back_up(&vault);
    let update = built(false).unwrap();
    assert_eq!(update.made, 1, "the update took the cancelled rebuild up again");
    assert!(!building.exists(), "the cancelled rebuild's manifest stayed");
    let after = current(&vault, UPDATED, MODEL).unwrap().unwrap();
    assert_eq!(after.lineage, before.lineage, "the index the rebuild would have replaced went");
    assert_eq!(after.pages, before.pages + 1);
    let mut pieces: Vec<String> =
        stored(&index, CURRENT).unwrap().unwrap().pieces.into_iter().map(|p| p.name).collect();
    pieces.sort();
    let mut on_disk = crate::ai::piece_files::directories(index.path()).unwrap();
    on_disk.sort();
    assert_eq!(on_disk, pieces, "pieces of the cancelled rebuild stayed");
}

/// Failure modes: a rebuild the person cancels, or a reset ends, before it runs again keeps its
/// manifest and pieces on disk until some later update happens to sweep them; one that was
/// running loses its files before it has stopped, or keeps them once it stops cancelled; the
/// index it would have replaced changes.
#[test]
fn a_rebuild_ended_through_the_queue_leaves_no_files() {
    const DIM: usize = 16;
    let root = tempfile::tempdir().unwrap();
    let vault = create_vault(root.path(), false);
    let mut chrome = Chrome::new();
    for i in 0..PAGES + 40 {
        chrome.visit(&site(i), &title(i), T0 + i as i64 * 1_000);
    }
    chrome.back_up(&vault);
    let mut config = vault.config().clone();
    config.ai.enabled = true;
    config.ai.semantic_index_enabled = true;
    config.ai.embedding_provider_id = Some(UPDATED.into());
    config.ai.embedding_providers = vec![provider(UPDATED).config];
    let vault = vault.with_config(config);
    let provider = provider(UPDATED);
    runtime()
        .block_on(crate::ai::seeded_engine::build_seeded(&vault, &provider, DIM, false))
        .unwrap();
    let index = files(&vault, UPDATED, MODEL);
    let serving = manifest_bytes(&index, CURRENT).unwrap();
    let rebuild = AiIndexRequest { full_rebuild: true, ..Default::default() };
    let left_nothing = |what: &str, building: &Path| {
        assert!(!building.exists(), "{what}: the rebuild's manifest stayed");
        let (on_disk, named) = pieces_on_disk_and_named(&index);
        assert_eq!(on_disk, named, "{what}: the rebuild's pieces stayed");
        assert_eq!(manifest_bytes(&index, CURRENT).unwrap(), serving, "{what}: the index changed");
    };

    // Stopped half way and queued again, then cancelled.
    let job = crate::ai_queue::request_index_job(&vault, &rebuild, false).unwrap().unwrap();
    let building = stop_a_rebuild(&vault, &provider, DIM);
    crate::ai_queue::cancel_ai_job(&vault, job.id).unwrap();
    left_nothing("cancelled while queued", &building);

    // Ended by a reset.
    crate::ai_queue::request_index_job(&vault, &rebuild, false).unwrap().unwrap();
    let building = stop_a_rebuild(&vault, &provider, DIM);
    crate::ai_queue::clear_index_jobs(&vault).unwrap();
    left_nothing("ended by a reset", &building);

    // Cancelled while running: it keeps its files until it stops, then stops cancelled.
    let job = crate::ai_queue::request_index_job(&vault, &rebuild, false).unwrap().unwrap();
    let claimed = crate::ai_queue::claim_ai_job_by_id(&vault, job.id, 3_600).unwrap().unwrap();
    let building = stop_a_rebuild(&vault, &provider, DIM);
    crate::ai_queue::cancel_ai_job(&vault, claimed.id).unwrap();
    assert!(building.exists(), "a running rebuild lost its files before it stopped");
    crate::ai_queue::mark_running_ai_job_cancelled(&vault, claimed.id, None).unwrap();
    left_nothing("stopped cancelled", &building);
    vault.close().unwrap();
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// Runs the child build at `root`, stopped the `n`-th time it reaches `step`: whether it got
/// there, or finished without.
fn run_child(root: &Path, killed: Killed, step: &str, n: usize) -> bool {
    use std::io::{BufRead, BufReader};
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "ai::page_vectors::tests::killed_child", "--ignored", "--nocapture"])
        .env("PATHKEEP_KILLED_ROOT", root)
        .env("PATHKEEP_KILLED_BUILD", killed.name())
        .env("VAULT_CRYPTO_CRASH_AT", format!("atomic-replace/{step}:{n}"))
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let line = line.unwrap();
            if line.contains("crash-point") {
                let _ = send.send(true);
            } else if line.contains("killed child built") {
                let _ = send.send(false);
            }
        }
        let _ = send.send(false);
    });
    let reached = receive.recv_timeout(std::time::Duration::from_secs(120)).unwrap();
    // Stopped at the step, it waits there to be killed; a build that never got there is let
    // finish, since a kill as it exits would read as a build that failed.
    if reached {
        let _ = child.kill();
    }
    let status = child.wait().unwrap();
    reader.join().unwrap();
    assert!(reached || status.success(), "the child build failed: {status}");
    reached
}

#[test]
fn a_build_killed_at_any_write_ends_as_one_never_killed() {
    for killed in [Killed::FirstBuild, Killed::Update, Killed::Rebuild] {
        let pristine = tempfile::tempdir().unwrap();
        killed_state(pristine.path(), killed);
        for step in ["temp-written", "renamed"] {
            let mut n = 1;
            loop {
                let root = tempfile::tempdir().unwrap();
                copy_dir(pristine.path(), root.path());
                if !run_child(root.path(), killed, step, n) {
                    break;
                }
                let vault = open_vault(root.path(), false);
                index_build(&vault, UPDATED, AiIndexRequest::default());
                assert_up_to_date(&vault, &format!("{killed:?} killed at {step} {n}"));
                vault.close().unwrap();
                n += 1;
            }
            assert!(n > 2, "{killed:?}: the build reached {step} only {} times", n - 1);
        }
    }
}

#[test]
#[ignore = "child process of a_build_killed_at_any_write_ends_as_one_never_killed"]
fn killed_child() {
    let root = PathBuf::from(std::env::var("PATHKEEP_KILLED_ROOT").unwrap());
    let vault = open_vault(&root, false);
    let request = match std::env::var("PATHKEEP_KILLED_BUILD").unwrap().as_str() {
        "rebuild" => AiIndexRequest { full_rebuild: true, ..Default::default() },
        _ => AiIndexRequest::default(),
    };
    index_build(&vault, UPDATED, request);
    println!("killed child built");
}
