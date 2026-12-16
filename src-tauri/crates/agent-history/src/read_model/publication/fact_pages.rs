//! Sparse publication inputs owned by one immutable reader version. The outline
//! supplies physical identity and time; only payload-dependent observations live here.
use super::{
    authored::Span,
    codex_forks::{FORK_KEYS, Key},
    copies::Ownership,
    pages::{self, Buffer},
    *,
};
use crate::{
    Archive, NativeEvent,
    adapters::interpretation::AuthoredClass,
    chats::{
        attachments,
        record_facts::{Checkpoint, RecordFacts},
    },
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::VecDeque;
use vault_store::{Session, params};

pub(super) const FACTS: i64 = 4000 + RENDERER;
pub(super) const CHECKPOINTS: i64 = 5000 + RENDERER;

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Launch {
    pub id: String,
    pub description: Option<String>,
    pub agent_type: Option<String>,
}
#[derive(Default, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Observations {
    pub facts: RecordFacts,
    prompt: Option<(u64, u64)>,
    pub assignment: Option<String>,
    pub envelope_session: Option<String>,
    pub seeded: bool,
    pub end_seed: bool,
    pub mirror_of: Option<u64>,
    pub copy_boundary: Option<CopyBoundary>,
    pub launches: Vec<Launch>,
    pub images: Vec<attachments::Descriptor>,
    pub filename: Option<String>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum CopyBoundary {
    CodexOrdinal(u64),
    PiHeaderTime(i64),
}

pub(super) struct Writer {
    records: Buffer,
    checkpoints: Buffer,
    previous: Option<(u64, String, Option<String>, bool)>,
    /// Claude Code rows by `uuid` and time. A resume writes earlier rows into the
    /// same file again with both unchanged, sometimes under a newer CLI with other
    /// fields changed or output cut short; the first occurrence stays.
    claude_rows: std::collections::HashMap<(String, Option<i64>), u64>,
    codex_fork: super::codex_forks::Writer,
    child: bool,
    named: bool,
    codex_program_rollout: Option<bool>,
}

impl Writer {
    pub fn new(child: bool, batch: &pages::PageBatch) -> Self {
        Self {
            records: batch.buffer(FACTS, pages::META_BYTES),
            checkpoints: batch.buffer(CHECKPOINTS, pages::META_BYTES),
            previous: None,
            claude_rows: Default::default(),
            codex_fork: super::codex_forks::Writer::new(batch),
            child,
            named: false,
            codex_program_rollout: None,
        }
    }
    pub fn extract(
        &mut self,
        a: &Archive,
        owner: &str,
        harness: &str,
        event: &NativeEvent,
        sqlite_transcript: bool,
    ) -> Result<Observations> {
        let v = &event.payload;
        if harness == "claude-code"
            && let Some(uuid) = v["uuid"].as_str()
        {
            let key = (uuid.to_owned(), event.timestamp);
            let first = self.claude_rows.entry(key).or_insert(event.ordinal);
            if *first != event.ordinal {
                return Ok(Observations { mirror_of: Some(*first), ..Default::default() });
            }
        }
        let prefix = if event.text.len() > 1024 {
            &event.text[..event.text.char_indices().nth(1024).map_or(event.text.len(), |(i, _)| i)]
        } else {
            &event.text
        };
        let (facts, sample) =
            RecordFacts::extract(harness, &event.kind, event.role.as_deref(), prefix, v);
        if let Some(sample) = sample {
            self.checkpoints.push(a, owner, &(event.ordinal, sample))?;
        }
        let mut obs = Observations { facts, ..Default::default() };
        if harness == "codex" {
            self.codex_fork.observe(a, owner, event)?;
            let p = &v["payload"];
            if event.ordinal == 0 && event.kind == "session_meta" {
                obs.copy_boundary =
                    p["subagent_history_start_ordinal"].as_u64().map(CopyBoundary::CodexOrdinal);
            }
            if event.kind == "session_meta" {
                // A fork can replay its parent's header after its own.
                self.codex_program_rollout.get_or_insert_with(|| {
                    matches!(p["originator"].as_str(), Some("codex_exec" | "Claude Code"))
                });
                self.child |= p["parent_thread_id"].is_string()
                    || p.pointer("/source/subagent/thread_spawn/parent_thread_id")
                        .is_some_and(serde_json::Value::is_string);
            }
            obs.facts.program_message =
                obs.facts.prompt_like && self.codex_program_rollout == Some(true);
            if let Some((n, text, id, user)) = self.previous.take() {
                let matching_kind = if user {
                    matches!(
                        event.kind.as_str(),
                        "event_msg.item_completed.UserMessage" | "event_msg.user_message"
                    )
                } else {
                    matches!(
                        event.kind.as_str(),
                        "event_msg.item_completed.AgentMessage" | "event_msg.agent_message"
                    )
                };
                obs.mirror_of = (n + 1 == event.ordinal
                    && matching_kind
                    && event.text == text
                    && (id.is_none() || event.native_id.is_none() || id == event.native_id))
                    .then_some(n);
            }
            if event.kind == "response_item.message"
                && matches!(event.role.as_deref(), Some("user" | "assistant"))
                && !event.text.is_empty()
            {
                self.previous = Some((
                    event.ordinal,
                    event.text.clone(),
                    event.native_id.clone(),
                    event.role.as_deref() == Some("user"),
                ));
            }
        }
        if harness == "pi" && event.kind == "session" && v["parentSession"].is_string() {
            obs.copy_boundary = event.timestamp.map(CopyBoundary::PiHeaderTime);
        }
        if harness == "deepseek" {
            obs.seeded = event.kind == "session" && v["isSeeded"] == true;
            obs.end_seed = event.kind == "session/end-seed" && v["data"]["inherited"] == true;
            self.child |= event.kind == "session"
                && v["origin"] == "subagent"
                && v["parentSession"].is_string();
        }
        if harness == "claude-code" {
            obs.envelope_session = v["sessionId"].as_str().map(str::to_owned);
            if let Some(blocks) =
                v.pointer("/message/content").and_then(serde_json::Value::as_array)
            {
                for block in blocks.iter().filter(|b| {
                    b["type"] == "tool_use" && matches!(b["name"].as_str(), Some("Task" | "Agent"))
                }) {
                    if let Some(id) = block["id"].as_str() {
                        let label = |key: &str| {
                            block["input"][key].as_str().map(str::trim).filter(|s| !s.is_empty())
                        };
                        obs.launches.push(Launch {
                            id: id.into(),
                            description: label("description")
                                .map(|s| s.chars().take(160).collect()),
                            agent_type: label("subagent_type").map(str::to_owned),
                        });
                    }
                }
            }
        }
        if self.child
            && !self.named
            && obs.facts.prompt_like
            && !prefix.trim().is_empty()
            && !(harness == "codex" && crate::adapters::interpretation::codex_injected(&event.text))
        {
            obs.assignment = Some(event.text.chars().take(160).collect());
            self.named = true;
        }
        obs.images = attachments::inline(harness, v, sqlite_transcript)
            .into_iter()
            .filter_map(|i| i.display_descriptor())
            .collect();
        obs.filename = v
            .pointer("/attachment/filename")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        Ok(obs)
    }
    pub fn write(
        &mut self,
        a: &Archive,
        owner: &str,
        n: u64,
        mut obs: Observations,
        prompt: bool,
        first: u64,
        end: u64,
    ) -> Result<()> {
        obs.facts.prompt_like = false;
        if prompt {
            obs.prompt = Some((first, end));
        }
        if obs != Observations::default() {
            self.records.push(a, owner, &(n, obs))?;
        }
        Ok(())
    }
    pub fn finish(mut self, a: &Archive, owner: &str, count: u64) -> Result<(i64, i64)> {
        self.codex_fork.finish(a, owner, count)?;
        self.records.flush(a, owner)?;
        self.checkpoints.flush(a, owner)?;
        Ok((self.records.len() as i64, self.checkpoints.len() as i64))
    }
}

struct Cursor<T> {
    family: i64,
    next: u64,
    count: u64,
    rows: VecDeque<(u64, T)>,
}
impl<T: DeserializeOwned> Cursor<T> {
    fn new(
        tx: &Session<'_>,
        owner: &str,
        family: i64,
        count: u64,
        start: u64,
    ) -> vault_store::Result<Self> {
        let mut lo = 0;
        let mut hi = count;
        while start != 0 && lo < hi {
            let mid = lo + (hi - lo) / 2;
            let (base, rows) = pages::in_snapshot::<(u64, T)>(tx, owner, family, mid)?;
            let split = rows.partition_point(|(n, _)| *n < start);
            if split == rows.len() {
                lo = base + split as u64;
            } else if split == 0 {
                hi = base;
            } else {
                lo = base + split as u64;
                break;
            }
        }
        Ok(Self { family, next: lo, count, rows: VecDeque::new() })
    }
    fn at(&mut self, tx: &Session<'_>, owner: &str, n: u64) -> vault_store::Result<Option<T>> {
        loop {
            if let Some((ordinal, _)) = self.rows.front() {
                if *ordinal > n {
                    return Ok(None);
                }
                let (ordinal, value) = self.rows.pop_front().unwrap();
                if ordinal == n {
                    return Ok(Some(value));
                }
            } else if self.next < self.count {
                let (first, rows) = pages::in_snapshot(tx, owner, self.family, self.next)?;
                self.rows = rows.into_iter().skip((self.next - first) as usize).collect();
                self.next += self.rows.len() as u64;
            } else {
                return Ok(None);
            }
        }
    }
}
pub(crate) struct Reader {
    pub version: String,
    records: Cursor<Observations>,
    checkpoints: Cursor<Checkpoint>,
    spans: (u64, Vec<Span>),
    fork_keys: Option<Cursor<Key>>,
}
impl Reader {
    pub fn new(tx: &Session<'_>, version: String, start: u64) -> vault_store::Result<Self> {
        let (facts, samples) = extents(tx, &version)?;
        Ok(Self {
            records: Cursor::new(tx, &version, FACTS, facts, start)?,
            checkpoints: Cursor::new(tx, &version, CHECKPOINTS, samples, start)?,
            version,
            spans: (0, vec![]),
            fork_keys: None,
        })
    }
    pub fn at(
        &mut self,
        tx: &Session<'_>,
        n: u64,
    ) -> vault_store::Result<(Observations, Option<String>, Option<Checkpoint>)> {
        let obs = self.records.at(tx, &self.version, n)?.unwrap_or_default();
        let prompt = obs.prompt.map(|(first, end)| self.preview(tx, first, end)).transpose()?;
        let sample = self.checkpoints.at(tx, &self.version, n)?;
        Ok((obs, prompt, sample))
    }
    fn preview(&mut self, tx: &Session<'_>, first: u64, end: u64) -> vault_store::Result<String> {
        let mut preview = Preview::default();
        for rank in first..end {
            if rank < self.spans.0 || rank - self.spans.0 >= self.spans.1.len() as u64 {
                self.spans = pages::in_snapshot(tx, &self.version, SPANS, rank)?;
            }
            let part = &self.spans.1[(rank - self.spans.0) as usize];
            if preview.push(part) {
                break;
            }
        }
        Ok(preview.finish())
    }
}
#[derive(Default)]
struct Preview {
    text: String,
    previous: Option<usize>,
}
impl Preview {
    fn push(&mut self, part: &Span) -> bool {
        if part.class != AuthoredClass::User {
            return false;
        }
        if self.previous.is_some_and(|b| b != part.block) {
            self.text.push('\n');
        }
        self.previous = Some(part.block);
        self.text.extend(part.text.chars().take(241));
        self.text.chars().count() > 240 || self.text.matches('\n').count() >= 2
    }
    fn finish(self) -> String {
        self.text.lines().take(2).collect::<Vec<_>>().join("\n").chars().take(240).collect()
    }
}

/// The same physical inputs used by publication, before the pages have an owner.
pub(crate) struct NativeRows<'a> {
    refs: std::collections::BTreeMap<u64, Vec<DisplayReference>>,
    entries: pages::DetachedRows<'a, OutlineEntry>,
    facts: pages::DetachedRows<'a, (u64, Observations)>,
    samples: pages::DetachedRows<'a, (u64, Checkpoint)>,
    spans: pages::DetachedRows<'a, Span>,
}
pub(super) fn detached(pieces: &[pages::EncodedPiece]) -> Option<NativeRows<'_>> {
    if pages::plain_bytes(pieces, &[super::codex_forks::FORK_KEYS, super::codex_forks::FORK_INFO])
        != 0
    {
        return None;
    }
    Some(NativeRows {
        refs: Default::default(),
        entries: pages::DetachedRows::new(pieces, OUTLINE),
        facts: pages::DetachedRows::new(pieces, FACTS),
        samples: pages::DetachedRows::new(pieces, CHECKPOINTS),
        spans: pages::DetachedRows::new(pieces, SPANS),
    })
}
pub(crate) type DisplayReference = (String, Option<String>, Option<String>, Option<String>);

