//! Responsibilities: prove what moving a model's v0.5 index of visits into its first index of
//! pages promises (`docs/architecture/semantic-index-incremental-tradeoff.md` §5, §8): a text
//! v0.5 embedded is not sent again, each url row gets the vector v0.5 kept for its content, and
//! v0.5's index is removed once the index of pages is complete.
//! Not responsible for: the index of pages itself (`super`), how the request for the move meets
//! other jobs (`ai_queue::index_control_tests`).
//!
//! Written down before these tests, the ways the move could go wrong:
//! 1. A url row gets the vector of another content, or none where v0.5 had one.
//! 2. A url row whose title changed since v0.5 keeps v0.5's vector.
//! 3. A file of another model or text format, or one that does not parse, is copied from, or
//!    fails the build.
//! 4. A record cut short at the end, or a key written twice, gives a wrong vector or fails the
//!    build.
//! 5. v0.5's index is still on disk once the index of pages is complete; or it is removed
//!    before, so a first build that stops cannot copy the rest when it goes on.
//! 6. A rebuild the user asked for copies instead of making every vector again.
//! 7. Settings promises to move an index whose vectors cannot be copied, and that its texts are
//!    not sent again; or opening the archive, or a backup, starts a build that sends every page
//!    of it to the service, which only the person may start. Or one that can be copied is not
//!    moved.
use super::*;
use crate::ai::seeded_engine::{Seeded, build_seeded, vector};
use sha2::{Digest, Sha256};

const DIM: usize = 16;

/// The vector the test service gives `text`.
fn seeded(text: &str) -> Vec<f32> {
    let digest = Sha256::digest(text.as_bytes());
    vector(u64::from_le_bytes(digest[..8].try_into().unwrap()), DIM)
}

/// Every url row with a text, by page: its id, the text sent for it, and the key v0.5 gave its
/// content.
fn rows(vault: &Vault) -> Vec<(i64, String, u64)> {
    let pages = vault
        .read(Db::Archive, |s| {
            Ok(s.query("SELECT id FROM pages ORDER BY id", (), |r| Ok(r.get::<i64>(0)?))?)
        })
        .unwrap();
    let prompt = PromptProfile::for_model(MODEL);
    texts::read(vault, &prompt, &embedded_text_tag(MODEL), &pages, true)
        .unwrap()
        .into_iter()
        .filter_map(|row| Some((row.url, row.text?.body, row.content_key?)))
        .collect()
}

/// A v0.5 vector file: the magic, `header`, the records, then `tail` (a record cut short).
/// `raw` takes the place of all of it.
struct V05 {
    header: serde_json::Value,
    records: Vec<(u64, Vec<f32>)>,
    tail: Vec<u8>,
    raw: Option<Vec<u8>>,
}
impl V05 {
    fn of(id: &str) -> Self {
        Self {
            header: serde_json::json!({
                "providerId": id,
                "modelId": MODEL,
                "dim": DIM,
                "fingerprintHash": "fingerprint",
                "embeddedText": embedded_text_tag(MODEL),
                "storeId": "store",
            }),
            records: Vec::new(),
            tail: Vec::new(),
            raw: None,
        }
    }
    /// A vector for every row, the one the service would make.
    fn all(id: &str, rows: &[(i64, String, u64)]) -> Self {
        let mut v05 = Self::of(id);
        v05.records = rows.iter().map(|(_, text, key)| (*key, seeded(text))).collect();
        v05
    }
    /// Writes it where v0.5 kept the generation it served, with the ledger row naming that
    /// generation. Returns v0.5's directory of the model's index.
    fn write(&self, vault: &Vault, id: &str) -> PathBuf {
        let table = crate::ai_sidecar::provider_table_name(id, MODEL);
        let dir = vault.paths().vectors_dir.join(&table);
        let lineage = dir.join("l1");
        std::fs::create_dir_all(lineage.join("g3")).unwrap();
        let bytes = self.raw.clone().unwrap_or_else(|| {
            let mut bytes = b"PKVEC\0\x01\0".to_vec();
            let header = serde_json::to_vec(&self.header).unwrap();
            bytes.extend((header.len() as u32).to_le_bytes());
            bytes.extend(header);
            for (key, values) in &self.records {
                bytes.extend(key.to_le_bytes());
                values.iter().for_each(|x| bytes.extend(x.to_le_bytes()));
            }
            bytes.extend(&self.tail);
            bytes
        });
        std::fs::write(lineage.join(format!("{table}.pkvec")), bytes).unwrap();
        let (id, pointer) = (id.to_owned(), format!("{table}/l1/g3"));
        vault
            .write(Db::Intelligence, Priority::Interactive, move |s| {
                s.execute(
                    "INSERT INTO ai_index_ledger(provider_id,model,sidecar_table,index_version,state,build_finished_at)
                     VALUES(?1,?2,?3,?4,'ready','2026-12-01T00:00:00Z')",
                    vault_store::params![id, MODEL, pointer, crate::ai::PER_VISIT_LEDGER_VERSION],
                )?;
                Ok(())
            })
            .unwrap();
        dir
    }
}

