//! Responsibilities: prove what the browsing semantic index promises when a build ends before it
//! is complete (`docs/architecture/semantic-index-control.md`, How a build runs): a stop the
//! person asks for keeps what the embedding service answered, and searches use it; a build that
//! is killed, like an app that quits or a computer that crashes, sends none of the texts the
//! service answered again; the count on screen moves as the service answers.
//! Not responsible for: a build killed at each write of the index (`super`'s kill tests), which
//! pages an update reads (`super`), the queue that starts and stops builds.
//!
//! Written down before these tests, the ways a build that ends early could go wrong:
//! 1. A pause, a cancel or a service that stops answering loses what the service answered since
//!    the last piece: the next build sends it again, and searches never use it meanwhile.
//! 2. A pause while the service holds a request is not seen until the service answers, which a
//!    service that hangs never does.
//! 3. A build killed sends again the texts the service answered: they were kept only in memory.
//!    So does a first build killed before it published anything, if the build that goes on is
//!    not the same build.
//! 4. Answers kept for one build are used by another: a rebuild that is to make every vector
//!    again, another model, another archive.
//! 5. A kept answer cut short or damaged by a crash gives a url row a wrong vector, or fails
//!    every build after it.
//! 6. Kept answers stay on disk once a published piece holds them, or once the rebuild they were
//!    kept for is discarded.
//! 7. The count stands still until a whole chunk of pages is read, minutes with a slow service;
//!    or it counts a page whose url rows are not all listed yet, so a build that goes on after a
//!    stop skips that page.
//! 8. A stop publishes a piece read while the archive was replaced, or after another worker took
//!    the job. (Read in the code: neither has a test of its own here.)
use super::*;
use crate::ai::seeded_engine::Seeded;
use crate::ai::{
    AiRunCancelled, AiRunControl, EmbeddingDescriptor, EmbeddingProvider, EmbeddingRole,
    IndexBuildLedger,
};
use crate::{IndexBuildPhase, IndexBuildProgress};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DIM: usize = 16;
/// Pages of the test archive, one url row and one text each: one chunk, five batches.
const ARCHIVE_PAGES: usize = 300;
/// What the held build prints before the service holds its request, and the parent reads.
const ANSWERED: &str = "answered before the hold: ";

/// An embedding service for these tests: the seeded vectors, the texts it answered, and from
/// its `hold`-th request on (counting from 0) no answer at all, like a service that hangs.
#[derive(Clone)]
struct Service {
    answered: Arc<Mutex<Vec<String>>>,
    started: Arc<AtomicUsize>,
    served: Arc<AtomicUsize>,
    in_process: bool,
    hold: Option<usize>,
    /// How long each answer takes.
    pace: Duration,
}
impl Service {
    fn new(in_process: bool) -> Self {
        Self {
            answered: Arc::default(),
            started: Arc::default(),
            served: Arc::default(),
            in_process,
            hold: None,
            pace: Duration::ZERO,
        }
    }
    fn answered(&self) -> Vec<String> {
        self.answered.lock().unwrap().clone()
    }
    fn seeded(&self) -> Seeded {
        Seeded { provider: UPDATED.into(), model: MODEL.into(), dim: DIM, in_process: true }
    }
}
impl EmbeddingProvider for Service {
    async fn embed(&self, texts: &[String], role: EmbeddingRole) -> anyhow::Result<Vec<Vec<f32>>> {
        let n = self.started.fetch_add(1, Ordering::SeqCst);
        if self.hold.is_some_and(|hold| n >= hold) {
            let answered = serde_json::to_string(&self.answered()).unwrap();
            println!("{ANSWERED}{answered}");
            std::future::pending::<()>().await;
        }
        tokio::time::sleep(self.pace).await;
        let vectors = self.seeded().embed(texts, role).await?;
        self.answered.lock().unwrap().extend(texts.iter().cloned());
        self.served.fetch_add(1, Ordering::SeqCst);
        Ok(vectors)
    }
    fn model_id(&self) -> &str {
        MODEL
    }
    fn in_process(&self) -> bool {
        self.in_process
    }
    fn descriptor(&self) -> EmbeddingDescriptor {
        self.seeded().descriptor()
    }
}

/// Asks the build to stop once `stop` says so, as the person pressing Pause or Cancel does.
struct StopWhen(Box<dyn Fn() -> bool + Send + Sync>);
impl AiRunControl for StopWhen {
    fn checkpoint(&self, detail: &str) -> anyhow::Result<()> {
        if (self.0)() {
            return Err(AiRunCancelled::new(detail).into());
        }
        Ok(())
    }
}

/// Every progress the build told its job.
#[derive(Default)]
struct Told(Mutex<Vec<IndexBuildProgress>>);
impl IndexBuildLedger for Told {
    fn record(&self, progress: IndexBuildProgress, _saved: bool) -> anyhow::Result<()> {
        self.0.lock().unwrap().push(progress);
        Ok(())
    }
}

