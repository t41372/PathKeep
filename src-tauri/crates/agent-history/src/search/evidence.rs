//! Both find passes follow the same pinned source prefix, Pi walk and mirror mask.
use super::{
    expression::readable_parts,
    schema::{EventDocument, EventSource},
};
use crate::{Archive, Error, ParseContext, Result, read_model::JobControl};
use std::collections::VecDeque;
use vault_store::{Db, params};

pub(super) struct FindLine {
    mirrors: VecDeque<u64>,
    more_mirrors: bool,
    leaf: Option<u64>,
    selected: Option<u64>,
    next: u64,
    ranges: VecDeque<(u64, u64)>,
}
impl FindLine {
    pub fn new(a: &Archive, source: &EventSource, leaf: Option<u64>) -> Result<Self> {
        if leaf.is_some_and(|n| source.harness != "pi" || n >= source.end.unwrap_or(0)) {
            return Err(Error::InvalidInput("invalid Pi leaf".into()));
        }
        let selected = if source.harness == "pi" && leaf.is_none() {
            let owner = source.version.clone();
            a.store.read(Db::AgentHistoryReadModel, move |s| {
                s.query_one(
                    "SELECT (SELECT selected_visible FROM ah_reader_leaf WHERE owner=?1)",
                    [owner],
                    |r| Ok(r.get::<Option<i64>>(0)?.map(|n| n as u64)),
                )
            })?
        } else {
            None
        };
        Ok(Self {
            more_mirrors: source.harness == "codex",
            mirrors: VecDeque::new(),
            leaf,
            selected,
            next: 0,
            ranges: VecDeque::new(),
        })
    }
    pub fn needs_visible(&self) -> bool {
        self.selected.is_some()
    }
    pub fn includes(
        &mut self,
        a: &Archive,
        source: &EventSource,
        n: u64,
        visible: Option<u64>,
        job: &JobControl,
    ) -> Result<bool> {
        // Sparse spans can jump across a page of mirrors between two matches.
        while self.mirrors.front().is_some_and(|&v| v < n) {
            self.mirrors.pop_front();
        }
        if self.more_mirrors && self.mirrors.is_empty() {
            let (p, id) = (source.publication.clone(), source.session_id.clone());
            let rows=a.store.read(Db::AgentHistoryReadModel,move|s|s.query(
                &format!("SELECT m.ordinal FROM ah_reader_pub pv CROSS JOIN ah_chat_mirror m ON {} AND m.source=?2 AND m.ordinal>=?3 WHERE pv.publication=?1 ORDER BY m.ordinal LIMIT 256",crate::read_model::publication::versioned::at("m","pv")),
                params![p,id,n as i64],|r|Ok(r.get::<i64>(0)? as u64)))?;
            self.more_mirrors = rows.len() == 256;
            self.mirrors.extend(rows);
        }
        if self.mirrors.front() == Some(&n) {
            return Ok(false);
        }
        let rank = if let Some(leaf) = self.leaf {
            // Parent links on a Pi walk always precede the selected tip.
            if n > leaf {
                return Ok(false);
            }
            n
        } else if let (Some(_), Some(v)) = (self.selected, visible) {
            v
        } else {
            return Ok(true);
        };
        loop {
            while self.ranges.front().is_some_and(|&(_, hi)| hi <= rank) {
                self.ranges.pop_front();
            }
            if let Some(&(lo, _)) = self.ranges.front() {
                return Ok(lo <= rank);
            }
            job.cancel.check()?;
            if let Some(leaf) = self.leaf {
                let runs = a.leaf_page(&source.version, leaf, self.next, 200, job)?;
                if runs.is_empty() {
                    return Ok(false);
                }
                for (lo, len) in runs {
                    self.next += len;
                    self.ranges.push_back((lo, lo + len));
                }
            } else {
                let end = (self.next + 200).min(self.selected.unwrap());
                if end == self.next {
                    return Ok(false);
                }
                let (_, ranges) = a.selected_visible_ranges(&source.version, self.next, end)?;
                self.ranges.extend(ranges);
                self.next = end;
            }
        }
    }
}

impl Archive {
    pub(super) fn visit_find_records(
        &self,
        source: &EventSource,
        leaf: Option<u64>,
        job: &JobControl,
        mut visit: impl FnMut(EventDocument) -> Result<()>,
    ) -> Result<()> {
        let end = source.end.ok_or(Error::ReaderRebuildRequired)?;
        if end == 0 {
            return Ok(());
        }
        let owner = source.version.clone();
        let (revision, _) = self.version_info(&owner)?;
        let (limit, decoded) = self.store.read(Db::AgentHistoryReadModel, move |s| {
            s.query_one(
                "SELECT record_limit,decoded_limit FROM ah_reader_version WHERE token=?1",
                [owner],
                |r| Ok((r.get::<i64>(0)? as usize, r.get::<i64>(1)? as u64)),
            )
        })?;
        let job =
            JobControl { max_decoded_bytes: job.max_decoded_bytes.min(decoded), ..job.clone() };
        let context = ParseContext { max_record_bytes: limit, ..Default::default() };
        let deepseek =
            crate::read_model::RecordContext::Deepseek { version: source.format.map(|v| v as u64) };
        let mut line = FindLine::new(self, source, leaf)?;
        let mut visible = 0;
        let mut finished = false;
        let scan =
            self.scan_revision_admitted(revision.id, &context, &job, &mut |loc, ctx, value| {
                let ordinal = loc.ordinal.0;
                if let Some(value) = value {
                    let ctx = if source.harness == "deepseek" { &deepseek } else { ctx };
                    let record = ctx.interpret(loc.ordinal, value.clone())?;
                    let rank = (record.boundary.is_some() || !record.parts.is_empty()).then(|| {
                        visible += 1;
                        visible - 1
                    });
                    if line.includes(self, source, ordinal, rank, &job)? {
                        visit(EventDocument {
                            ordinal: ordinal as i64,
                            native_id: record.event.native_id,
                            parts: readable_parts(record.parts, record.event.role.as_deref()),
                        })?;
                    }
                }
                if ordinal + 1 == end {
                    finished = true;
                    return Err(Error::Cancelled);
                }
                Ok(())
            });
        match scan {
            Err(Error::Cancelled) if finished => Ok(()),
            Err(e) => Err(e),
            Ok(_) => Err(Error::ReaderRebuildRequired),
        }
    }
}