fn build(vault: &Vault, id: &str, rebuild: bool) -> crate::AiIndexReport {
    runtime().block_on(build_seeded(vault, &provider(id), DIM, rebuild)).unwrap()
}
/// A build that stops once the service made `limit` vectors.
fn build_until(vault: &Vault, id: &str, limit: u32) -> crate::AiIndexReport {
    let engine = Seeded { provider: id.into(), model: MODEL.into(), dim: DIM, in_process: false };
    let request = AiIndexRequest { limit: Some(limit), ..Default::default() };
    runtime()
        .block_on(crate::ai::indexing::build_ai_index_on(
            vault,
            &provider(id),
            engine,
            &request,
            None,
            None,
        ))
        .unwrap()
}

/// An archive of `n` pages, one url row each.
fn archive(root: &Path, n: usize) -> (Vault, Chrome) {
    let vault = create_vault(root, false);
    let mut chrome = Chrome::new();
    for i in 0..n {
        chrome.visit(&site(i), &title(i), T0 + i as i64 * 1_000);
    }
    chrome.back_up(&vault);
    (vault, chrome)
}

#[test]
fn the_first_build_copies_what_v05_kept_and_sends_only_the_rest() {
    let root = tempfile::tempdir().unwrap();
    let (vault, _) = archive(root.path(), 40);
    let rows = rows(&vault);
    // v0.5 kept nothing for the first row, another row's vector for the second (so a copy
    // shows), the third's twice (the later one is its own), and ends with a record cut short.
    let mut v05 = V05::of("moved");
    v05.records.push((rows[1].2, seeded(&rows[5].1)));
    v05.records.push((rows[2].2, vec![0.25; DIM]));
    v05.records.extend(rows[2..].iter().map(|(_, text, key)| (*key, seeded(text))));
    v05.tail = vec![1, 2, 3, 4, 5];
    let dir = v05.write(&vault, "moved");

    let report = build(&vault, "moved", false);
    assert_eq!(report.made, 1, "only the first row's text is sent");
    let moved = served(&vault, "moved");
    build(&vault, "fresh", false);
    let fresh = served(&vault, "fresh");
    assert_eq!((moved.pages, moved.urls, moved.complete), (fresh.pages, fresh.urls, true));
    assert_eq!(moved.rows.len(), rows.len());
    for (url, (key, values)) in &moved.rows {
        assert_eq!(key, &fresh.rows[url].0, "row {url} reads its own text");
        let expected =
            if *url == rows[1].0 { &fresh.rows[&rows[5].0].1 } else { &fresh.rows[url].1 };
        assert_eq!(values, expected, "row {url} has the vector v0.5 kept for its content");
    }
    assert!(!dir.exists(), "v0.5's index is removed once the index of pages is complete");
}