impl NativeRows<'_> {
    pub fn with_references(
        mut self,
        refs: std::collections::BTreeMap<u64, Vec<DisplayReference>>,
    ) -> Self {
        self.refs = refs;
        self
    }

    pub fn visit(mut self, mut emit: impl FnMut(Physical) -> Result<()>) -> Result<(usize, i64)> {
        let mut records = 0;
        let mut invalid = 0;
        while let Some(entry) = self.entries.next_row()? {
            records += 1;
            if entry.locator.coverage != RecordCoverage::Object {
                invalid += i64::from(entry.locator.coverage != RecordCoverage::Blank);
                continue;
            }
            let n = entry.locator.ordinal.0;
            let obs = self.facts.at_ordinal(n)?.unwrap_or_default();
            if obs.copy_boundary.is_some() {
                return Err(crate::Error::Unsupported("copy needs its elected source".into()));
            }
            let prompt = if let Some((a, b)) = obs.prompt {
                let mut text = Preview::default();
                if a < b {
                    self.spans.seek(a)?;
                    for _ in a..b {
                        let span = self
                            .spans
                            .next_row()?
                            .ok_or_else(|| pages::invalid("missing prompt span"))?;
                        if text.push(&span) {
                            break;
                        }
                    }
                }
                Some(text.finish())
            } else {
                None
            };
            emit(Physical {
                entry,
                obs,
                prompt,
                sample: self.samples.at_ordinal(n)?,
                copied: false,
                fork_key: None,
                refs: self.refs.remove(&n).unwrap_or_default(),
            })?;
        }
        Ok((records, invalid))
    }
}

