//! Counts and backpressure for one ordered result stream. A Records group is an upsert;
//! find passes identify repeats by display position, including matches in collapsed parts.
use super::{
    catalog::Card,
    expression::{Match, Part},
};
use crate::{Result, read_model::PartKind};
use serde_json::{Value, json};
use std::{
    ops::Range,
    time::{Duration, Instant},
};

pub(super) type Sink<'a> = dyn FnMut(&str, Value) -> Result<()> + 'a;
pub(super) struct Group<'a> {
    pub card: &'a Card,
    pub hits: u64,
    pub title_hit: bool,
    pub proof: super::rank::Proof,
    pub member: u64,
    pub source: u64,
    snippets: Vec<Value>,
    exact: usize,
    title_ranges: Vec<[usize; 2]>,
}
impl<'a> Group<'a> {
    pub fn new(card: &'a Card) -> Self {
        Self {
            card,
            hits: 0,
            title_hit: false,
            proof: Default::default(),
            member: 0,
            source: 0,
            snippets: vec![],
            exact: 0,
            title_ranges: vec![],
        }
    }
    pub fn needs_preview(&self, exact: bool) -> bool {
        if exact { self.exact < SNIPPETS } else { self.snippets.len() < SNIPPETS }
    }
    /// Reserve slots for exact records before considering weaker previews.
    /// The sparse reader expects its ordinals in source order.
    pub fn wanted(&self, records: &[super::candidates::Preview]) -> Vec<i64> {
        let mut wanted = Vec::with_capacity(SNIPPETS);
        let mut exact = self.exact;
        let mut shown = self.snippets.len();
        for strong in [true, false] {
            for p in records.iter().filter(|p| p.exact == strong) {
                if (strong && exact == SNIPPETS) || (!strong && shown >= SNIPPETS) {
                    break;
                }
                wanted.push(p.ordinal);
                exact += usize::from(strong);
                shown += 1;
            }
        }
        wanted.sort_unstable();
        wanted
    }
    fn card(&self) -> Value {
        let mut value = self.card.fields();
        value["hits"] = self.hits.into();
        value["titleHit"] = self.title_hit.into();
        value["titleHighlights"] = json!(self.title_ranges);
        value["shownHits"] = json!(
            self.title_ranges.len()
                + self
                    .snippets
                    .iter()
                    .map(|s| s["highlights"].as_array().unwrap().len())
                    .sum::<usize>()
        );
        value["snippets"] = json!(self.snippets);
        value
    }
}

pub(super) struct RecordHit<'a> {
    pub ordinal: i64,
    pub native_id: Option<&'a str>,
    pub part: &'a Part,
    pub index: usize,
    pub offset: usize,
    pub range: Range<usize>,
    pub occurrence: usize,
    pub record_occurrence: usize,
    pub exact: bool,
    pub matches: &'a [Match],
}