#[test]
fn a_title_changed_since_v05_is_sent_again() {
    let root = tempfile::tempdir().unwrap();
    let (vault, mut chrome) = archive(root.path(), 3);
    V05::all("moved", &rows(&vault)).write(&vault, "moved");
    chrome.visit(&site(1), "a title the page has had since", T0 + DAY);
    chrome.back_up(&vault);
    assert_eq!(build(&vault, "moved", false).made, 1, "the retitled row is sent");
    build(&vault, "fresh", false);
    assert_eq!(served(&vault, "moved"), served(&vault, "fresh"));
}

/// The v0.5 files no vector can be copied from, each by what is wrong with it.
const UNCOPYABLE: [(&str, fn(&mut V05)); 6] = [
    ("another-model", |v| v.header["modelId"] = "another model".into()),
    ("another-format", |v| v.header["embeddedText"] = "1/plain".into()),
    ("no-format", |v| v.header["embeddedText"] = serde_json::Value::Null),
    ("another-dimension", |v| v.header["dim"] = 0.into()),
    ("not-json", |v| v.raw = Some(b"PKVEC\0\x01\0\x08\0\0\0not json".to_vec())),
    ("another-magic", |v| v.raw = Some(b"PKVEC\0\x02\0\0\0\0\0".to_vec())),
];

/// The vault with `id`'s model chosen, semantic search on and its index updated after backups.
fn choosing(vault: &Vault, id: &str) -> Vault {
    let mut config = vault.config().clone();
    config.ai.enabled = true;
    config.ai.semantic_index_enabled = true;
    config.ai.auto_index_after_backup = true;
    config.ai.embedding_provider_id = Some(id.into());
    config.ai.embedding_providers = vec![provider(id).config];
    vault.with_config(config)
}

#[test]
fn only_an_index_that_can_be_copied_is_promised_to_move_and_moves_by_itself() {
    let root = tempfile::tempdir().unwrap();
    let (vault, _) = archive(root.path(), 3);
    let rows = rows(&vault);
    let queued = |vault: &Vault| crate::ai_queue_status(vault).unwrap().index_queued;
    let ask = |vault: &Vault, automatic: bool| {
        crate::ai_queue::request_index_job(vault, &AiIndexRequest::default(), automatic).unwrap()
    };
    let check = |id: &str, moves: bool| {
        let vault = choosing(&vault, id);
        let state = crate::semantic_index::load_state(&vault).unwrap();
        assert!(!state.chosen_complete, "{id}");
        assert_eq!(state.older_to_move, moves, "{id}: what Settings promises");
        let polled = crate::ai_queue_status(&vault).unwrap().semantic_index;
        assert_eq!(polled.older_to_move, moves, "{id}: what Settings promises as it polls");
        let before = queued(&vault);
        crate::ai_queue::resume_index_work(&vault).unwrap();
        assert_eq!(queued(&vault) - before, u32::from(moves), "{id}: opening the archive");
        if !moves {
            assert!(ask(&vault, true).is_none(), "{id}: a backup");
        }
        let job = ask(&vault, false).expect("the person can build it");
        crate::ai_queue::cancel_ai_job(&vault, job.id).unwrap();
    };

    V05::all("current", &rows).write(&vault, "current");
    check("current", true);
    for (id, edit) in UNCOPYABLE {
        let mut v05 = V05::all(id, &rows);
        edit(&mut v05);
        v05.write(&vault, id);
        check(id, false);
    }
    let dir = V05::all("gone", &rows).write(&vault, "gone");
    std::fs::remove_dir_all(dir).unwrap();
    check("gone", false);
    // A folder where the file was: reading it fails, and every search reads this state.
    let dir = V05::all("unreadable", &rows).write(&vault, "unreadable");
    let file = dir.join("l1").join(format!("{}.pkvec", dir.file_name().unwrap().display()));
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    check("unreadable", false);
}

#[test]
fn a_file_of_another_model_or_format_or_that_does_not_parse_is_not_copied_from() {
    let root = tempfile::tempdir().unwrap();
    let (vault, _) = archive(root.path(), 3);
    let rows = rows(&vault);
    for (id, edit) in UNCOPYABLE {
        let mut v05 = V05::all(id, &rows);
        edit(&mut v05);
        let dir = v05.write(&vault, id);
        let report = build(&vault, id, false);
        assert_eq!(report.made, rows.len() as u64, "{id}: every text is sent");
        assert!(!dir.exists(), "{id}: removed once the index of pages is complete");
    }
}