fn extents(tx: &Session<'_>, owner: &str) -> vault_store::Result<(u64, u64)> {
    super::manifest::verify_version(tx, owner)?;
    tx.query_one(
        "SELECT fact_count,checkpoint_count FROM ah_reader_version WHERE token=?1",
        [owner],
        |r| Ok((r.get::<i64>(0)? as u64, r.get::<i64>(1)? as u64)),
    )
}

/// A bounded outline batch joined to sparse facts and the origin's same-ordinal IDs.
pub(crate) struct Physical {
    pub entry: OutlineEntry,
    pub obs: Observations,
    pub prompt: Option<String>,
    pub sample: Option<Checkpoint>,
    pub copied: bool,
    pub fork_key: Option<Key>,
    pub refs: Vec<(String, Option<String>, Option<String>, Option<String>)>,
}
pub(crate) struct VersionInput {
    pub owner: String,
    pub records: u64,
    pub projection: i64,
    pub revision: i64,
}
impl VersionInput {
    pub(crate) fn member(
        tx: &Session<'_>,
        publication: &str,
        source: &str,
    ) -> vault_store::Result<Self> {
        tx.query_one("SELECT v.token,v.records,v.attempt,v.revision FROM ah_reader_member m JOIN ah_reader_version v ON v.token=m.version AND v.source=m.source WHERE m.publication=?1 AND m.source=?2", params![publication, source], |r| {
            Ok(Self {
                owner: r.get(0)?,
                records: r.get::<i64>(1)? as u64,
                projection: r.get(2)?,
                revision: r.get(3)?,
            })
        })
    }
    pub(crate) fn visit(
        &self,
        a: super::ModelIo<'_, '_>,
        range: std::ops::Range<u64>,
        ownership: Option<&Ownership>,
        references: bool,
        cancel: &CancelToken,
        mut visit: impl FnMut(Physical) -> crate::Result<()>,
    ) -> crate::Result<()> {
        let end = range.end.min(self.records);
        let mut at = range.start;
        let owner = self.owner.clone();
        let candidates = ownership.map_or(0, Ownership::fork_candidates);
        let mut reader = a.read(move |tx| {
            let mut reader = Reader::new(tx, owner, at)?;
            if candidates > 0 {
                reader.fork_keys =
                    Some(Cursor::new(tx, &reader.version, FORK_KEYS, candidates, at)?);
            }
            Ok(reader)
        })?;
        let mut origins = ownership.map(|o| o.origins.clone()).unwrap_or_default();
        let (attempt, revision) = (self.projection, self.revision);
        while at < end {
            cancel.check()?;
            let control = cancel.clone();
            let (next, returned, versions, rows) = a.read(move |tx| {
                let mut at=at;
                let start=std::time::Instant::now();
                let mut rows=Vec::new();
                loop {
                control.check()?;
                let (first, entries) =
                    pages::in_snapshot::<OutlineEntry>(tx, &reader.version, OUTLINE, at)?;
                let next = end.min(first + entries.len() as u64);
                let entries = entries
                    .into_iter()
                    .skip((at - first) as usize)
                    .take((next - at) as usize)
                    .collect::<Vec<_>>();
                let mut copied = vec![false; entries.len()];
                for origin in &origins {
                    let mut n = at;
                    while n < next.min(origin.records) {
                        let (base, page) =
                            pages::in_snapshot::<OutlineEntry>(tx, &origin.version, OUTLINE, n)?;
                        for old in page
                            .into_iter()
                            .skip((n - base) as usize)
                            .take((next.min(origin.records) - n) as usize)
                        {
                            let i = (n - at) as usize;
                            copied[i] |= old.id.is_some() && old.id == entries[i].id;
                            n += 1;
                        }
                    }
                }
                let mut refs = std::collections::BTreeMap::<u64, Vec<_>>::new();
                if references {
                    tx.for_each(
                        "SELECT r.ordinal,r.reference_key,r.display_name,r.display_kind,o.reason FROM ah_event_references r LEFT JOIN ah_reference_outcomes o ON o.parent_revision=?1 AND o.reference_key=r.reference_key WHERE r.projection_id=?2 AND r.ordinal>=?3 AND r.ordinal<?4",
                        params![revision, attempt, at as i64, next as i64],
                        |r| {
                            refs.entry(r.get::<i64>(0)? as u64).or_default().push((
                                r.get(1)?,
                                r.get(2)?,
                                r.get(3)?,
                                r.get(4)?,
                            ));
                            Ok(())
                        },
                    )?;
                }

                for (entry, copied) in entries.into_iter().zip(copied) {
                    let n = entry.locator.ordinal.0;
                    if entry.locator.coverage != RecordCoverage::Object {
                        continue;
                    }
                    let (obs, prompt, sample) = reader.at(tx, n)?;
                    rows.push(Physical {
                        entry,
                        obs,
                        prompt,
                        sample,
                        copied,
                        fork_key: match &mut reader.fork_keys {
                            Some(keys) => keys.at(tx, &reader.version, n)?,
                            None => None,
                        },
                        refs: refs.remove(&n).unwrap_or_default(),
                    });
                }
                at=next;
                if at>=end || rows.len()>=2048 || start.elapsed().as_millis()>=40 {break;}
                }
                Ok((at,reader,origins,rows))
            })?;
            at = next;
            reader = returned;
            origins = versions;
            for row in rows {
                cancel.check()?;
                visit(row)?;
            }
        }
        Ok(())
    }
    /// The rows of each worker Devin keeps inside this conversation, by physical ordinal.
    /// A worker is the line from its head (`relation.subagent_heads`) back to the task it
    /// was given (`subagent_task`), or to the line's first row when no task row is there.
    /// Only the outline is read: ids and parents, no observations.
    pub(crate) fn workers(
        &self,
        a: &Archive,
        heads: &std::collections::BTreeMap<String, String>,
        cancel: &CancelToken,
    ) -> crate::Result<std::collections::HashMap<u64, String>> {
        let mut nodes = std::collections::HashMap::<String, (u64, Option<String>, bool)>::new();
        let job = JobControl { cancel: cancel.clone(), ..Default::default() };
        let mut end = self.records;
        while end > 0 {
            cancel.check()?;
            let (base, page) = pages::load::<OutlineEntry>(a, &self.owner, OUTLINE, end - 1, &job)?;
            for entry in page.into_iter().take((end - base) as usize) {
                if let Some(id) = entry.id {
                    let task = entry.kind == "subagent_task";
                    nodes.insert(id, (entry.locator.ordinal.0, entry.parent, task));
                }
            }
            end = base;
        }
        let mut owners = std::collections::HashMap::new();
        for (agent, head) in heads {
            let mut at = Some(head.as_str());
            while let Some((ordinal, parent, task)) = at.and_then(|id| nodes.get(id)) {
                // A row already claimed ends the walk: another worker's, or a loop.
                if owners.contains_key(ordinal) {
                    break;
                }
                owners.insert(*ordinal, agent.clone());
                if *task {
                    break;
                }
                at = parent.as_deref();
            }
        }
        Ok(owners)
    }
    pub(crate) fn variants(
        &self,
        a: &Archive,
        mut emit: impl FnMut(i64, String, Option<String>, i64) -> vault_store::Result<()>,
        cancel: &CancelToken,
    ) -> crate::Result<()> {
        let mut latest = std::collections::HashMap::<String, i64>::new();
        let mut end = self.records;
        while end > 0 {
            cancel.check()?;
            let (base, page) = pages::load::<OutlineEntry>(
                a,
                &self.owner,
                OUTLINE,
                end - 1,
                &JobControl { cancel: cancel.clone(), ..Default::default() },
            )?;
            for entry in page.into_iter().take((end - base) as usize).rev() {
                let Some(id) = entry.id else { continue };
                if entry.kind == "session" {
                    continue;
                }
                let n = entry.locator.ordinal.0 as i64;
                let tip = latest.remove(&id).unwrap_or(n);
                if let Some(parent) = &entry.parent {
                    latest.entry(parent.clone()).and_modify(|v| *v = (*v).max(tip)).or_insert(tip);
                }
                if entry.role.as_deref() == Some("user") {
                    emit(n, id, entry.parent, tip)?;
                }
            }
            end = base;
        }
        Ok(())
    }
}

