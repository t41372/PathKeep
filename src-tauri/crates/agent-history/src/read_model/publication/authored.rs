//! Writes sparse spans in ordinal order and the optional giant-frame display pages.
//! Evidence decoding and authorship decisions belong to the scanner and classifier.
use super::{
    pages::{Buffer, TEXT_BYTES},
    *,
};
use crate::{
    Archive,
    adapters::interpretation::{AuthoredClass, AuthoredPart, Classifier, supported},
};
use std::collections::BTreeMap;

/// Rank in this family is dense. The native ordinal can skip any number of cold records.
#[derive(Serialize, Deserialize)]
pub(crate) struct Span {
    pub ordinal: u64,
    pub class: AuthoredClass,
    pub(super) block: usize,
    pub position: usize,
    pub text: String,
    pub display: Option<DisplaySpan>,
    first: u64,
    chunks: u64,
}

/// Raw display coordinates. The find matcher renders whole assistant Markdown
/// parts before matching, just as it does when replaying evidence.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct DisplaySpan {
    pub part: usize,
    pub offset: usize,
    pub bytes: usize,
    pub kind: PartKind,
    pub user: bool,
}

struct Pending {
    row: Option<DisplayRow>,
    parts: Vec<RecordPart>,
    user: bool,
    facts: super::fact_pages::Observations,
}

fn display_locations(
    parts: &[RecordPart],
    user: bool,
    spans: &[AuthoredPart],
) -> Vec<Option<DisplaySpan>> {
    let mut blocks: BTreeMap<_, _> = parts
        .iter()
        .enumerate()
        .filter(|(_, p)| p.kind != PartKind::CallResult)
        .filter_map(|(i, p)| Some((p.block?, (i, 0))))
        .collect();
    spans
        .iter()
        .map(|span| {
            let text = span.text.as_deref().filter(|s| !s.is_empty())?;
            let (index, next) = blocks.get_mut(&span.number)?;
            let part = &parts[*index];
            let tail = &part.text[*next..];
            let offset = *next + tail.find(text)?;
            // Repeated substrings in a mixed block cannot identify which one was authored.
            if tail.len() != text.len() && tail.rfind(text)? != offset - *next {
                return None;
            }
            *next = offset + text.len();
            Some(DisplaySpan {
                part: *index,
                offset,
                bytes: part.text.len(),
                kind: part.kind,
                user,
            })
        })
        .collect()
}

fn call_label(part: &RecordPart) -> Option<String> {
    let start = part.arguments?;
    let input = &part.text[start..];
    let Some(args) =
        serde_json::from_str::<serde_json::Value>(input).ok().filter(|a| a.is_object())
    else {
        // These two keep their one argument as it is: a command's script is what `command`
        // holds elsewhere, a tool search's text is what `query` holds.
        let name = part.text[..start].strip_suffix('\n')?;
        let unwrapped = matches!(name, crate::chats::operations::COMMAND | "tool_search");
        return (unwrapped && !input.trim().is_empty()).then(|| label(input.split_whitespace()));
    };
    for key in
        ["file_path", "path", "command", "cmd", "pattern", "query", "url", "description", "prompt"]
    {
        let field = &args[key];
        let values = match field {
            serde_json::Value::String(s) if !s.trim().is_empty() => std::slice::from_ref(field),
            serde_json::Value::Array(a) if a.iter().all(|v| v.is_string()) => a.as_slice(),
            _ => continue,
        };
        return Some(label(
            values.iter().filter_map(|v| v.as_str()).flat_map(str::split_whitespace),
        ));
    }
    None
}

/// One line of at most 200 characters, whitespace folded.
fn label<'a>(words: impl Iterator<Item = &'a str>) -> String {
    words.flat_map(|word| std::iter::once(' ').chain(word.chars())).skip(1).take(200).collect()
}