#[test]
fn a_first_build_that_stops_keeps_v05_and_copies_the_rest_when_it_goes_on() {
    let root = tempfile::tempdir().unwrap();
    // Two passes of pages, so the build stops after the first.
    let (vault, _) = archive(root.path(), PAGES + 40);
    let rows = rows(&vault);
    let mut v05 = V05::all("moved", &rows);
    v05.records.remove(0);
    let dir = v05.write(&vault, "moved");

    let stopped = build_until(&vault, "moved", 1);
    assert_eq!(stopped.made, 1);
    assert!(!served(&vault, "moved").complete, "it stopped after the first pass");
    assert!(dir.exists(), "v0.5's index stays until the index of pages is complete");
    assert_eq!(build(&vault, "moved", false).made, 0, "the rest is copied");
    assert!(!dir.exists());
    build(&vault, "fresh", false);
    assert_eq!(served(&vault, "moved"), served(&vault, "fresh"));
}

#[test]
fn a_rebuild_makes_every_vector_again() {
    let root = tempfile::tempdir().unwrap();
    let (vault, _) = archive(root.path(), 3);
    let rows = rows(&vault);
    let dir = V05::all("moved", &rows).write(&vault, "moved");
    assert_eq!(build(&vault, "moved", true).made, rows.len() as u64);
    assert!(!dir.exists());
}

/// Build admission used to retain both folders just because both have the chosen stem.
#[test]
fn cleanup_keeps_only_visit_indexes_the_new_build_can_copy() {
    let root = tempfile::tempdir().unwrap();
    let (vault, _) = archive(root.path(), 3);
    for (id, copyable) in [("can-move", true), ("too-old", false)] {
        let vault = choosing(&vault, id);
        let mut old = V05::all(id, &rows(&vault));
        if !copyable {
            old.header["embeddedText"] = "1/plain".into();
        }
        let folder = old.write(&vault, id);
        let pages = files(&vault, id, MODEL);
        std::fs::create_dir_all(pages.path()).unwrap();
        crate::forget_unconfigured_indexes(&vault, &[(id.into(), MODEL.into())], None).unwrap();
        assert!(pages.path().is_dir());
        assert_eq!(folder.exists(), copyable, "{id} before the first batch");
        if copyable {
            assert_eq!(build(&vault, id, false).made, 0);
        } else {
            assert!(
                crate::ai_queue::request_index_job(&vault, &Default::default(), true)
                    .unwrap()
                    .is_none()
            );
        }
    }
}

/// The worker can reach this write after deletion requested a stop, because the first
/// cancellation checkpoint follows the ledger write.
fn record_start(vault: &Vault, id: &str) {
    use crate::ai::native_ledger::{begin_ai_run, record_index_ledger_start};
    let run = begin_ai_run(vault, "ai_index", "manual", serde_json::json!({})).unwrap();
    record_index_ledger_start(
        vault,
        &provider(id),
        run,
        &crate::utils::now_rfc3339(),
        &Default::default(),
    )
    .unwrap();
}

#[test]
fn cleanup_checks_the_visit_header_after_the_ledger_has_converted() {
    let root = tempfile::tempdir().unwrap();
    let (vault, _) = archive(root.path(), 3);
    for (id, copyable) in [("reusable", true), ("incompatible", false)] {
        let vault = choosing(&vault, id);
        let mut old = V05::all(id, &rows(&vault));
        if !copyable {
            old.header["embeddedText"] = "1/plain".into();
        }
        let dir = old.write(&vault, id);
        record_start(&vault, id);
        let pages = files(&vault, id, MODEL);
        std::fs::create_dir_all(pages.path()).unwrap();
        crate::forget_unconfigured_indexes(&vault, &[(id.into(), MODEL.into())], None).unwrap();
        assert!(pages.path().is_dir());
        assert_eq!(dir.exists(), copyable, "{id} after conversion");
        if copyable {
            assert_eq!(build(&vault, id, false).made, 0);
        }
    }
}