/// An archive of `ARCHIVE_PAGES` pages, each with its own text.
fn archive(root: &Path) -> Vault {
    let vault = create_vault(root, false);
    let mut chrome = Chrome::new();
    for n in 1..=ARCHIVE_PAGES {
        chrome.visit(&site(n), &title(n), T0 + n as i64 * 60_000);
    }
    chrome.back_up(&vault);
    vault
}

/// The build the queue runs, with `service` making the vectors.
fn build_with(
    vault: &Vault,
    service: &Service,
    request: AiIndexRequest,
    control: Option<Arc<dyn AiRunControl>>,
    ledger: Option<Arc<dyn IndexBuildLedger>>,
) -> anyhow::Result<crate::AiIndexReport> {
    runtime().block_on(crate::ai::indexing::build_ai_index_on(
        vault,
        &provider(UPDATED),
        service.clone(),
        &request,
        control,
        ledger,
    ))
}

/// The index equals one a build from nothing makes with the same service.
fn assert_like_a_build_from_nothing(vault: &Vault, step: &str) {
    clear(vault, FRESH, MODEL).unwrap();
    runtime()
        .block_on(crate::ai::indexing::build_ai_index_on(
            vault,
            &provider(FRESH),
            Service::new(true),
            &AiIndexRequest::default(),
            None,
            None,
        ))
        .unwrap();
    let updated = served(vault, UPDATED);
    assert!(updated.complete, "{step}: the index is not complete");
    assert_eq!(updated.rows.len(), ARCHIVE_PAGES, "{step}");
    assert_eq!(
        updated,
        served(vault, FRESH),
        "{step}: the index differs from a build from nothing"
    );
}

/// The files beside the index's manifests: neither a manifest nor a piece's directory.
fn loose_files(vault: &Vault) -> Vec<String> {
    let dir = files(vault, UPDATED, MODEL).path().to_path_buf();
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries
        .map(|e| e.unwrap())
        .filter(|e| e.file_type().unwrap().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name != CURRENT && name != BUILDING)
        .collect();
    names.sort();
    names
}

fn sent_again(before: &[String], now: &[String]) -> Vec<String> {
    let before: BTreeSet<&String> = before.iter().collect();
    now.iter().filter(|text| before.contains(text)).cloned().collect()
}

/// Failure mode 1, for a service and for an engine in this process.
#[test]
fn a_build_the_person_stops_keeps_what_the_service_answered() {
    for in_process in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let vault = archive(root.path());
        let service = Service::new(in_process);
        let served = service.served.clone();
        let stop: Arc<dyn AiRunControl> =
            Arc::new(StopWhen(Box::new(move || served.load(Ordering::SeqCst) >= 2)));
        let error =
            build_with(&vault, &service, AiIndexRequest::default(), Some(stop), None).unwrap_err();
        assert!(error.downcast_ref::<AiRunCancelled>().is_some(), "{error:#}");
        let before = service.answered();
        assert_eq!(before.len(), 2 * BATCH, "in process: {in_process}");

        // Searches use what the service answered: its pages are published.
        let stopped = current(&vault, UPDATED, MODEL).unwrap().expect("the stop published");
        assert_eq!(stopped.pages, 2 * BATCH as u64, "in process: {in_process}");
        assert!(!stopped.complete);
        assert_eq!(loose_files(&vault), Vec::<String>::new(), "in process: {in_process}");

        // The build that goes on sends none of it again.
        let rest = Service::new(in_process);
        build_with(&vault, &rest, AiIndexRequest::default(), None, None).unwrap();
        assert_eq!(sent_again(&before, &rest.answered()), Vec::<String>::new());
        assert_eq!(rest.answered().len(), ARCHIVE_PAGES - 2 * BATCH);
        assert_like_a_build_from_nothing(&vault, &format!("stopped, in process: {in_process}"));
        vault.close().unwrap();
    }
}

/// Failure mode 2.
#[test]
fn a_pause_while_the_service_holds_a_request_stops_the_build() {
    let root = tempfile::tempdir().unwrap();
    let vault = archive(root.path());
    let service = Service { hold: Some(1), ..Service::new(false) };
    let started = service.started.clone();
    let stop: Arc<dyn AiRunControl> =
        Arc::new(StopWhen(Box::new(move || started.load(Ordering::SeqCst) >= 2)));
    let provider = provider(UPDATED);
    let request = AiIndexRequest::default();
    let build = crate::ai::indexing::build_ai_index_on(
        &vault,
        &provider,
        service.clone(),
        &request,
        Some(stop),
        None,
    );
    let ended =
        runtime().block_on(async { tokio::time::timeout(Duration::from_secs(20), build).await });
    let error =
        ended.expect("the build saw the pause while the service held a request").unwrap_err();
    assert!(error.downcast_ref::<AiRunCancelled>().is_some(), "{error:#}");
    let stopped = current(&vault, UPDATED, MODEL).unwrap().expect("the stop published");
    assert_eq!(stopped.pages, BATCH as u64, "the first batch's pages are kept");
    vault.close().unwrap();
}