fn classify_display(mut row: DisplayRow, classified: &[AuthoredPart]) -> DisplayRow {
    let mut candidates = BTreeMap::new();
    let mut remaining = TEXT_BYTES;
    for (index, part) in row.parts.iter_mut().enumerate() {
        let bytes = part.text.len();
        let shown = parts::prefix_len(&part.text, remaining);
        remaining -= shown;
        row.truncated |= shown < bytes;
        if let Some(block) = part.block
            && part.kind != PartKind::CallResult
        {
            candidates.insert(block, (index, shown));
        }
        part.omitted = Some(parts::Omitted { bytes: bytes as u64, label: call_label(part) });
    }
    for native in classified {
        let Some(text) = &native.text else { continue };
        let Some(&(index, shown)) = candidates.get(&native.number) else { continue };
        let part = &mut row.parts[index];
        let agrees = match native.class {
            AuthoredClass::User => {
                part.kind == PartKind::Text
                    || part.kind == PartKind::CallInput && part.arguments.is_none()
            }
            AuthoredClass::Agent => part.kind == PartKind::Text,
            AuthoredClass::Thinking => part.kind == PartKind::Thinking,
            _ => false,
        };
        if agrees && part.text == *text {
            candidates.remove(&native.number);
            part.text = text[..shown].into();
            part.omitted = None;
        }
    }
    for part in &mut row.parts {
        if part.omitted.is_some() {
            part.text = String::new();
        }
    }
    row
}

struct Settled {
    row: Option<DisplayRow>,
    parts: Vec<(AuthoredPart, Option<DisplaySpan>)>,
    facts: super::fact_pages::Observations,
    prompt: bool,
}

/// Classifiers can settle an earlier prompt at EOF. Keep later results ordered,
/// stripping cold display bodies as soon as their classification is settled.
pub(super) struct Builder {
    classifier: Classifier,
    source: crate::archive::SourceInfo,
    supported: bool,
    pub(super) sqlite_transcript: bool,
    possible_display: bool,
    facts: super::fact_pages::Writer,
    pending: BTreeMap<u64, Pending>,
    ready: BTreeMap<u64, Settled>,
    settled: u64,
    spans: Buffer,
    chunks: Buffer,
    display: Buffer,
}
impl Builder {
    pub fn new(
        source: crate::archive::SourceInfo,
        possible_display: bool,
        batch: &super::pages::PageBatch,
    ) -> Result<Self> {
        Ok(Self {
            possible_display,
            supported: supported(source.harness.parse()?),
            sqlite_transcript: crate::adapters::adapter(source.harness.parse()?)
                .sqlite_transcript(&source.relative_path)
                .is_some(),
            facts: super::fact_pages::Writer::new(
                source.relative_path.contains("/subagents/"),
                batch,
            ),
            source,
            classifier: Classifier::default(),
            pending: BTreeMap::new(),
            ready: BTreeMap::new(),
            settled: 0,
            spans: batch.buffer(SPANS, TEXT_BYTES),
            chunks: batch.buffer(CONTINUATION, TEXT_BYTES),
            display: if batch.captures() {
                batch.buffer(AUTHORED, TEXT_BYTES)
            } else {
                Buffer::new(AUTHORED, TEXT_BYTES)
            },
        })
    }
    pub fn record(
        &mut self,
        archive: &Archive,
        owner: &str,
        loc: RecordLocator,
        ctx: &RecordContext,
        value: Option<&serde_json::Value>,
        mut event: Option<InterpretedRecord>,
        replay: Option<&mut crate::adapters::interpretation::Replay<'_>>,
    ) -> Result<()> {
        let n = loc.ordinal.0;
        let facts = event
            .as_ref()
            .map(|r| {
                self.facts.extract(
                    archive,
                    owner,
                    &self.source.harness,
                    &r.event,
                    self.sqlite_transcript,
                )
            })
            .transpose()?
            .unwrap_or_default();
        let user = event.as_ref().is_some_and(|r| r.event.role.as_deref() == Some("user"));
        let parts = event.as_mut().map(|e| std::mem::take(&mut e.parts)).unwrap_or_default();
        // SQLite step locators address the original blob cell. The event already carries its
        // decoded fields, so the authorship pass need not decode large media a second time.
        let decoded = if self.sqlite_transcript {
            event.as_mut().map(|record| std::mem::take(&mut record.event.payload))
        } else {
            None
        };
        let value = decoded.as_ref().or(value);
        let display = if self.possible_display && loc.frame.is_some() {
            let mut row = DisplayRow::from_event(&self.source.id, &loc, event, TEXT_BYTES, true);
            row.truncated |=
                loc.coverage != RecordCoverage::Object && loc.length > TEXT_BYTES as u64;
            Some(row)
        } else {
            None
        };
        self.pending.insert(n, Pending { row: display, parts, user, facts });
        let Some(replay) = replay else { return Ok(()) };
        if self.supported {
            let mut emitted = Vec::new();
            self.classifier.record_with_replay(
                loc,
                ctx,
                value,
                &self.source.relative_path,
                replay,
                &mut |row| {
                    emitted.push(row);
                    Ok(())
                },
            )?;
            for row in emitted {
                self.settle_classified(row)?;
            }
        } else {
            self.settle(n, vec![], false, false)?;
        }
        self.write_ready(archive, owner)
    }