/// A continuation starts at the latest physical sample strictly inside the inherited prefix.
pub(crate) fn initial_counter(
    tx: &Session<'_>,
    publication: &str,
    m: &SourceMember,
) -> vault_store::Result<crate::read_model::usage::Counter> {
    use crate::read_model::usage::Counter;
    if m.relation.base_native_id.is_none() {
        return Ok(Counter { from_start: true, reasoning: Some(0), ..Default::default() });
    }
    let segments = tx.query("SELECT version,records FROM ah_reader_line WHERE publication=?1 AND branch=?2 AND source<>?2 ORDER BY first_rank DESC", params![publication, m.source_id.as_str()], |r| {
        Ok((r.get::<String>(0)?, r.get::<i64>(1)? as u64))
    })?;
    for (owner, cut) in segments {
        let (_, count) = extents(tx, &owner)?;
        let cursor = Cursor::<Checkpoint>::new(tx, &owner, CHECKPOINTS, count, cut)?;
        if let Some(i) = cursor.next.checked_sub(1) {
            let (first, page) =
                pages::in_snapshot::<(u64, Checkpoint)>(tx, &owner, CHECKPOINTS, i)?;
            let sample = &page[(i - first) as usize].1;
            return Ok(Counter {
                tokens: sample.total,
                reasoning: sample.reasoning,
                from_start: false,
            });
        }
    }
    Ok(Counter::default())
}

