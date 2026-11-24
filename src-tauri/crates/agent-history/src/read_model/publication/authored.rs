//! Stores eligible spans once and keeps their native and display positions together.
//! Evidence decoding and authorship decisions belong to the scanner and classifier.
use super::{
    pages::{Buffer, TEXT_BYTES},
    *,
};
use crate::{
    Archive, ParseContext,
    adapters::interpretation::{AuthoredClass, AuthoredPart, Classifier, supported},
    archive::ProjectionAttempt,
};
use std::collections::BTreeMap;

/// A matching display part owns the prefix. Other spans own theirs inline. Text
/// beyond the row budget occupies consecutive continuation ranks.
#[derive(Clone, Serialize, Deserialize)]
struct Span {
    class: AuthoredClass,
    block: usize,
    position: usize,
    prefix: Prefix,
    first: u64,
    chunks: u64,
}

#[derive(Clone, Serialize, Deserialize)]
enum Prefix {
    Display(usize),
    Inline(String),
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Record {
    pub row: DisplayRow,
    spans: Vec<Span>,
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

impl Record {
    fn classify(
        mut row: DisplayRow,
        classified: Vec<AuthoredPart>,
        chunks: &mut Buffer,
        archive: &Archive,
        owner: &str,
    ) -> Result<Self> {
        let mut candidates = BTreeMap::new();
        let mut remaining = TEXT_BYTES;
        for (i, part) in row.parts.iter_mut().enumerate() {
            let bytes = part.text.len();
            let shown = parts::prefix_len(&part.text, remaining);
            remaining -= shown;
            row.truncated |= shown < bytes;
            if let Some(block) = part.block
                && matches!(part.kind, PartKind::Text | PartKind::Thinking | PartKind::CallInput)
            {
                candidates.insert(block, (i, shown));
            }
            let label = if part.kind == PartKind::CallInput { call_label(part) } else { None };
            part.omitted = Some(parts::Omitted { bytes: bytes as u64, label });
        }
        let mut spans = Vec::new();
        for (position, native) in classified.into_iter().enumerate() {
            use AuthoredClass::*;
            let Some(text) = native.text else { continue };
            let kind = match native.class {
                User | Agent => PartKind::Text,
                Thinking => PartKind::Thinking,
                Cold | Unread => continue,
            };
            let mut rest = text.as_str();
            let mut matched = None;
            if let Some(&(index, shown)) = candidates.get(&native.number) {
                let part = &mut row.parts[index];
                let user_command = part.kind == PartKind::CallInput
                    && native.class == User
                    && part.arguments.is_none();
                if (part.kind == kind || user_command) && part.text == text {
                    candidates.remove(&native.number);
                    let (prefix, tail) = text.split_at(shown);
                    part.text = prefix.to_owned();
                    part.omitted = None;
                    matched = Some(index);
                    rest = tail;
                }
            }
            let prefix = match matched {
                Some(index) => Prefix::Display(index),
                None => {
                    let shown = parts::prefix_len(rest, remaining);
                    let (prefix, tail) = rest.split_at(shown);
                    remaining -= shown;
                    rest = tail;
                    Prefix::Inline(prefix.into())
                }
            };
            let first = chunks.len();
            while !rest.is_empty() {
                let end = parts::prefix_len(rest, TEXT_BYTES);
                let (piece, tail) = rest.split_at(end);
                chunks.push(archive, owner, &piece)?;
                rest = tail;
            }
            spans.push(Span {
                class: native.class,
                block: native.number,
                position,
                prefix,
                first,
                chunks: chunks.len() - first,
            });
        }
        for part in &mut row.parts {
            if part.omitted.is_some() {
                part.text = String::new();
            }
        }
        Ok(Self { row, spans })
    }
}

impl Archive {
    pub(super) fn build_authored_pages(
        &self,
        owner: &str,
        attempt: &ProjectionAttempt,
        context: &ParseContext,
        job: &JobControl,
        count: u64,
    ) -> Result<()> {
        let mut records = Buffer::new(AUTHORED, TEXT_BYTES);
        let mut chunks = Buffer::new(CONTINUATION, TEXT_BYTES);
        let mut classifier = Classifier::default();
        let source = self.source(&attempt.source_id)?;
        let has_classifier = supported(source.harness.parse()?);
        // Only unresolved prompts keep their display text. Already classified
        // successors wait for the missing ordinal with cold bodies stripped.
        let mut pending = BTreeMap::new();
        let mut ready = BTreeMap::new();
        let mut publish = |pending: &mut BTreeMap<u64, DisplayRow>, n, parts| {
            let row = pending.remove(&n).ok_or(Error::ReaderRebuildRequired)?;
            ready.insert(n, Record::classify(row, parts, &mut chunks, self, owner)?);
            while let Some(record) = ready.remove(&records.len()) {
                records.push(self, owner, &record)?;
            }
            Ok(())
        };
        let result = self.scan_revision_admitted(
            attempt.revision_id,
            context,
            job,
            &mut |loc, ctx, value| {
                let mut event = value.map(|v| ctx.interpret(loc.ordinal, v.clone())).transpose()?;
                let parts =
                    event.as_mut().map(|e| std::mem::take(&mut e.parts)).unwrap_or_default();
                let mut row =
                    DisplayRow::from_event(&attempt.source_id, &loc, event, TEXT_BYTES, true);
                row.parts = parts;
                row.truncated |=
                    loc.coverage != RecordCoverage::Object && loc.length > TEXT_BYTES as u64;
                pending.insert(loc.ordinal.0, row);
                if !has_classifier {
                    return publish(&mut pending, loc.ordinal.0, vec![]);
                }
                classifier.record(loc, ctx, value, &source.relative_path, &mut |r| {
                    publish(&mut pending, r.locator.ordinal.0, r.parts)
                })
            },
        );
        let complete = match result {
            Ok(_) => true,
            Err(Error::NativeTransport(_) | Error::LimitExceeded(_)) => false,
            Err(e) => return Err(e),
        };
        classifier
            .finish(complete, &mut |r| publish(&mut pending, r.locator.ordinal.0, r.parts))?;
        if records.len() != count {
            return Err(Error::ReaderRebuildRequired);
        }
        records.flush(self, owner)?;
        chunks.flush(self, owner)
    }
}

#[cfg(test)]
#[path = "authored_tests.rs"]
mod tests;