    pub(super) fn settle_classified(
        &mut self,
        row: crate::adapters::interpretation::RecordInterpretation,
    ) -> Result<()> {
        let n = row.locator.ordinal.0;
        if let Some((original, inline_images)) = row.user_mirror {
            let pending = self.pending.get_mut(&n).ok_or(Error::ReaderRebuildRequired)?;
            pending.facts.mirror_of = Some(original);
            let mut index = 0;
            pending.facts.images.retain(|_| {
                let keep = inline_images.binary_search(&index).is_ok();
                index += 1;
                keep
            });
        }
        self.settle(n, row.parts, row.media_only_prompt, row.delivers_queued_prompt)
    }

    fn settle(
        &mut self,
        n: u64,
        parts: Vec<AuthoredPart>,
        media_only: bool,
        delivery: bool,
    ) -> Result<()> {
        let pending = self.pending.remove(&n).ok_or(Error::ReaderRebuildRequired)?;
        let locations = display_locations(&pending.parts, pending.user, &parts);
        let mut facts = pending.facts;
        let display = pending.row.map(|mut row| {
            row.parts = pending.parts;
            if facts.facts.queued_message {
                let text = row.parts.first().map(|p| p.text.clone());
                classify_display(
                    row,
                    &[AuthoredPart { number: 0, class: AuthoredClass::User, text }],
                )
            } else {
                classify_display(row, &parts)
            }
        });
        let has_user = parts.iter().any(|p| {
            p.class == AuthoredClass::User
                && p.text.as_deref().is_some_and(|s| !s.trim().is_empty())
        });
        let prompt =
            !delivery && facts.facts.prompt_like && (!self.supported || has_user || media_only);
        if prompt && self.source.harness == "codex" {
            // Equal visible text can belong to an injected block and a real UI
            // prompt. Only the classified prompt is authoritative here.
            facts.mirror_of = None;
        }
        if display.is_some()
            || facts != super::fact_pages::Observations::default()
            || parts.iter().any(|p| p.text.as_ref().is_some_and(|s| !s.is_empty()))
        {
            self.ready.insert(
                n,
                Settled {
                    row: display,
                    parts: parts.into_iter().zip(locations).collect(),
                    facts,
                    prompt,
                },
            );
        }
        self.settled += 1;
        Ok(())
    }