/// Failure mode 7.
#[test]
fn the_count_moves_as_the_service_answers() {
    let root = tempfile::tempdir().unwrap();
    let vault = archive(root.path());
    let service = Service { pace: Duration::from_millis(300), ..Service::new(false) };
    let told = Arc::new(Told::default());
    build_with(&vault, &service, AiIndexRequest::default(), None, Some(told.clone())).unwrap();
    let counts: Vec<u64> = told
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|p| p.phase == IndexBuildPhase::Pages)
        .map(|p| p.done)
        .collect();
    assert!(counts.windows(2).all(|w| w[0] <= w[1]), "the count went back: {counts:?}");
    for batches in 1..ARCHIVE_PAGES / BATCH {
        let pages = (batches * BATCH) as u64;
        assert!(counts.contains(&pages), "no count of {pages} pages: {counts:?}");
    }
    vault.close().unwrap();
}

/// Runs a build of the archive at `root` in a child process with a service that answers two
/// requests and holds the third, kills the child there, and returns what the service answered.
fn killed_while_held(root: &Path, rebuild: bool) -> Vec<String> {
    use std::io::{BufRead, BufReader};
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "ai::page_vectors::tests::stops::held_child", "--ignored", "--nocapture"])
        .env("PATHKEEP_HELD_ROOT", root)
        .stdout(std::process::Stdio::piped());
    if rebuild {
        command.env("PATHKEEP_HELD_REBUILD", "1");
    }
    let mut child = command.spawn().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            if let Some(answered) = line.unwrap().strip_prefix(ANSWERED) {
                let _ = send.send(Some(answered.to_owned()));
            }
        }
        let _ = send.send(None);
    });
    let answered = receive.recv_timeout(Duration::from_secs(120)).unwrap();
    let _ = child.kill();
    let status = child.wait().unwrap();
    reader.join().unwrap();
    let answered = answered.unwrap_or_else(|| panic!("the child build ended first: {status}"));
    serde_json::from_str(&answered).unwrap()
}

/// Failure modes 3, 5 and 6, for a first build that publishes nothing before the kill.
#[test]
fn a_build_killed_while_the_service_works_sends_nothing_it_answered_again() {
    for damaged in [false, true] {
        let root = tempfile::tempdir().unwrap();
        archive(root.path()).close().unwrap();
        let before = killed_while_held(root.path(), false);
        assert_eq!(before.len(), 2 * BATCH);
        let vault = open_vault(root.path(), false);
        let kept = loose_files(&vault);
        assert!(!kept.is_empty(), "what the service answered is kept beside the index");
        if damaged {
            // A crash cut the newest file short.
            let path = files(&vault, UPDATED, MODEL).path().join(kept.last().unwrap());
            let bytes = std::fs::read(&path).unwrap();
            std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
        }
        let service = Service::new(false);
        build_with(&vault, &service, AiIndexRequest::default(), None, None).unwrap();
        let again = sent_again(&before, &service.answered());
        let expected = if damaged { BATCH } else { 0 };
        assert_eq!(again.len(), expected, "damaged: {damaged}");
        assert_eq!(loose_files(&vault), Vec::<String>::new(), "kept answers stay once published");
        assert_like_a_build_from_nothing(&vault, &format!("killed, damaged: {damaged}"));
        vault.close().unwrap();
    }
}

/// Failure modes 4 and 6: a rebuild killed while the service works keeps its answers for
/// itself; discarded, it leaves none, and the index it would have replaced stays as it was.
#[test]
fn the_answers_a_killed_rebuild_kept_go_with_it() {
    let root = tempfile::tempdir().unwrap();
    let vault = archive(root.path());
    build_with(&vault, &Service::new(false), AiIndexRequest::default(), None, None).unwrap();
    let served_before = served(&vault, UPDATED);
    vault.close().unwrap();

    let before = killed_while_held(root.path(), true);
    assert_eq!(before.len(), 2 * BATCH, "the rebuild sends texts the index has");
    let vault = open_vault(root.path(), false);
    assert!(!loose_files(&vault).is_empty(), "the rebuild's answers are kept");
    assert_eq!(served(&vault, UPDATED), served_before, "searches read the index as it was");
    assert!(discard_rebuild(&vault, UPDATED, MODEL).unwrap(), "there was a rebuild");
    assert_eq!(loose_files(&vault), Vec::<String>::new());
    assert_eq!(served(&vault, UPDATED), served_before);

    // An update after it has nothing to read and sends nothing.
    let service = Service::new(false);
    build_with(&vault, &service, AiIndexRequest::default(), None, None).unwrap();
    assert_eq!(service.answered(), Vec::<String>::new());
    vault.close().unwrap();
}

#[test]
#[ignore = "child process of the tests that kill a build while the service holds a request"]
fn held_child() {
    let root = PathBuf::from(std::env::var("PATHKEEP_HELD_ROOT").unwrap());
    let rebuild = std::env::var("PATHKEEP_HELD_REBUILD").is_ok();
    let vault = open_vault(&root, false);
    let service = Service { hold: Some(2), ..Service::new(false) };
    let request = AiIndexRequest { full_rebuild: rebuild, ..Default::default() };
    let _ = build_with(&vault, &service, request, None, None);
    panic!("the build ended before the service held its request");
}
