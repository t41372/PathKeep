//! Responsibilities: bring a model's browsing index up to date with the archive.
//! - A first build reads every page in id order into `current` and publishes a piece every so
//!   often, so searches use what it has. Once every page was read it reads again the pages that
//!   changed meanwhile.
//! - A stop the person asks for, or a service that stops answering, publishes the piece read so
//!   far first; what a service answered is kept beside the index until a piece holds it, so a
//!   build killed, or an app that quit, sends none of it again (`super::answers`).
//! - An update reads only the pages the change feeds name after the positions the index stored.
//! - A rebuild the person asks for and a check of every page after the archive was replaced
//!   fill `building` while `current` keeps serving, then take its place. A check copies the
//!   vectors `current` has for the texts it reads. A rebuild goes on only in its own job: once
//!   that job is cancelled, what it wrote is removed (`discard_rebuild`), or dropped by the next
//!   update.
//! - An index made from an older text format takes updates like any other, the pages read in
//!   the current format, and keeps its format until a rebuild.
//! - Then the keyword searches Insights gained since, then a merge when the plan says so.
//!
//! Not responsible for: queueing builds, the ledger, what status shows; telling the ledger
//! more than every `TELL_EVERY`, since an engine in this process answers a batch in
//! milliseconds.
//! Failure modes: feed positions are stored only together with every change before them; a
//! build publishes only over the manifest it read, so two builds never interleave their pieces;
//! a page changed while a first build read the others is read again before the index counts as
//! complete; a piece read while the archive was replaced is not published, and the build checks
//! every page again; a rebuild that finished but stopped before taking `current`'s place takes
//! it at the next build instead of starting over; a fill's manifest is written when it starts,
//! so one killed before its first piece goes on under the same lineage, with what was kept for
//! it; a stop publishes only when the archive is open, was not replaced, and the job is still
//! this worker's (a stop asked for, a service error), never after a lost lease; the count told
//! covers only pages listed whole.
use super::answers::{self, Answers};
use super::feeds::{self, Positions};
use super::map::{self, UrlMap};
use super::pass::{self, Keys, Open, Previous};
use super::{
    BUILDING, CURRENT, FILL_PIECE, FORMAT, Fill, Generation, Manifest, Naming, PAGES, endpoint,
    files, manifest_bytes, merge, parse, publish, queries, swap, texts,
};
use crate::ai::embedding_prompt::{PromptProfile, embedded_text_tag};
use crate::ai::{AiProviderRuntime, EmbeddingProvider, piece_files};
use anyhow::{Result, bail};
use std::cell::{Cell, RefCell};
use std::fmt;
use std::time::{Duration, Instant};
use vault_crypto::SealedFiles;
use vault_store::CancelToken;

/// Checks of every page in a row before a build gives up: the archive was replaced while each
/// one read it.
const CHECKS: usize = 3;
/// The ledger is told at most this often, but for a new phase or a published piece; what was
/// not told yet is told while the service works, so the count never lags further.
const TELL_EVERY: Duration = Duration::from_millis(250);

/// What a build was asked to do.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Make every vector again, even of texts the index has.
    pub rebuild: bool,
    /// Stop a first build once the embedding service made this many vectors (tests).
    pub limit: Option<u64>,
}

/// Where a build is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Opening the index; nothing read yet.
    Starting,
    /// Reading every page; `done` and `total` count them.
    Pages,
    /// Reading the pages that changed; `done` and `total` count them.
    Changes,
    /// Embedding keyword searches.
    Searches,
    /// Merging pieces.
    Merging,
}
#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub phase: Phase,
    pub done: u64,
    pub total: u64,
    /// Vectors the embedding service made so far.
    pub made: u64,
    /// What was read so far is in the index's files: a build started again goes on after it.
    pub saved: bool,
}