    pub(super) fn write_ready(&mut self, archive: &Archive, owner: &str) -> Result<()> {
        let frontier = self.pending.first_key_value().map_or(u64::MAX, |(n, _)| *n);
        while let Some((&n, _)) = self.ready.first_key_value() {
            if n >= frontier {
                break;
            }
            let (_, Settled { row, parts, facts, prompt }) =
                self.ready.pop_first().expect("first key exists");
            if let Some(row) = row {
                self.display.push(archive, owner, &row)?;
            }
            let first_span = self.spans.len();
            for (position, (part, display)) in parts.into_iter().enumerate() {
                let Some(text) = part.text.filter(|s| !s.is_empty()) else { continue };
                if !matches!(
                    part.class,
                    AuthoredClass::User | AuthoredClass::Agent | AuthoredClass::Thinking
                ) {
                    continue;
                }
                let (prefix, mut tail) = text.split_at(parts::prefix_len(&text, TEXT_BYTES));
                let first = self.chunks.len();
                while !tail.is_empty() {
                    let (piece, remaining) = tail.split_at(parts::prefix_len(tail, TEXT_BYTES));
                    self.chunks.push(archive, owner, &piece)?;
                    tail = remaining;
                }
                self.spans.push(
                    archive,
                    owner,
                    &Span {
                        ordinal: n,
                        class: part.class,
                        block: part.number,
                        position,
                        display,
                        text: prefix.into(),
                        first,
                        chunks: self.chunks.len() - first,
                    },
                )?;
            }
            self.facts.write(archive, owner, n, facts, prompt, first_span, self.spans.len())?;
        }
        Ok(())
    }
    pub fn finish(
        mut self,
        archive: &Archive,
        owner: &str,
        complete: bool,
        giant: bool,
        count: u64,
    ) -> Result<(u64, i64, i64)> {
        let mut emitted = Vec::new();
        self.classifier.finish(complete, &mut |row| {
            emitted.push(row);
            Ok(())
        })?;
        for row in emitted {
            self.settle_classified(row)?;
        }
        self.write_ready(archive, owner)?;
        if self.settled != count || giant && self.display.len() != count {
            return Err(Error::ReaderRebuildRequired);
        }
        self.spans.flush(archive, owner)?;
        self.chunks.flush(archive, owner)?;
        if giant {
            self.display.flush(archive, owner)?;
        } else if self.display.len() > 0 && !owner.is_empty() {
            archive.discard_private_display(owner)?;
        }
        let (facts, checkpoints) = self.facts.finish(archive, owner, count)?;
        Ok((self.spans.len(), facts, checkpoints))
    }
}

/// An Antigravity subagent's input steps are what its coordinator sent: like a Claude subagent's
/// assignment, they are not the person's words and not searchable text. Whether a body is a
/// subagent shows only in tables after its steps, so the spans keep their class and every reader
/// of authored text asks this instead. The search index, its checks, Ask and the semantic
/// passages have to agree: a hit the index holds and the check leaves out cannot be shown.
pub(crate) fn assigned_input(
    s: &vault_store::Session<'_>,
    owner: &str,
) -> vault_store::Result<bool> {
    s.query_one(
        "SELECT EXISTS(SELECT 1 FROM ah_reader_version v
         CROSS JOIN ah_sessions s ON s.id=v.source
         WHERE v.token=?1 AND s.harness='antigravity' AND s.parent_session_id IS NOT NULL)",
        [owner],
        |r| Ok(r.get::<i64>(0)? != 0),
    )
}

/// Read a bounded prefix for each index source. Large sources resume at the next rank.
pub(crate) fn index_spans(
    tx: &vault_store::Session<'_>,
    owner: &str,
    remaining: &mut usize,
) -> vault_store::Result<SpanBatch> {
    manifest::verify_version(tx, owner)?;
    let count = tx.query_one(
        "SELECT span_count FROM ah_reader_version WHERE token=?1 AND renderer=?2",
        vault_store::params![owner, RENDERER],
        |r| Ok(r.get::<i64>(0)? as u64),
    )?;
    let assigned = assigned_input(tx, owner)?;
    SpanBatch::load(tx, owner, 0, count, assigned, remaining)
}

pub(crate) struct SpanBatch {
    spans: Vec<Span>,
    next: u64,
    count: u64,
    assigned: bool,
}

impl SpanBatch {
    fn load(
        tx: &vault_store::Session<'_>,
        owner: &str,
        mut rank: u64,
        count: u64,
        assigned: bool,
        remaining: &mut usize,
    ) -> vault_store::Result<Self> {
        let mut spans = Vec::new();
        while rank < count && *remaining != 0 {
            let (first, page) = pages::in_snapshot::<Span>(tx, owner, SPANS, rank)?;
            if first != rank || page.is_empty() {
                return Err(crate::query::operation(Error::ReaderRebuildRequired));
            }
            let size =
                page.iter().map(|s| s.text.len() + std::mem::size_of::<Span>()).sum::<usize>();
            *remaining = remaining.saturating_sub(size);
            rank += page.len() as u64;
            if rank > count {
                return Err(crate::query::operation(Error::ReaderRebuildRequired));
            }
            spans.extend(page);
        }
        Ok(Self { spans, next: rank, count, assigned })
    }