pub(crate) fn copy_boundary(
    tx: &Session<'_>,
    owner: &str,
) -> vault_store::Result<Option<CopyBoundary>> {
    super::manifest::verify_version(tx, owner)?;
    let (facts, header) = tx.query_one(
        "SELECT fact_count,coalesce(header_ordinal,0) FROM ah_reader_version WHERE token=?1",
        [owner],
        |r| Ok((r.get::<i64>(0)? as u64, r.get::<i64>(1)? as u64)),
    )?;
    let mut cursor = Cursor::<Observations>::new(tx, owner, FACTS, facts, header)?;
    Ok(cursor.at(tx, owner, header)?.and_then(|obs| obs.copy_boundary))
}
pub(crate) fn seed_cut(tx: &Session<'_>, owner: &str) -> vault_store::Result<(i64, bool)> {
    let (count, _) = extents(tx, owner)?;
    let mut rank = 0;
    let mut after = -1;
    let mut seeded = false;
    while rank < count {
        let (first, rows) = pages::in_snapshot::<(u64, Observations)>(tx, owner, FACTS, rank)?;
        rank = first + rows.len() as u64;
        for (n, obs) in rows {
            seeded |= obs.seeded;
            if obs.end_seed {
                after = n as i64;
            }
        }
    }
    Ok((after, seeded && after < 0))
}