/// What a build did and where its time went, for one log line: an update that takes long says
/// whether reading the archive, the embedding service or writing took it.
pub struct BuildReport {
    started: Instant,
    kind: &'static str,
    read: u64,
    made: u64,
    reused: u64,
    skipped: u64,
    /// Answers a build that ended before publishing them had kept, used instead of the service.
    kept: u64,
    searches: u64,
    reading: Duration,
    service: Duration,
    written: u64,
    merged: Option<usize>,
}
impl BuildReport {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            kind: "first build",
            read: 0,
            made: 0,
            reused: 0,
            skipped: 0,
            kept: 0,
            searches: 0,
            reading: Duration::ZERO,
            service: Duration::ZERO,
            written: 0,
            merged: None,
        }
    }
    fn account(&mut self, stats: &pass::Stats) {
        self.read += stats.read;
        self.made += stats.made;
        self.reused += stats.reused;
        self.skipped += stats.skipped;
        self.reading += stats.reading;
        self.service += stats.service;
    }
    /// Vectors the embedding service made.
    pub fn made(&self) -> u64 {
        self.made
    }
    /// Texts the embedding service returned nothing for.
    pub fn skipped(&self) -> u64 {
        self.skipped
    }
}
impl fmt::Display for BuildReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} in {} ms: {} url rows read in {} ms, {} vectors from the embedding service in {} ms \
             ({} texts it had nothing for), {} kept from before, {} keyword searches embedded, \
             {:.1} MiB written",
            self.kind,
            self.started.elapsed().as_millis(),
            self.read,
            self.reading.as_millis(),
            self.made,
            self.service.as_millis(),
            self.skipped,
            self.reused,
            self.searches,
            self.written as f64 / (1024. * 1024.),
        )?;
        if self.kept > 0 {
            write!(f, ", {} answers kept by a build that ended early", self.kept)?;
        }
        match self.merged {
            Some(0) => write!(f, ", every piece merged"),
            Some(n) => write!(f, ", pieces from number {n} on merged"),
            None => Ok(()),
        }
    }
}

/// The published index and how its build went.
pub struct Built {
    pub generation: Generation,
    /// Every page was read: a first build that stopped at its limit was not.
    pub complete: bool,
    pub report: BuildReport,
}