    /// Continue from the first unread rank while assembling records across page boundaries.
    /// Continuations are materialized one span at a time outside the batch transaction.
    pub(crate) fn visit(
        mut self,
        archive: &Archive,
        owner: &str,
        cancel: &dyn Fn() -> bool,
        emit: &mut dyn FnMut(Span) -> Result<()>,
    ) -> Result<()> {
        let job = JobControl::default();
        loop {
            let assigned = self.assigned;
            for mut span in self.spans {
                if cancel() {
                    return Err(Error::Cancelled);
                }
                if assigned && span.class == AuthoredClass::User {
                    continue;
                }
                archive.complete_span(owner, &mut span, &job)?;
                emit(span)?;
            }
            if self.next == self.count {
                return Ok(());
            }
            let (next, count) = (self.next, self.count);
            let token = owner.to_owned();
            self = archive.store.read(DB, move |tx| {
                let mut remaining = crate::capture::WRITE_BYTES;
                Self::load(tx, &token, next, count, assigned, &mut remaining)
            })?;
        }
    }
}

impl Archive {
    fn discard_private_display(&self, owner: &str) -> Result<()> {
        use vault_store::{Priority, params};
        loop {
            let owner = owner.to_owned();
            let removed = self.store.write(DB, Priority::Batch, move |tx| {
                let pages = tx.query(
                    "SELECT rowid,hash FROM ah_reader_page WHERE owner=?1 AND family=?2 LIMIT 256",
                    params![owner, AUTHORED],
                    |r| Ok((r.get::<i64>(0)?, r.get_value(1)?)),
                )?;
                super::cleanup::delete_pieces(tx, pages)
            })?;
            if removed < 256 {
                return Ok(());
            }
        }
    }

    pub(crate) fn span_batch(&self, owner: &str, rank: u64, job: &JobControl) -> Result<Vec<Span>> {
        let (first, spans) = pages::load::<Span>(self, owner, SPANS, rank, job)?;
        Ok(spans.into_iter().skip((rank - first) as usize).collect())
    }

    pub(crate) fn complete_span(
        &self,
        owner: &str,
        span: &mut Span,
        job: &JobControl,
    ) -> Result<()> {
        let end = span.first.checked_add(span.chunks).ok_or(Error::ReaderRebuildRequired)?;
        let mut pos = span.first;
        while pos < end {
            let (first, chunks) = pages::load::<String>(self, owner, CONTINUATION, pos, job)?;
            for chunk in chunks.into_iter().skip((pos - first) as usize).take((end - pos) as usize)
            {
                span.text.push_str(&chunk);
                pos += 1;
            }
        }
        Ok(())
    }

    /// Walk sparse spans in native order, rebuilding continuations only for requested records.
    pub(crate) fn visit_authored_spans(
        &self,
        owner: &str,
        wanted: Option<&[i64]>,
        job: &JobControl,
        visit: impl FnMut(Span) -> Result<()>,
    ) -> Result<()> {
        self.visit_span_pages(owner, None, wanted, job, visit)
    }

    pub(crate) fn visit_span_pages(
        &self,
        owner: &str,
        find_end: Option<u64>,
        wanted: Option<&[i64]>,
        job: &JobControl,
        mut visit: impl FnMut(Span) -> Result<()>,
    ) -> Result<()> {
        let token = owner.to_owned();
        let assigned = self.store.read(DB, move |s| assigned_input(s, &token))?;
        self.visit_span_headers(owner, find_end, wanted, job, |mut span| {
            if assigned && span.class == AuthoredClass::User {
                return Ok(());
            }
            self.complete_span(owner, &mut span, job)?;
            visit(span)
        })
    }

