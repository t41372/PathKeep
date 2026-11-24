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
    first: u64,
    chunks: u64,
}

fn call_label(part: &RecordPart) -> Option<String> {
    let args: serde_json::Value = serde_json::from_str(&part.text[part.arguments?..]).ok()?;
    for key in
        ["file_path", "path", "command", "cmd", "pattern", "query", "url", "description", "prompt"]
    {
        let field = &args[key];
        let values = match field {
            serde_json::Value::String(s) if !s.trim().is_empty() => std::slice::from_ref(field),
            serde_json::Value::Array(a) if a.iter().all(|v| v.is_string()) => a.as_slice(),
            _ => continue,
        };
        let words = values.iter().filter_map(|v| v.as_str()).flat_map(str::split_whitespace);
        let label = words
            .flat_map(|word| std::iter::once(' ').chain(word.chars()))
            .skip(1)
            .take(200)
            .collect();
        return Some(label);
    }
    None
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

/// Classifiers can settle an earlier prompt at EOF. Keep later results ordered,
/// stripping cold display bodies as soon as their classification is settled.
pub(super) struct Builder {
    classifier: Classifier,
    source: crate::archive::SourceInfo,
    supported: bool,
    possible_display: bool,
    facts: super::fact_pages::Writer,
    pending: BTreeMap<u64, (Option<DisplayRow>, super::fact_pages::Observations)>,
    ready: BTreeMap<
        u64,
        (Option<DisplayRow>, Vec<AuthoredPart>, super::fact_pages::Observations, bool),
    >,
    settled: u64,
    spans: Buffer,
    chunks: Buffer,
    display: Buffer,
}
impl Builder {
    pub fn new(source: crate::archive::SourceInfo, possible_display: bool) -> Result<Self> {
        Ok(Self {
            possible_display,
            supported: supported(source.harness.parse()?),
            facts: super::fact_pages::Writer::new(source.relative_path.contains("/subagents/")),
            source,
            classifier: Classifier::default(),
            pending: BTreeMap::new(),
            ready: BTreeMap::new(),
            settled: 0,
            spans: Buffer::new(SPANS, TEXT_BYTES),
            chunks: Buffer::new(CONTINUATION, TEXT_BYTES),
            display: Buffer::new(AUTHORED, TEXT_BYTES),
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
    ) -> Result<()> {
        let n = loc.ordinal.0;
        let facts = event
            .as_ref()
            .map(|r| self.facts.extract(archive, owner, &self.source.harness, &r.event))
            .transpose()?
            .unwrap_or_default();
        let display = if self.possible_display && loc.frame.is_some() {
            let parts = event.as_mut().map(|e| std::mem::take(&mut e.parts)).unwrap_or_default();
            let mut row = DisplayRow::from_event(&self.source.id, &loc, event, TEXT_BYTES, true);
            row.parts = parts;
            row.truncated |=
                loc.coverage != RecordCoverage::Object && loc.length > TEXT_BYTES as u64;
            Some(row)
        } else {
            None
        };
        self.pending.insert(n, (display, facts));
        if self.supported {
            let mut emitted = Vec::new();
            self.classifier.record(loc, ctx, value, &self.source.relative_path, &mut |row| {
                emitted.push(row);
                Ok(())
            })?;
            for row in emitted {
                self.settle(row.locator.ordinal.0, row.parts, row.media_only_prompt)?;
            }
        } else {
            self.settle(n, vec![], false)?;
        }
        self.write_ready(archive, owner)
    }

    fn settle(&mut self, n: u64, parts: Vec<AuthoredPart>, media_only: bool) -> Result<()> {
        let (display, facts) = self.pending.remove(&n).ok_or(Error::ReaderRebuildRequired)?;
        let display = display.map(|row| classify_display(row, &parts));
        let has_user = parts.iter().any(|p| {
            p.class == AuthoredClass::User
                && p.text.as_deref().is_some_and(|s| !s.trim().is_empty())
        });
        let prompt = facts.facts.prompt_like && (!self.supported || has_user || media_only);
        if display.is_some()
            || facts != super::fact_pages::Observations::default()
            || parts.iter().any(|p| p.text.as_ref().is_some_and(|s| !s.is_empty()))
        {
            self.ready.insert(n, (display, parts, facts, prompt));
        }
        self.settled += 1;
        Ok(())
    }

    fn write_ready(&mut self, archive: &Archive, owner: &str) -> Result<()> {
        let frontier = self.pending.first_key_value().map_or(u64::MAX, |(n, _)| *n);
        while let Some((&n, _)) = self.ready.first_key_value() {
            if n >= frontier {
                break;
            }
            let (_, (row, parts, facts, prompt)) =
                self.ready.pop_first().expect("first key exists");
            if let Some(row) = row {
                self.display.push(archive, owner, &row)?;
            }
            let first_span = self.spans.len();
            for (position, part) in parts.into_iter().enumerate() {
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
    ) -> Result<u64> {
        let mut emitted = Vec::new();
        self.classifier.finish(complete, &mut |row| {
            emitted.push(row);
            Ok(())
        })?;
        for row in emitted {
            self.settle(row.locator.ordinal.0, row.parts, row.media_only_prompt)?;
        }
        self.write_ready(archive, owner)?;
        if self.settled != count || giant && self.display.len() != count {
            return Err(Error::ReaderRebuildRequired);
        }
        self.spans.flush(archive, owner)?;
        self.chunks.flush(archive, owner)?;
        if giant {
            self.display.flush(archive, owner)?;
        } else if self.display.len() > 0 {
            archive.discard_private_display(owner)?;
        }
        self.facts.finish(archive, owner)?;
        Ok(self.spans.len())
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

    /// Walk sparse spans in native order, rebuilding continuations only for requested records.
    pub(crate) fn visit_authored_spans(
        &self,
        owner: &str,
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
            for mut span in page {
                if let Some(ordinals) = wanted {
                    if ordinals.last().is_none_or(|n| span.ordinal as i64 > *n) {
                        return Ok(());
                    }
                    if ordinals.binary_search(&(span.ordinal as i64)).is_err() {
                        continue;
                    }
                }
                let end =
                    span.first.checked_add(span.chunks).ok_or(Error::ReaderRebuildRequired)?;
                let mut pos = span.first;
                while pos < end {
                    let (first, chunks) =
                        pages::load::<String>(self, owner, CONTINUATION, pos, job)?;
                    for chunk in
                        chunks.into_iter().skip((pos - first) as usize).take((end - pos) as usize)
                    {
                        span.text.push_str(&chunk);
                        pos += 1;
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