/// Removes every index of this model, under the publication lock.
pub fn clear(vault: &crate::Vault, provider: &str, model: &str) -> Result<()> {
    let files = files(vault, provider, model);
    let _lock = super::SWITCH.write().unwrap();
    for name in [CURRENT, BUILDING] {
        match std::fs::remove_file(files.path().join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    piece_files::sweep(files.path(), std::iter::empty());
    answers::remove_all(&files)?;
    Ok(())
}

/// Removes a rebuild of this model's index that no job goes on with, under the publication
/// lock: one the person cancelled, or one a reset starts again from nothing. The index searches
/// read stays as it was. A check of every page after a restore is not a rebuild: the next update
/// goes on with it, since that update has to read every page anyway. Returns whether there was
/// one.
pub fn discard_rebuild(vault: &crate::Vault, provider: &str, model: &str) -> Result<bool> {
    let files = files(vault, provider, model);
    let _lock = super::SWITCH.write().unwrap();
    match super::stored(&files, BUILDING)? {
        Some(building) if building.fill.as_ref().is_some_and(|f| !f.reuse) => {
            std::fs::remove_file(files.path().join(BUILDING))?;
            super::sweep(&files);
            answers::remove_lineage(&files, &building.generation.lineage)?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Removes the index of every model but `kept`, under the publication lock: indexes of models
/// no setting names any more (a removed service, another model chosen) only take space. Returns
/// how many it removed.
pub fn remove_others(vault: &crate::Vault, kept: &[(String, String)]) -> Result<usize> {
    let root = super::root(vault);
    let keep = kept
        .iter()
        .map(|(provider, model)| crate::ai_sidecar::provider_table_name(provider, model))
        .collect::<std::collections::HashSet<_>>();
    let entries = match std::fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e.into()),
    };
    let _lock = super::SWITCH.write().unwrap();
    let mut removed = 0;
    for entry in entries {
        let entry = entry?;
        let other = entry.file_name().to_str().is_some_and(|name| !keep.contains(name));
        if other && entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Brings the index of `r`'s model up to date with the archive.
#[allow(clippy::too_many_arguments)]
pub async fn build<E: EmbeddingProvider, C: Fn() -> Result<()>>(
    vault: &crate::Vault,
    r: &AiProviderRuntime,
    engine: &E,
    options: Options,
    cancel: &CancelToken,
    checkpoint: C,
    mut progress: impl FnMut(Progress),
    mut published: impl FnMut(&Generation),
) -> Result<Built> {
    checkpoint()?;
    let config = &r.config;
    let files = files(vault, &config.id, &config.default_model);
    std::fs::create_dir_all(files.path())?;
    let mut run = Run {
        vault,
        files: &files,
        config,
        engine,
        prompt: PromptProfile::for_model(&config.default_model),
        format: embedded_text_tag(&config.default_model),
        cancel,
        checkpoint: &checkpoint,
        progress: RefCell::new(&mut progress),
        last: Cell::new(Progress {
            phase: Phase::Starting,
            done: 0,
            total: 0,
            made: 0,
            saved: false,
        }),
        untold: Cell::new(false),
        told: Cell::new(None),
        published: &mut published,
        answers: Answers::none(&files),
        limit: options.limit,
        rebuild: options.rebuild,
        report: BuildReport::new(),
    };
    let (mut current_bytes, building_bytes) = {
        let _lock = super::SWITCH.read().unwrap();
        (manifest_bytes(&files, CURRENT)?, manifest_bytes(&files, BUILDING)?)
    };
    let mut building = None;
    if let Some(bytes) = building_bytes {
        match parse(&bytes) {
            Some(b) if run.up_to_date(&b) && b.fill.is_none() => {
                swap(&files, &bytes, current_bytes.as_deref(), cancel)?;
                (run.published)(&b.generation);
                current_bytes = Some(bytes);
            }
            // A rebuild goes on in its own job only, so one the person cancelled is not taken
            // up again; a check of every page goes on in any job but a rebuild, which replaces it.
            Some(b)
                if run.up_to_date(&b)
                    && b.fill.as_ref().is_some_and(|f| f.reuse != options.rebuild) =>
            {
                building = Some((b, bytes));
            }
            // Of another model or text format, a check of every page a rebuild replaces, or a
            // rebuild whose job was cancelled.
            _ => super::drop_building(&files, &bytes)?,
        }
    }
    {
        // Answers kept for an index neither manifest names now serve no build.
        let current = current_bytes.as_deref().and_then(parse);
        let lineages: Vec<&str> = current
            .iter()
            .chain(building.as_ref().map(|(b, _)| b))
            .map(|m| m.generation.lineage.as_str())
            .collect();
        answers::remove_others(&files, &lineages)?;
    }
    let current = current_bytes.as_deref().and_then(parse).filter(|m| m.generation.matches(config));

    let finished = match (building, current) {
        (Some((b, bytes)), current) => {
            let reuse = b.fill.as_ref().is_some_and(|f| f.reuse);
            run.report.kind =
                if reuse { "check of every page, resumed" } else { "rebuild, resumed" };
            let previous = current.filter(|c| reuse && run.up_to_date(c));
            run.fill_building(b, Some(bytes), previous, current_bytes).await?
        }
        // An index of an older text format takes changes the same way, the pages read again in
        // the current one; its format, and the note that only a rebuild updates it, stay.
        (None, Some(c)) if c.fill.is_none() && !options.rebuild => {
            run.report.kind = "update";
            match run.update(current_bytes.clone().unwrap(), c.clone()).await? {
                Some(done) => done,
                None => {
                    run.report.kind = "check of every page";
                    let fresh = run.fresh(true)?;
                    // Vectors of an older text format are made again: their texts' keys differ.
                    let previous = Some(c).filter(|c| run.up_to_date(c));
                    run.fill_building(fresh, None, previous, current_bytes).await?
                }
            }
        }
        // A rebuild: searches use the index until the new one is complete.
        (None, Some(c)) if c.fill.is_none() => {
            run.report.kind = "rebuild";
            let fresh = run.fresh(false)?;
            run.fill_building(fresh, None, None, current_bytes).await?
        }
        // Nothing complete serves: fill `current` itself, so searches use what it has.
        (None, current) => {
            let index = match current.filter(|c| run.up_to_date(c) && !options.rebuild) {
                Some(c) => {
                    run.report.kind = "first build, resumed";
                    c
                }
                None => run.fresh(false)?,
            };
            let slot = Slot { name: CURRENT, before: current_bytes };
            match run.fill(slot, index, None).await? {
                Filled::Complete(done, _) => done,
                Filled::Stopped(index) => {
                    let generation = index.generation;
                    return Ok(Built { generation, complete: false, report: run.report });
                }
                Filled::Replaced(partial, now) => {
                    run.report.kind = "check of every page";
                    let fresh = run.fresh(true)?;
                    run.fill_building(fresh, None, Some(partial), now).await?
                }
            }
        }
    };
    // Its vectors are in the complete index now, or were made again.
    super::visits::remove(vault, &config.id, &config.default_model)?;
    Ok(Built { generation: finished.generation, complete: true, report: run.report })
}

/// One build's fixed inputs.
struct Run<'a, E, C> {
    vault: &'a crate::Vault,
    files: &'a SealedFiles,
    config: &'a crate::AiProviderConfig,
    engine: &'a E,
    prompt: PromptProfile,
    format: String,
    cancel: &'a CancelToken,
    checkpoint: &'a C,
    progress: RefCell<&'a mut dyn FnMut(Progress)>,
    /// What `progress` was last asked to tell, whether it is still to be told, and when it was
    /// last told.
    last: Cell<Progress>,
    untold: Cell<bool>,
    told: Cell<Option<Instant>>,
    published: &'a mut dyn FnMut(&Generation),
    /// What the service answered for the index being filled or updated, kept until published.
    answers: Answers<'a>,
    limit: Option<u64>,
    /// The user asked for every vector to be made again: nothing is copied from v0.5's index.
    rebuild: bool,
    report: BuildReport,
}

/// A manifest a fill writes, and what it held when the fill last wrote it.
struct Slot {
    name: &'static str,
    before: Option<Vec<u8>>,
}

/// How a fill ended, with what its manifest holds now.
enum Filled {
    Complete(Manifest, Vec<u8>),
    /// At its limit.
    Stopped(Manifest),
    /// The archive was replaced while it read: every page needs checking again.
    Replaced(Manifest, Option<Vec<u8>>),
}

impl<E: EmbeddingProvider, C: Fn() -> Result<()>> Run<'_, E, C> {
    /// Same model, endpoint and text format as this build.
    fn up_to_date(&self, m: &Manifest) -> bool {
        m.generation.matches(self.config) && m.generation.text_format == self.format
    }
    /// An empty index about to read every page, from where the feeds are now.
    fn fresh(&self, reuse: bool) -> Result<Manifest> {
        let from = feeds::heads(self.vault)?;
        Ok(Manifest {
            format: FORMAT,
            generation: Generation {
                publication: String::new(),
                lineage: piece_files::publication_name()?,
                provider: self.config.id.clone(),
                model: self.config.default_model.clone(),
                endpoint: endpoint(self.config),
                text_format: self.format.clone(),
                dimension: 0,
                pages: 0,
                urls: 0,
                vectors: 0,
                queries: 0,
                complete: false,
                built_at: 0,
            },
            positions: from.clone(),
            fill: Some(Fill { through: 0, from, reuse }),
            searches: String::new(),
            pieces: Vec::new(),
        })
    }
    fn check(&self) -> Result<()> {
        (self.checkpoint)()?;
        self.cancel.check()?;
        Ok(())
    }
    /// Tells `progress` now when the phase is new, else once `TELL_EVERY` passed since the last
    /// telling: a `saved` not told yet is told with what comes after it.
    fn tell(&self, progress: Progress) {
        let before = self.last.get();
        let saved = progress.saved || (self.untold.get() && before.saved);
        self.last.set(Progress { saved, ..progress });
        self.untold.set(true);
        if progress.phase != before.phase {
            self.flush();
        } else {
            self.flush_due();
        }
    }
    /// Tells `progress` now.
    fn tell_now(&self, progress: Progress) {
        self.last.set(progress);
        self.untold.set(true);
        self.flush();
    }
    /// Tells what is still to be told, if `TELL_EVERY` passed since the last telling.
    fn flush_due(&self) {
        if self.told.get().is_none_or(|told| told.elapsed() >= TELL_EVERY) {
            self.flush();
        }
    }
    fn flush(&self) {
        if self.untold.replace(false) {
            self.told.set(Some(Instant::now()));
            let progress = self.last.get();
            (self.progress.borrow_mut())(progress);
        }
    }
    /// The archive or the Insights database is another one than `from` read.
    fn replaced(&self, from: &Positions) -> Result<bool> {
        Ok(!feeds::heads(self.vault)?.same_origins(from))
    }
    /// A first build stops at the test limit; a fill of `building` never does.
    fn limited(&self, slot: &Slot, open: &Open<'_>) -> bool {
        slot.name == CURRENT
            && self.limit.is_some_and(|limit| self.report.made + open.stats.made >= limit)
    }

    /// Fill `building` while `current` serves, then put it in `current`'s place. `previous` is
    /// the index whose vectors a check copies; `current` what `current` holds.
    async fn fill_building(
        &mut self,
        mut index: Manifest,
        mut before: Option<Vec<u8>>,
        previous: Option<Manifest>,
        current: Option<Vec<u8>>,
    ) -> Result<Manifest> {
        for _ in 0..CHECKS {
            let slot = Slot { name: BUILDING, before: before.take() };
            match self.fill(slot, index, previous.as_ref()).await? {
                Filled::Complete(done, bytes) => {
                    swap(self.files, &bytes, current.as_deref(), self.cancel)?;
                    (self.published)(&done.generation);
                    // What a build of the index it replaced had kept serves no build now.
                    answers::remove_others(self.files, &[&done.generation.lineage])?;
                    return Ok(done);
                }
                Filled::Stopped(_) => bail!("a fill of the rebuilt semantic index stopped early"),
                Filled::Replaced(partial, now) => {
                    before = now;
                    index = self.fresh(partial.fill.as_ref().is_some_and(|f| f.reuse))?;
                }
            }
        }
        bail!("the archive was replaced again while each check of the semantic index read it")
    }

    /// Reads into `slot` every page after the fill's last one, then the pages changed since the
    /// fill began, then the keyword searches; merges once done.
    async fn fill(
        &mut self,
        mut slot: Slot,
        mut index: Manifest,
        previous: Option<&Manifest>,
    ) -> Result<Filled> {
        let files = self.files;
        if index.generation.publication.is_empty() {
            // Written now, so a build that ends before its first piece is gone on with under
            // the same lineage, with the answers kept for it.
            let bytes = publish(
                files,
                slot.name,
                slot.before.as_deref(),
                &mut index,
                None,
                Naming::New,
                self.cancel,
                self.checkpoint,
            )?;
            self.report.written += bytes.len() as u64;
            slot.before = Some(bytes);
            if slot.name == CURRENT {
                (self.published)(&index.generation);
            }
        }
        self.answers = Answers::open(files, &index.generation.lineage, !self.engine.in_process())?;
        let from = index.fill.as_ref().expect("a fill").from.clone();
        let mut through = index.fill.as_ref().expect("a fill").through;
        let mut map = map::load(files, &index, true, self.cancel)?;
        let mut keys = Keys::load(files, &index, self.cancel)?;
        let mut copy = match previous {
            Some(p) => Some(Previous::load(files, p, self.cancel)?),
            None if !self.rebuild => super::visits::VisitIndex::open(
                self.vault,
                &self.config.id,
                &self.config.default_model,
                &self.format,
            )?
            .map(Previous::Visits),
            None => None,
        };
        let mut dimension = index.generation.dimension;
        let (mut read, total) = texts::page_counts(self.vault, through)?;
        let mut first = true;
        loop {
            let mut open = Open::new(files, &index)?;
            let mut vectors = pass::published(files, &index);
            if std::mem::take(&mut first) {
                self.report.kept +=
                    self.answers.seed(&mut open, &keys, &mut vectors, &mut dimension)?;
            }
            let began = through;
            let mut read_all = false;
            let reading: Result<()> = async {
                while open.entries() < FILL_PIECE && !self.limited(&slot, &open) {
                    self.check()?;
                    let pages = texts::pages_after(self.vault, through, PAGES)?;
                    let Some(&page) = pages.last() else {
                        read_all = true;
                        break;
                    };
                    #[rustfmt::skip]
                    self.read_chunk(
                        &mut open, &mut map, &keys, &mut vectors, copy.as_mut(), &mut dimension,
                        &pages, Phase::Pages, read, total,
                    )
                    .await?;
                    through = page;
                    read += pages.len() as u64;
                }
                Ok(())
            }
            .await;
            drop(vectors);
            if let Err(error) = reading {
                // Pages are listed in order, each whole: a build that goes on reads after the
                // last one listed.
                through = through.max(open.last().unwrap_or(through));
                index.fill.as_mut().expect("a fill").through = through;
                let read_more = through > began;
                self.publish_on_stop(
                    &error, &slot, &mut index, &mut keys, open, dimension, &from, read_more,
                );
                return Err(error);
            }
            // Pages of two archives in one piece would point url rows of the new archive at
            // the texts of the old one.
            if self.replaced(&from)? {
                self.report.account(&open.stats);
                return Ok(Filled::Replaced(index, slot.before));
            }
            index.fill.as_mut().expect("a fill").through = through;
            let limited = self.limited(&slot, &open);
            slot.before = Some(self.commit(&slot, &mut index, &mut keys, open, dimension)?);
            if read_all {
                break;
            }
            if limited {
                return Ok(Filled::Stopped(index));
            }
        }

        // The pages changed while the others were read.
        let stamp = queries::stamp(self.vault)?;
        let Some((now, pages)) = feeds::changed(self.vault, &from)? else {
            return Ok(Filled::Replaced(index, slot.before));
        };
        let mut open = Open::new(files, &index)?;
        let mut vectors = pass::published(files, &index);
        let changed = self
            .changes(
                &mut open,
                &mut map,
                &keys,
                &mut vectors,
                copy.as_mut(),
                &mut dimension,
                &pages,
            )
            .await;
        drop(vectors);
        drop(copy);
        let read = match changed {
            Ok(()) => self.searches(&index, &mut open, &mut dimension).await,
            Err(error) => Err(error),
        };
        if let Err(error) = read {
            // The changed pages listed so far are read again and found unchanged: the fill
            // still starts from `from`.
            self.publish_on_stop(
                &error, &slot, &mut index, &mut keys, open, dimension, &now, false,
            );
            return Err(error);
        }
        if self.replaced(&now)? {
            self.report.account(&open.stats);
            return Ok(Filled::Replaced(index, slot.before));
        }
        index.searches = stamp;
        index.positions = now;
        index.fill = None;
        index.generation.complete = true;
        slot.before = Some(self.commit(&slot, &mut index, &mut keys, open, dimension)?);
        let end = index.pieces.len();
        let mut map = Some(map);
        if let Some(bytes) = self.merge(&slot, &mut index, &mut map, end)? {
            slot.before = Some(bytes);
        }
        Ok(Filled::Complete(index, slot.before.expect("published")))
    }

    /// Reads the pages the feeds name after the stored positions. `None` when a feed is in
    /// another database than the index read: every page needs checking.
    async fn update(&mut self, before: Vec<u8>, mut index: Manifest) -> Result<Option<Manifest>> {
        let files = self.files;
        self.answers = Answers::open(files, &index.generation.lineage, !self.engine.in_process())?;
        let stamp = queries::stamp(self.vault)?;
        let Some((now, pages)) = feeds::changed(self.vault, &index.positions)? else {
            return Ok(None);
        };
        if pages.is_empty() && stamp == index.searches && now == index.positions {
            self.report.kind = "nothing to update";
            // Nothing is read: no answer kept for this index is needed.
            self.answers.published();
            return Ok(Some(index));
        }
        let slot = Slot { name: CURRENT, before: Some(before) };
        let mut dimension = index.generation.dimension;
        let mut open = Open::new(files, &index)?;
        let mut keys = Keys::empty();
        let mut map = None;
        let read: Result<()> = async {
            if !pages.is_empty() {
                let mut loaded = map::load(files, &index, true, self.cancel)?;
                keys = Keys::load(files, &index, self.cancel)?;
                let mut vectors = pass::published(files, &index);
                self.report.kept +=
                    self.answers.seed(&mut open, &keys, &mut vectors, &mut dimension)?;
                let changed = self
                    .changes(
                        &mut open,
                        &mut loaded,
                        &keys,
                        &mut vectors,
                        None,
                        &mut dimension,
                        &pages,
                    )
                    .await;
                map = Some(loaded);
                changed?;
            }
            if stamp != index.searches {
                self.searches(&index, &mut open, &mut dimension).await?;
            }
            Ok(())
        }
        .await;
        if let Err(error) = read {
            // Published with the positions it read from, the pages listed are read again by the
            // next update and found unchanged.
            self.publish_on_stop(
                &error, &slot, &mut index, &mut keys, open, dimension, &now, false,
            );
            return Err(error);
        }
        index.searches = stamp;
        index.positions = now;
        let wrote = !open.writer.is_empty();
        let bytes = self.commit(&slot, &mut index, &mut keys, open, dimension)?;
        let slot = Slot { name: CURRENT, before: Some(bytes) };
        // The piece this update wrote holds the pages in use, which the next update likely
        // reads again: it is left out of a partial merge.
        let end = index.pieces.len() - usize::from(wrote);
        self.merge(&slot, &mut index, &mut map, end)?;
        Ok(Some(index))
    }

    /// Reads `pages` again into `open`.
    #[allow(clippy::too_many_arguments)]
    async fn changes(
        &mut self,
        open: &mut Open<'_>,
        map: &mut UrlMap,
        keys: &Keys,
        vectors: &mut piece_files::Vectors<'_, SealedFiles>,
        mut copy: Option<&mut Previous<'_>>,
        dimension: &mut usize,
        pages: &[i64],
    ) -> Result<()> {
        let total = pages.len() as u64;
        let mut done = 0;
        for chunk in pages.chunks(PAGES) {
            self.check()?;
            #[rustfmt::skip]
            self.read_chunk(
                open, map, keys, vectors, copy.as_deref_mut(), dimension, chunk, Phase::Changes,
                done, total,
            )
            .await?;
            done += chunk.len() as u64;
        }
        Ok(())
    }

    /// Reads `pages` into `open` and lists each page once the service answered for all its
    /// texts, telling after each batch the pages listed on top of `done` of `total`. What the
    /// service answers is kept until a published piece holds it.
    #[allow(clippy::too_many_arguments)]
    async fn read_chunk(
        &mut self,
        open: &mut Open<'_>,
        map: &mut UrlMap,
        keys: &Keys,
        vectors: &mut piece_files::Vectors<'_, SealedFiles>,
        copy: Option<&mut Previous<'_>>,
        dimension: &mut usize,
        pages: &[i64],
        phase: Phase,
        done: u64,
        total: u64,
    ) -> Result<()> {
        open.read(
            self.vault,
            self.prompt,
            &self.format,
            map,
            keys,
            vectors,
            copy,
            dimension,
            pages,
        )?;
        let mut listed = open.list(map)?;
        let mut saved = false;
        loop {
            let done = done + listed;
            let made = self.report.made + open.stats.made;
            self.tell(Progress { phase, done, total: total.max(done), made, saved });
            if !open.waiting() {
                return Ok(());
            }
            let batch = open.next_batch();
            let answers = {
                // Asked before the request and while the service works.
                let stop = || {
                    self.flush_due();
                    self.check()
                };
                open.embed(self.engine, &batch, dimension, &stop).await?
            };
            saved = self.answers.keep(&answers, *dimension)?;
            listed += open.list(map)?;
        }
    }

    /// Publishes `open` before the build returns `error`, when the error is a stop the person
    /// asked for or a service that stopped answering: searches use what was read, and the next
    /// build goes on after it. Not when the archive closes or was replaced since `read_from`,
    /// nor after another worker took the job: what the service answered stays kept.
    #[allow(clippy::too_many_arguments)]
    fn publish_on_stop(
        &mut self,
        error: &anyhow::Error,
        slot: &Slot,
        index: &mut Manifest,
        keys: &mut Keys,
        open: Open<'_>,
        dimension: usize,
        read_from: &Positions,
        read_more: bool,
    ) {
        self.flush();
        let asked = error.downcast_ref::<crate::ai::AiRunCancelled>().is_some()
            || error.downcast_ref::<crate::ai::EmbeddingServiceError>().is_some();
        if !asked || (open.writer.is_empty() && !read_more) || self.vault.is_closing() {
            return;
        }
        if !matches!(self.replaced(read_from), Ok(false)) {
            return;
        }
        let checked = || Ok(());
        if let Err(e) =
            self.commit_with(slot, index, keys, open, dimension, &CancelToken::new(), &checked)
        {
            eprintln!(
                "pathkeep: publishing the semantic index read before the build stopped: {e:#}"
            );
        }
    }

    /// Adds the vectors of the keyword searches the index lacks.
    async fn searches(
        &mut self,
        index: &Manifest,
        open: &mut Open<'_>,
        dimension: &mut usize,
    ) -> Result<()> {
        self.tell(Progress {
            phase: Phase::Searches,
            done: 0,
            total: 0,
            made: self.report.made + open.stats.made,
            saved: false,
        });
        self.report.searches += queries::refresh(
            self.vault,
            self.files,
            index,
            self.engine,
            open,
            dimension,
            self.cancel,
            self.checkpoint,
        )
        .await?;
        Ok(())
    }

    /// Writes `open`'s piece and publishes `index` with it in `slot`, under a new publication
    /// name when searches read something new. Returns what the slot holds now.
    fn commit(
        &mut self,
        slot: &Slot,
        index: &mut Manifest,
        keys: &mut Keys,
        open: Open<'_>,
        dimension: usize,
    ) -> Result<Vec<u8>> {
        let (cancel, checkpoint) = (self.cancel, self.checkpoint);
        self.commit_with(slot, index, keys, open, dimension, cancel, checkpoint)
    }
    /// `commit`, with the stop checks it publishes under.
    #[allow(clippy::too_many_arguments)]
    fn commit_with(
        &mut self,
        slot: &Slot,
        index: &mut Manifest,
        keys: &mut Keys,
        open: Open<'_>,
        dimension: usize,
        cancel: &CancelToken,
        checkpoint: &dyn Fn() -> Result<()>,
    ) -> Result<Vec<u8>> {
        self.report.account(&open.stats);
        let (prefixes, skips) = open.keys();
        for (piece, replaced) in index.pieces.iter_mut().zip(&open.replaced) {
            piece.replaced += replaced;
        }
        let below_zero = || anyhow::anyhow!("semantic index count below zero");
        index.generation.pages =
            index.generation.pages.checked_add_signed(open.pages).ok_or_else(below_zero)?;
        index.generation.urls =
            index.generation.urls.checked_add_signed(open.urls).ok_or_else(below_zero)?;
        index.generation.dimension = dimension;
        let written = open.writer.finish()?;
        if let Some((piece, dir)) = &written {
            self.report.written += piece_files::bytes(dir.path())?;
            index.pieces.push(piece.clone());
            keys.add(prefixes, skips);
        }
        let naming = if written.is_some() || index.generation.publication.is_empty() {
            Naming::New
        } else {
            Naming::Kept
        };
        let bytes = publish(
            self.files,
            slot.name,
            slot.before.as_deref(),
            index,
            written,
            naming,
            cancel,
            &checkpoint,
        )?;
        self.report.written += bytes.len() as u64;
        // The piece holds every answer kept so far.
        self.answers.published();
        if slot.name == CURRENT {
            (self.published)(&index.generation);
        }
        self.tell_now(Progress { made: self.report.made, saved: true, ..self.last.get() });
        Ok(bytes)
    }

    /// Merges pieces when the plan says so, and publishes the result under the same name: it
    /// reads the same vectors for the same url rows. Returns what the slot holds then.
    fn merge(
        &mut self,
        slot: &Slot,
        index: &mut Manifest,
        map: &mut Option<UrlMap>,
        end: usize,
    ) -> Result<Option<Vec<u8>>> {
        let Some(plan) = merge::plan(index, end) else { return Ok(None) };
        self.tell(Progress {
            phase: Phase::Merging,
            done: 0,
            total: 0,
            made: self.report.made,
            saved: false,
        });
        let map = match map {
            Some(map) => map,
            None => map.insert(map::load(self.files, index, true, self.cancel)?),
        };
        let (from, to) = plan.span(index.pieces.len());
        let writer = merge::merge(self.files, index, map, &plan, self.cancel, self.checkpoint)?;
        let written = writer.finish()?;
        if let Some((_, dir)) = &written {
            self.report.written += piece_files::bytes(dir.path())?;
        }
        let merged: Vec<super::Piece> = written.iter().map(|(piece, _)| piece.clone()).collect();
        index.pieces.splice(from..to, merged);
        self.report.merged = Some(from);
        let bytes = publish(
            self.files,
            slot.name,
            slot.before.as_deref(),
            index,
            written,
            Naming::Kept,
            self.cancel,
            self.checkpoint,
        )?;
        self.report.written += bytes.len() as u64;
        if slot.name == CURRENT {
            (self.published)(&index.generation);
        }
        Ok(Some(bytes))
    }
}