pub(super) struct Delivery<'a> {
    pub find: bool,
    pub ranking: Option<super::results::Ranking>,
    pub retry: bool,
    pub occurrences: super::occurrences::Occurrences,
    pub scanned: u64,
    pub total: i64,
    pub conversations: u64,
    pub hits: u64,
    sink: &'a mut Sink<'a>,
    pending: Vec<Value>,
    since: Instant,
}
impl<'a> Delivery<'a> {
    pub fn new(find: bool, total: i64, sink: &'a mut Sink<'a>) -> Self {
        Self {
            find,
            ranking: None,
            retry: false,
            occurrences: Default::default(),
            total,
            sink,
            scanned: 0,
            conversations: 0,
            hits: 0,
            pending: Vec::new(),
            since: Instant::now(),
        }
    }
    pub fn title(
        &mut self,
        group: &mut Group,
        id: &str,
        title: &str,
        path: &[&str],
        range: Range<usize>,
        occurrence: usize,
    ) -> Result<()> {
        if path.is_empty() {
            group.title_ranges.push([range.start, range.end]);
        }
        group.title_hit = true;
        group.hits += 1;
        if self.find {
            let (text, highlight, _) = snippet(title, &range, &[], 0);
            self.push_match(
                group,
                json!({"text":text,"highlight":highlight,"range":[range.start,range.end],"role":"title","part":null,"recordOccurrence":occurrence,
                "address":null,"subagentId":id,"path":path,"fold":"subagent","position":[group.member,0,range.start]}),
            )?;
        }
        Ok(())
    }
    pub fn record(
        &mut self,
        group: &mut Group,
        source: &super::schema::EventSource,
        path: &[&str],
        hit: RecordHit,
    ) -> Result<()> {
        let exact = hit.exact;
        let number = hit.record_occurrence;
        if self.find {
            group.hits += 1;
        } else if !group.needs_preview(exact) {
            return Ok(());
        }
        let id = path.last().copied().unwrap_or(&group.card.id);
        let RecordHit {
            ordinal, native_id, part, index, offset, range, occurrence, matches, ..
        } = hit;
        let fold = match part.kind {
            PartKind::Thinking => Some("thinking"),
            PartKind::CallInput | PartKind::CallResult => Some("tool"),
            PartKind::Text => None,
        };
        let nearby = if self.find { &[][..] } else { matches };
        let (text, highlight, highlights) = snippet(&part.text, &range, nearby, index);

        let mut value = json!({"text":text,"highlight":highlight,"recordOccurrence":number,"range":[range.start+offset,range.end+offset],"role":part.role.map_or_else(||json!("tool"),|r|json!(r)),"part":self.find.then_some(index),
            "address":{"conversationId":id,"publication":source.publication,"sourceId":source.session_id,"ordinal":ordinal,"nativeId":native_id},
            "subagentId":path.last(),"path":path,"fold":fold});
        if self.find {
            value["position"] =
                json!([group.member, group.source + 1, ordinal, index, range.start + offset]);
            self.push_match(group, value)?
        } else {
            value["occurrence"] = json!(group.hits + occurrence as u64 + 1);
            value["highlights"] = json!(highlights);
            if exact {
                group.snippets.insert(group.exact, value);
                group.exact += 1;
            } else {
                group.snippets.push(value);
            }
            group.snippets.truncate(SNIPPETS);
        }
        Ok(())
    }
    fn push_match(&mut self, group: &Group, value: Value) -> Result<()> {
        self.pending.push(value);
        if self.pending.len() == 64 {
            self.flush(group.hits)?;
        }
        Ok(())
    }
    fn flush(&mut self, running: u64) -> Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let items = std::mem::take(&mut self.pending);
        if self.find {
            (self.sink)("matches", json!({"items":items,"hits":running}))
        } else {
            (self.sink)("groups", json!({"items":items}))
        }
    }
    pub fn begin_retry(&mut self) -> Result<()> {
        self.retry = true;
        self.since = Instant::now();
        self.send_matching()
    }
    pub fn spellings(&mut self, changes: &[super::Spelling]) -> Result<()> {
        (self.sink)("spellings", json!({"changes":changes}))
    }
    fn send_matching(&mut self) -> Result<()> {
        let phase = if self.retry { "similarSpellings" } else { "matching" };
        (self.sink)(
            "progress",
            json!({"phase":phase,"scanned":self.scanned,"total":self.total,"hits":0,"conversations":0}),
        )
    }
    pub fn matching(&mut self) -> Result<()> {
        if self.since.elapsed() >= Duration::from_millis(80) {
            self.send_matching()?;
            self.since = Instant::now();
        }
        Ok(())
    }
    pub fn progress(&mut self, current: Option<&Group>) -> Result<()> {
        if self.since.elapsed() < Duration::from_millis(80) {
            return Ok(());
        }
        let partial = current.map_or(0, |g| g.hits);
        if !self.find
            && let Some(group) = current
            && partial != 0
        {
            self.pending.push(group.card());
        }
        let hits = self.hits + partial;
        self.flush(hits)?;
        (self.sink)(
            "progress",
            json!({"phase":"delivering","scanned":self.scanned,"total":self.total,"hits":hits,"conversations":self.conversations+u64::from(partial>0)}),
        )?;
        self.since = Instant::now();
        Ok(())
    }
    pub fn end_group(&mut self, group: Group) -> Result<()> {
        if let Some(ranking) = &mut self.ranking {
            if group.hits > 0 {
                let rank = super::rank::Rank { exact: group.proof.exact, title: group.title_hit };
                ranking.roots.push((rank, group.card.id.clone()));
                ranking.proof.include(&group.proof);
            }
            return self.matching();
        }
        self.scanned = (self.scanned + 1).min(self.total as u64);
        if group.hits > 0 {
            self.hits += group.hits;
            self.conversations += 1;
            if !self.find {
                self.pending.push(group.card());
            }
            if self.pending.len() >= 32 || self.conversations == 1 {
                self.flush(self.hits)?;
            }
        }
        self.progress(None)
    }
    pub fn end_authored_pass(&mut self) -> Result<()> {
        self.flush(self.hits)?;
        (self.sink)(
            "progress",
            json!({"phase":"delivering","pass":1,"scanned":self.scanned,"total":self.total,"conversations":self.conversations,"hits":self.hits}),
        )
    }
    /// `partly`: the conversations not in the trash and the folders search could not read
    /// in full ([`crate::query::PartlyRead`]), so the screen can say how many and list them.
    pub fn end(
        &mut self,
        filtered: bool,
        lag: i64,
        complete: bool,
        partly: (u64, u64),
    ) -> Result<()> {
        self.flush(self.hits)?;
        (self.sink)(
            "finished",
            json!({"similarSpellings":self.retry,"searchedCount":self.total,"hits":self.hits,"conversations":self.conversations,"filtered":filtered,"indexLag":lag,"complete":complete,
                "partlyRead":{"conversations":partly.0,"folders":partly.1}}),
        )
    }
}