#[test]
fn deleting_partial_pages_keeps_the_visit_pointer_for_a_manual_build() {
    let root = tempfile::tempdir().unwrap();
    let (vault, _) = archive(root.path(), PAGES + 5);
    let vault = choosing(&vault, "moving");
    let mut old = V05::all("moving", &rows(&vault));
    old.records.remove(0);
    let visits = old.write(&vault, "moving");
    build_until(&vault, "moving", 1);
    assert!(!served(&vault, "moving").complete);
    let selected = review_indexes(&vault)
        .unwrap()
        .into_iter()
        .filter(|i| i.kind == removal::IndexKind::Pages)
        .collect();
    delete_indexes(&vault, selected, &crate::ai::SemanticWorkGate::new()).unwrap();
    assert!(!files(&vault, "moving", MODEL).path().exists());
    assert!(visits.is_dir());
    assert_eq!(crate::ai_queue::resume_index_work(&vault).unwrap(), 0);
    assert_eq!(build(&vault, "moving", false).made, 1, "only the missing vector is requested");
}

/// Delay the claimed writer's first ledger write until the deletion has requested its stop.
/// Run the backup's automatic request before the writer releases the execution permit.
fn delete_pages_during_claim(vault: &Vault, id: &str) -> Option<crate::AiQueueJob> {
    use crate::ai_queue;
    let gate = crate::ai::SemanticWorkGate::new();
    let permit = gate.enter();
    let first = ai_queue::request_index_job(vault, &Default::default(), false).unwrap().unwrap();
    assert_eq!(ai_queue::claim_next_ai_job(vault, 300).unwrap().unwrap().id, first.id);
    let selected = review_indexes(vault)
        .unwrap()
        .into_iter()
        .filter(|i| i.kind == removal::IndexKind::Pages)
        .collect();
    std::thread::scope(|scope| {
        let deletion = scope.spawn(|| delete_indexes(vault, selected, &gate));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !ai_queue::ai_job_stop_requested(vault, first.id).unwrap() {
            assert!(!deletion.is_finished() && std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        record_start(vault, id);
        ai_queue::mark_running_ai_job_cancelled(vault, first.id, None).unwrap();
        let job = ai_queue::request_index_job(vault, &Default::default(), true).unwrap();
        drop(permit);
        deletion.join().unwrap().unwrap();
        job
    })
}

#[test]
fn deletion_cancels_the_automatic_update_queued_by_a_late_ready_row() {
    let root = tempfile::tempdir().unwrap();
    let (vault, mut chrome) = archive(root.path(), 3);
    let vault = choosing(&vault, "current");
    build(&vault, "current", false);
    // A backup has added a page, so its delayed request has work when readiness returns.
    chrome.visit(&site(4), &title(4), T0 + DAY);
    chrome.back_up(&vault);
    let late = delete_pages_during_claim(&vault, "current").unwrap();
    assert_eq!(crate::ai_queue::load_ai_job(&vault, late.id).unwrap().state, "cancelled");
    assert!(crate::semantic_index::load_state(&vault).unwrap().build.is_none());
    assert_eq!(
        vault
            .read(Db::Intelligence, |s| Ok(s.query_one(
                "SELECT COUNT(*) FROM ai_index_ledger",
                (),
                |r| Ok(r.get::<i64>(0)?)
            )?))
            .unwrap(),
        0
    );
    assert!(!files(&vault, "current", MODEL).path().exists());
}

#[test]
fn a_late_ledger_write_cannot_take_the_retained_visit_pointer() {
    let root = tempfile::tempdir().unwrap();
    let (vault, _) = archive(root.path(), 3);
    let vault = choosing(&vault, "moving");
    V05::all("moving", &rows(&vault)).write(&vault, "moving");
    std::fs::create_dir_all(files(&vault, "moving", MODEL).path()).unwrap();
    assert!(delete_pages_during_claim(&vault, "moving").is_none());
    assert_eq!(build(&vault, "moving", false).made, 0);
}
