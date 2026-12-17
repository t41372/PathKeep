//! Rows read but not written yet. The reader shows a call with its result
//! even when the result is in a later row, by one rule (`callJoins` in
//! `src/features/agent-reader/row-model.ts`): a result answers the call just
//! before it with its call ID in its source, when that call is in a row that
//! draws calls, nothing of that ID comes between them, and the result is in
//! the call's window of `WINDOW` rows or the next one. The file is written as
//! it is read, so a group of rows waits until the answers to its calls have
//! come, or can no longer come: at most until the window after its last call
//! has been read.
//!
//! Responsibilities: grouping rows as the reader does (a row on its own, or a
//! run of tool-only rows of one turn, up to `RUN_BYTES`), finding the answer
//! to each call in a later group, and saying when the first group can be
//! drawn. Not responsible for: pairing inside a group (`model::calls`) or
//! drawing (`rows.rs`, `tools.rs`).
use super::model::{Joins, Later, Row};
use std::collections::{HashMap, HashSet, VecDeque};

/// The reader's window (`WINDOW` in `use-windows.ts`).
const WINDOW: u64 = 100;
/// How much text a run of tool-only rows may hold in memory before its group
/// closes. Rows come cut to 256 KiB of text, so this is dozens of rows at the
/// least; a real step of work is far smaller.
const RUN_BYTES: usize = 8 << 20;

/// The first rank at which nothing answers the call at `rank` any more.
fn too_late(rank: u64) -> u64 {
    (rank / WINDOW + 2) * WINDOW
}

/// A row, or a run of tool-only rows, that the reader draws as one.
pub(super) struct Group {
    /// The ranks of its rows: `first..end`.
    first: u64,
    end: u64,
    pub run: bool,
    /// A run more rows may still join.
    open: bool,
    bytes: usize,
    /// Its calls an answer could still come to.
    waiting: usize,
    /// From this rank on, no answer comes to any of its calls.
    until: u64,
    /// Calls answered in a later group: the call's rank and operation, and the
    /// result's rank, operation and place among the row's results.
    answers: HashMap<(u64, usize), (u64, usize, usize)>,
    /// Its results that answer a call in an earlier group.
    moved: HashSet<(u64, usize)>,
}

/// The last call or result of one call ID in one source.
struct Last {
    rank: u64,
    op: usize,
    /// A call an answer could still come to, and the sequence number of its group.
    waiting: Option<u64>,
}

/// The rows from rank `base` on, and the groups they form.
#[derive(Default)]
pub(super) struct Held {
    rows: VecDeque<Row>,
    base: u64,
    groups: VecDeque<Group>,
    /// The sequence number of `groups[0]`.
    seq: u64,
    last: HashMap<(String, String), Last>,
}

impl Held {
    /// The next row, at `rank`.
    pub fn push(&mut self, row: Row, rank: u64, show_thinking: bool) {
        if self.rows.is_empty() {
            self.base = rank;
        }
        let bytes = row.held_bytes();
        let joins = row.tool_only(show_thinking)
            && self.groups.back().is_some_and(|group| {
                group.open
                    && self.rows.back().is_some_and(|last| last.turn() == row.turn())
                    && group.bytes + bytes <= RUN_BYTES
            });
        match self.groups.back_mut() {
            Some(group) if joins => {
                group.end = rank + 1;
                group.bytes += bytes;
            }
            _ => {
                if let Some(group) = self.groups.back_mut() {
                    group.open = false;
                }
                let run = row.tool_only(show_thinking);
                self.groups.push_back(Group {
                    first: rank,
                    end: rank + 1,
                    run,
                    open: run,
                    bytes,
                    waiting: 0,
                    until: 0,
                    answers: HashMap::new(),
                    moved: HashSet::new(),
                });
            }
        }
        let group = self.seq + self.groups.len() as u64 - 1;
        let draws = row.draws_calls();
        let mut results = 0;
        for (op, operation) in row.operations.iter().enumerate() {
            let result = match operation.kind.as_str() {
                "call" => None,
                "result" => {
                    results += 1;
                    Some(results - 1)
                }
                _ => continue,
            };
            let Some(id) = operation.call_id.as_deref() else { continue };
            let call = (result.is_none() && draws).then_some(group);
            if call.is_some() {
                let here = self.groups.back_mut().expect("the row's group");
                here.waiting += 1;
                here.until = here.until.max(too_late(rank));
            }
            let key = (row.source_id.clone(), id.to_owned());
            let Some(before) = self.last.insert(key, Last { rank, op, waiting: call }) else {
                continue;
            };
            // The call before it is settled now: answered by this, or not at all.
            let Some(earlier) = before.waiting.filter(|&seq| seq >= self.seq) else { continue };
            let at = (earlier - self.seq) as usize;
            self.groups[at].waiting -= 1;
            if let Some(n) = result
                && earlier != group
                && rank < too_late(before.rank)
            {
                self.groups[at].answers.insert((before.rank, before.op), (rank, op, n));
                self.groups.back_mut().expect("the row's group").moved.insert((rank, op));
            }
        }
        self.rows.push_back(row);
        // Calls and results this far back can't be joined to anything still to come.
        if rank % WINDOW == 0 {
            self.last.retain(|_, last| too_late(last.rank) > rank);
        }
    }

    /// No more rows: every group can be drawn.
    pub fn close(&mut self) {
        for group in &mut self.groups {
            group.open = false;
            group.waiting = 0;
        }
    }

    /// Takes the first group if it can be drawn once the rows before `next`
    /// are read.
    pub fn ready(&mut self, next: u64) -> Option<Group> {
        let group = self.groups.front()?;
        if group.open || group.waiting > 0 && next < group.until {
            return None;
        }
        self.seq += 1;
        self.groups.pop_front()
    }

    /// What `draw` needs of `group`: its rows, and the rows that answer its calls.
    pub fn draw<T>(
        &mut self,
        group: Group,
        draw: impl for<'r> FnOnce(&'r [Row], &Joins<'r>) -> T,
    ) -> T {
        let rows = &*self.rows.make_contiguous();
        let row = |rank: u64| &rows[(rank - self.base) as usize];
        let joins = Joins {
            first: group.first,
            answers: group
                .answers
                .iter()
                .map(|(&call, &(rank, op, n))| {
                    let at = row(rank);
                    (call, Later { row: at, op: &at.operations[op], n })
                })
                .collect(),
            moved: group.moved,
        };
        let own = (group.end - group.first) as usize;
        let drawn = draw(&rows[..own], &joins);
        drop(joins);
        self.rows.drain(..own);
        self.base = group.end;
        drawn
    }
}