/// Matches a Records card previews.
pub(super) const SNIPPETS: usize = 3;
pub(super) const BEFORE: usize = 36;
pub(super) const AFTER: usize = 60;

/// Keep an offset map for the short displayed region. A space collapsed by
/// formatting must not shift the marks that follow it.
fn snippet(
    text: &str,
    main: &Range<usize>,
    nearby: &[Match],
    index: usize,
) -> (String, [usize; 2], Vec<[usize; 2]>) {
    let start = text[..main.start].char_indices().rev().nth(BEFORE - 1).map_or(0, |(n, _)| n);
    let end = text[main.end..].char_indices().nth(AFTER).map_or(text.len(), |(n, _)| main.end + n);
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    let mut offsets = vec![];
    let mut append = |out: &mut String, range: Range<usize>| {
        for (n, ch) in text[range.clone()].char_indices() {
            offsets.push((range.start + n, out.len()));
            if !ch.is_whitespace() {
                out.push(ch);
            } else if !out.ends_with(' ') {
                out.push(' ');
            }
        }
    };
    append(&mut out, start..main.start);
    let from = out.len();
    if let Some((n, _)) = text[main.clone()].char_indices().nth(120) {
        append(&mut out, main.start..main.start + n);
        out.push('…');
    } else {
        append(&mut out, main.clone());
    }
    let to = out.len();
    append(&mut out, main.end..end);
    offsets.push((end, out.len()));
    if end < text.len() {
        out.push('…');
    }
    let map = |n| offsets.binary_search_by_key(&n, |p| p.0).ok().map(|i| offsets[i].1);
    let highlights = nearby
        .iter()
        .filter(|m| m.part == index)
        .filter_map(|m| Some([map(m.range.start)?, map(m.range.end)?]))
        .collect();
    (out, [from, to], highlights)
}