    /// Use the published authorship decision when rendering legacy slots inside
    /// labeled messages. Other records need no lookup. Block numbers fit in the
    /// span headers, even when a long text has separately stored continuations.
    pub(crate) fn filter_fallback_parts<'a>(
        &self,
        owner: &str,
        rows: impl Iterator<Item = (u64, &'a mut Vec<RecordPart>)>,
        job: &JobControl,
    ) -> Result<()> {
        let mixed: Vec<_> =
            rows.filter(|(_, parts)| parts.iter().any(|p| p.needs_user_span)).collect();
        if mixed.is_empty() {
            return Ok(());
        }
        let mut wanted: Vec<_> = mixed.iter().map(|(n, _)| *n as i64).collect();
        wanted.sort_unstable();
        let mut authored = std::collections::BTreeSet::new();
        self.visit_span_headers(owner, None, Some(&wanted), job, |span| {
            if span.class == AuthoredClass::User {
                authored.insert((span.ordinal, span.block));
            }
            Ok(())
        })?;
        for (n, parts) in mixed {
            parts.retain(|p| {
                !p.needs_user_span || p.block.is_some_and(|b| authored.contains(&(n, b)))
            });
        }
        Ok(())
    }

    fn visit_span_headers(
        &self,
        owner: &str,
        find_end: Option<u64>,
        wanted: Option<&[i64]>,
        job: &JobControl,
        mut visit: impl FnMut(Span) -> Result<()>,
    ) -> Result<()> {
        let token = owner.to_owned();
        let count = self.store.read(DB, move |s| {
            manifest::verify_version(s, &token)?;
            s.query_one(
                "SELECT span_count FROM ah_reader_version WHERE token=?1 AND renderer=?2",
                vault_store::params![token, RENDERER],
                |r| Ok(r.get::<i64>(0)? as u64),
            )
        })?;
        let mut rank = 0;
        while rank < count {
            let (first, page) = pages::load::<Span>(self, owner, SPANS, rank, job)?;
            if first != rank || page.is_empty() {
                return Err(Error::ReaderRebuildRequired);
            }
            rank += page.len() as u64;
            // Selective postings (and CLI hits) can start near the tail. Seek by
            // the last ordinal on each probed page, including spans across a boundary.
            if let Some(wanted) = wanted {
                let last = page.last().unwrap().ordinal as i64;
                let from = wanted.partition_point(|n| *n < page[0].ordinal as i64);
                let Some(&next) = wanted.get(from) else { break };
                if next > last {
                    let mut upper = count;
                    while rank < upper {
                        let probe = rank + (upper - rank) / 2;
                        let (base, spans) = pages::load::<Span>(self, owner, SPANS, probe, job)?;
                        if spans.last().unwrap().ordinal < next as u64 {
                            rank = base + spans.len() as u64;
                        } else {
                            upper = base;
                        }
                    }
                    continue;
                }
            }
            for span in page {
                if find_end.is_some_and(|end| span.ordinal >= end) {
                    return Ok(());
                }
                if find_end.is_some() && span.display.is_none() {
                    continue;
                }
                if let Some(ordinals) = wanted {
                    if ordinals.last().is_none_or(|n| span.ordinal as i64 > *n) {
                        return Ok(());
                    }
                    if ordinals.binary_search(&(span.ordinal as i64)).is_err() {
                        continue;
                    }
                }
                visit(span)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "authored_tests.rs"]
mod tests;

/// Resolve native IDs only for matched records. Adjacent hits share an outline page.
#[derive(Default)]
pub(crate) struct FindAddress {
    first: u64,
    page: Vec<OutlineEntry>,
    visible: super::visible::RankCursor,
}
impl FindAddress {
    pub(crate) fn at(
        &mut self,
        a: &Archive,
        owner: &str,
        n: u64,
        need_visible: bool,
        job: &JobControl,
    ) -> Result<(Option<String>, Option<u64>)> {
        if !(self.first..self.first + self.page.len() as u64).contains(&n) {
            (self.first, self.page) = pages::load(a, owner, OUTLINE, n, job)?;
        }
        let id = self.page[(n - self.first) as usize].id.clone();
        let rank = if need_visible {
            let mut cursor = std::mem::take(&mut self.visible);
            let owner = owner.to_owned();
            let (returned, rank) = a.store.read(DB, move |tx| {
                let rank = cursor.at(tx, &owner, n)?;
                Ok((cursor, rank))
            })?;
            self.visible = returned;
            rank
        } else {
            None
        };
        Ok((id, rank))
    }
}
