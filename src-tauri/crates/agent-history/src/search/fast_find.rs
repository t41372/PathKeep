//! Match settled authored spans at their verified display coordinates. A mixed
//! part can supply an early lexical hit only when its entire snippet is known.
use super::{
    delivery::{AFTER, BEFORE, Delivery, Group},
    evidence::FindLine,
    expression::display_part,
    occurrences::Region,
    schema::EventSource,
    stream::Scan,
};
use crate::{
    Result,
    read_model::{
        JobControl, PartKind,
        publication::authored::{DisplaySpan, FindAddress},
    },
};
use std::ops::Range;

struct Mapped {
    location: DisplaySpan,
    text: String,
}
fn exact_context(text: &str, range: &Range<usize>, loc: DisplaySpan) -> bool {
    // snippet() keeps 36 characters before and 60 after a hit. When a cold
    // neighbour exists the extra character proves the ellipsis is present.
    (loc.offset == 0 || text[..range.start].chars().rev().nth(BEFORE).is_some())
        && (loc.offset + text.len() == loc.bytes || text[range.end..].chars().nth(AFTER).is_some())
}

impl Scan<'_> {
    pub(super) fn authored_source(
        &self,
        source: &EventSource,
        leaf: Option<u64>,
        group: &mut Group,
        path: &[&str],
        out: &mut Delivery,
    ) -> Result<()> {
        let (a, expr, roles, cancel) = (self.archive, self.expr, self.roles, self.cancel);
        let job = JobControl { cancel: cancel.clone(), ..Default::default() };
        let mut line = FindLine::new(a, source, leaf)?;
        let mut addresses = FindAddress::default();
        let mut locations = Vec::new();
        let mut parts = Vec::new();
        let mut consume = |n: u64, spans: &mut Vec<Mapped>| -> Result<()> {
            cancel.check()?;
            spans.sort_unstable_by_key(|p| (p.location.part, p.location.offset));
            out.occurrences.remember(
                source.projection_id,
                n as i64,
                spans.iter().map(|s| Region { location: s.location, length: s.text.len() }),
            );
            // Tool evidence can invalidate a negative clause.
            if !expr.body.plan.excluded.is_empty() {
                spans.clear();
                return Ok(());
            }
            for span in spans.drain(..) {
                let loc = span.location;
                let whole = loc.offset == 0 && loc.bytes == span.text.len();
                // Regex engines can choose a different (earlier, overlapping) match
                // with more input. Markdown also needs the complete part to render.
                if !whole && (expr.body.needs_whole() || loc.kind == PartKind::Text && !loc.user) {
                    continue;
                }
                let part = display_part(loc.kind, loc.user, span.text);
                if part.role.is_none_or(|r| roles.contains(&r)) {
                    locations.push((loc, whole));
                    parts.push(part);
                }
            }
            let mut admitted = None;
            let readable =
                parts.iter().enumerate().map(|(i, p)| (i, p.text.as_str())).collect::<Vec<_>>();
            // Resolve the physical address lazily, once per matching record.
            let mut id = None;
            let matches = expr.body.matches(&readable, cancel)?;
            for (occurrence, m) in matches.iter().enumerate() {
                let i = m.part;
                let range = m.range.clone();
                let (loc, whole) = locations[i];
                if !whole && !exact_context(&parts[i].text, &range, loc) {
                    continue;
                }
                if admitted.is_none() {
                    let (native, rank) =
                        addresses.at(a, &source.version, n, line.needs_visible(), &job)?;
                    id = native;
                    admitted = Some(line.includes(a, source, n, rank, &job)?);
                }
                if admitted == Some(true) {
                    out.record(
                        group,
                        source,
                        path,
                        super::delivery::RecordHit {
                            ordinal: n as i64,
                            native_id: id.as_deref(),
                            part: &parts[i],
                            index: loc.part,
                            offset: loc.offset,
                            range,
                            occurrence,
                            record_occurrence: occurrence,
                            exact: m.exact,
                            matches: &matches,
                        },
                    )?;
                }
            }
            parts.clear();
            locations.clear();
            out.progress(Some(group))
        };
        let mut pending = Vec::new();
        let mut ordinal = 0;
        a.visit_span_pages(&source.version, source.end, None, &job, |span| {
            let Some(location) = span.display else { return Ok(()) };
            if ordinal != span.ordinal && !pending.is_empty() {
                consume(ordinal, &mut pending)?;
            }
            ordinal = span.ordinal;
            pending.push(Mapped { location, text: span.text });
            Ok(())
        })?;
        if !pending.is_empty() {
            consume(ordinal, &mut pending)?;
        }
        Ok(())
    }
}
