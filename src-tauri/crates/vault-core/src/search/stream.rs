//! Responsibilities: own streaming searches, continuations and cancellation until Vault close;
//! decide how long a paged search waits for its next page.
//! Not responsible for: transport encoding or collecting an archive-sized result list.
//! Failure modes: start blocks on SQL, page requests overlap, abandoned jobs retain readers,
//! cancel waits behind search, close leaves idle sessions alive, failed sinks leak jobs; a
//! paged search nobody pages on waits forever, holding its arrays and a search generation, or
//! a slow older screen search replaces a newer one.
//! Tests: the History E2E specs search through this streaming path; `paged_tests.rs`.
use super::{IndexerState, SearchRequest, SearchSession, SearchStep};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, mpsc},
    thread::JoinHandle,
    time::Duration,
};
use vault_store::CancelToken;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchStarted {
    pub session_id: String,
    pub indexer: IndexerState,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "camelCase")]
pub enum SearchEvent {
    Indexer(IndexerState),
    Step(Box<SearchStep>),
    Error(String),
    Cancelled,
}

type Sink = Box<dyn FnMut(SearchEvent) -> bool + Send>;
enum Command {
    Next(String, Option<Sink>),
    Stop,
}
struct Job {
    request: String,
    cancel: CancelToken,
    commands: mpsc::Sender<Command>,
    thread: JoinHandle<()>,
    /// A paged search's; a streamed one ends with its stream.
    holder: Option<Holder>,
}
/// Who reads a paged search's next pages, and so how long it waits for them. A search that
/// waits keeps its thread, its arrays (tens of megabytes on a large archive) and the search
/// generation it read, so each holder keeps only the few it can still use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Holder {
    /// The History screen, which pages only its newest search. The number orders the
    /// searches as they arrived (`SearchSessions::screen_search`).
    Screen(u64),
    /// Ask's tools, code mode and MCP clients: the [`TOOL_SEARCHES`] used last wait.
    #[default]
    Tool,
    /// A caller that reads the pages it needs within one call and then ends the search
    /// (`history`): it never waits for another request, so it takes no one's place.
    Call,
}
/// Searches a model, a script or an MCP client may page on at once: an agent can ask several
/// searches before it pages one of them. The search tools' descriptions (Ask's tool, code
/// mode, MCP) and [`SEARCH_ENDED`] name this number.
pub const TOOL_SEARCHES: usize = 4;
/// What a cursor of a search that no longer waits gets.
pub const SEARCH_ENDED: &str = "this search has ended: only the 4 searches used last keep their next pages. Search again without a cursor to start from the first page";
const SUPERSEDED: &str = "a newer search on this screen replaced this one";
/// Paged searches waiting for their next page.
#[derive(Default)]
struct Parked {
    /// The newest screen search to arrive; an older one still answering is refused.
    newest_screen: u64,
    screen: Option<String>,
    /// Least recently used first.
    tools: VecDeque<String>,
}
/// One registry belongs to all clones of a Vault; App Lock leaves it intact.
#[derive(Default)]
pub struct SearchSessions {
    jobs: Mutex<HashMap<String, Job>>,
    parked: Mutex<Parked>,
    closed: std::sync::atomic::AtomicBool,
}
impl SearchSessions {
    /// A new search arrives from the History screen: the one it was paging ends, and one
    /// that arrived earlier and is still answering is refused when it is done. Take it when
    /// the request arrives, before ranking, so a slow earlier search cannot win.
    pub fn screen_search(&self) -> Holder {
        let mut parked = self.parked.lock().unwrap();
        parked.newest_screen += 1;
        let (ticket, old) = (parked.newest_screen, parked.screen.take());
        drop(parked);
        if let Some(id) = old {
            let _ = self.cancel(&id);
        }
        Holder::Screen(ticket)
    }
    /// The History screen stopped showing its search results: the search waiting for its next
    /// page ends. One still answering is left alone, so a screen that comes back at once (a
    /// remount) keeps the search it asked for; it waits, at most, until the next one.
    pub fn end_screen_search(&self) {
        let old = self.parked.lock().unwrap().screen.take();
        if let Some(id) = old {
            let _ = self.cancel(&id);
        }
    }
    /// A paged search answered a page with more to come: it waits for its holder's next
    /// request, and what that holder no longer uses ends.
    pub(super) fn park(&self, id: &str, holder: Holder) -> Result<()> {
        let mut parked = self.parked.lock().unwrap();
        let ended: Vec<String> = match holder {
            Holder::Screen(ticket) if ticket < parked.newest_screen => {
                drop(parked);
                let _ = self.cancel(id);
                anyhow::bail!(SUPERSEDED);
            }
            Holder::Screen(_) => parked.screen.replace(id.to_owned()).into_iter().collect(),
            Holder::Tool => {
                parked.tools.push_back(id.to_owned());
                let over = parked.tools.len().saturating_sub(TOOL_SEARCHES);
                parked.tools.drain(..over).collect()
            }
            Holder::Call => Vec::new(),
        };
        drop(parked);
        for id in ended {
            let _ = self.cancel(&id);
        }
        Ok(())
    }
    /// A page is asked of a paged search. It stops waiting in the same step that checks it
    /// still waits, so a search its holder is ending answers [`SEARCH_ENDED`] and one that
    /// answers is never ended halfway. Returns its holder, which it waits under again when the
    /// page has more to come.
    pub(super) fn resume(
        &self,
        id: &str,
        cursor: String,
        sink: Sink,
        request: &SearchRequest,
    ) -> Result<Holder> {
        let fingerprint = serde_json::to_string(&(request, &request.ranking_key))?;
        let jobs = self.jobs.lock().unwrap();
        let job = jobs.get(id).context(SEARCH_ENDED)?;
        anyhow::ensure!(
            job.request == fingerprint,
            "this cursor belongs to a search with other arguments: send it with that search's query, filters, sort and limit, or leave the cursor out to start from the first page"
        );
        let holder = job.holder.context(SEARCH_ENDED)?;
        let mut parked = self.parked.lock().unwrap();
        let waiting = match holder {
            Holder::Screen(_) => parked.screen.as_deref() == Some(id),
            Holder::Tool => parked.tools.iter().any(|t| t == id),
            Holder::Call => true,
        };
        anyhow::ensure!(waiting, SEARCH_ENDED);
        Self::unlist(&mut parked, id);
        drop(parked);
        job.commands
            .send(Command::Next(cursor, Some(sink)))
            .map_err(|_| anyhow::anyhow!("search session closed"))?;
        Ok(holder)
    }
    fn unlist(parked: &mut Parked, id: &str) {
        if parked.screen.as_deref() == Some(id) {
            parked.screen = None;
        }
        parked.tools.retain(|t| t != id);
    }
    fn forget(&self, id: &str) {
        Self::unlist(&mut self.parked.lock().unwrap(), id);
    }
    pub fn start(
        &self,
        vault: &crate::Vault,
        request: SearchRequest,
        sink: impl FnMut(SearchEvent) -> bool + Send + 'static,
    ) -> Result<SearchStarted> {
        let (store, indexer) = (vault.store().clone(), vault.search().clone());
        self.spawn(store, indexer, request, None, None, Box::new(sink))
    }
    pub(super) fn start_owned(
        &self,
        store: Arc<vault_store::Store>,
        indexer: Arc<super::Indexer>,
        request: SearchRequest,
        holder: Holder,
        sink: Sink,
    ) -> Result<SearchStarted> {
        self.spawn(store, indexer, request, None, Some(holder), sink)
    }
    pub(super) fn start_prepared(
        &self,
        store: Arc<vault_store::Store>,
        indexer: Arc<super::Indexer>,
        request: SearchRequest,
        session: SearchSession,
        holder: Holder,
        sink: Sink,
    ) -> Result<SearchStarted> {
        self.spawn(store, indexer, request, Some(session), Some(holder), sink)
    }
    fn spawn(
        &self,
        store: Arc<vault_store::Store>,
        indexer: Arc<super::Indexer>,
        request: SearchRequest,
        prepared: Option<SearchSession>,
        holder: Option<Holder>,
        mut sink: Sink,
    ) -> Result<SearchStarted> {
        let fingerprint = serde_json::to_string(&(&request, &request.ranking_key))?;
        let mut jobs = self.jobs.lock().unwrap();
        jobs.retain(|_, job| !job.thread.is_finished());
        anyhow::ensure!(
            !self.closed.load(std::sync::atomic::Ordering::Acquire),
            "search owner closed"
        );
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes)?;
        let session_id = hex::encode(bytes);
        let state = indexer
            .state_against(store.read(vault_store::Db::Archive, super::documents::watermark)?);
        let cancel =
            prepared.as_ref().map(SearchSession::cancel_token).transpose()?.unwrap_or_default();
        let token = cancel.clone();
        let (commands, rx) = mpsc::channel();
        let started_state = state.clone();
        let thread =
            std::thread::Builder::new().name("search-session".into()).spawn(move || {
                if !sink(SearchEvent::Indexer(started_state)) {
                    return;
                }
                let result = (|| -> Result<()> {
                    let mut session = match prepared {
                        Some(session) => session,
                        None => {
                            SearchSession::start_owned(&store, &indexer, request, token.clone())?
                        }
                    };
                    loop {
                        token.check()?;
                        let step = session.step(Duration::from_millis(8))?;
                        let complete = !step.provisional && step.count.exact;
                        if !sink(SearchEvent::Step(Box::new(step))) {
                            break;
                        }
                        if complete {
                            match rx.recv() {
                                Ok(Command::Next(cursor, new_sink)) => {
                                    if let Some(new_sink) = new_sink {
                                        sink = new_sink;
                                    }
                                    session.next_page(&cursor)?;
                                }
                                _ => break,
                            }
                        }
                    }
                    Ok(())
                })();
                if token.check().is_err() {
                    sink(SearchEvent::Cancelled);
                } else if let Err(error) = result {
                    sink(SearchEvent::Error(format!("{error:#}")));
                }
            })?;
        jobs.insert(
            session_id.clone(),
            Job { request: fingerprint, cancel, commands, thread, holder },
        );
        Ok(SearchStarted { session_id, indexer: state })
    }
    pub fn next_page(&self, id: &str, cursor: String) -> Result<()> {
        self.jobs
            .lock()
            .unwrap()
            .get(id)
            .context("search session not found")?
            .commands
            .send(Command::Next(cursor, None))
            .map_err(|_| anyhow::anyhow!("search session closed"))?;
        Ok(())
    }
    pub fn cancel(&self, id: &str) -> Result<()> {
        let job = self.jobs.lock().unwrap().remove(id).context("search session not found")?;
        self.forget(id);
        stop(job);
        Ok(())
    }
    /// Sessions still open: lets tests check that a caller released its search.
    #[cfg(test)]
    pub(crate) fn open_count(&self) -> usize {
        self.jobs.lock().unwrap().len()
    }
    pub(crate) fn close(&self) {
        self.closed.store(true, std::sync::atomic::Ordering::Release);
        *self.parked.lock().unwrap() = Parked::default();
        let jobs = std::mem::take(&mut *self.jobs.lock().unwrap());
        for (_, job) in jobs {
            stop(job);
        }
    }
}
fn stop(job: Job) {
    job.cancel.cancel();
    let _ = job.commands.send(Command::Stop);
    let _ = job.thread.join();
}
impl Drop for SearchSessions {
    fn drop(&mut self) {
        self.close();
    }
}
