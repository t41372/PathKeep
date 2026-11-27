//! Turn-local work intervals. The interpreter supplies native boundaries and owns
//! task state across prompts. Only this turn's intervals and outstanding waits live here.
use super::{
    facts::Turn,
    operations::Operation,
    record_facts::{Activity, RecordFacts},
};
use std::collections::BTreeSet;

/// A contiguous contribution to the work clock, in Unix milliseconds.
pub(crate) struct Piece {
    pub start: i64,
    pub end: i64,
    pub recorded: bool,
}

/// Keep the latest stretch editable until its native duration arrives.
#[derive(Default)]
pub(crate) struct WorkTime {
    pub pieces: Vec<Piece>,
    pub messages: Vec<Message>,
    pub settles: Vec<i64>,
    // Each stretch settles the tail of just the messages received during it.
    first_pending: usize,
    stretch_messages: usize,
    current: Option<Stretch>,
}

pub(crate) struct Message {
    pub at: Option<i64>,
    pub end: Option<i64>,
}

struct Stretch {
    opener: Option<i64>,
    // The next unpaused piece starts here. Closed pieces precede it in file order.
    resumed: Option<i64>,
    before_waits: Vec<(i64, i64)>,
    waiting: BTreeSet<String>,
    pending_calls: BTreeSet<String>,
    last_work: Option<i64>,
    end: Option<i64>,
    state: State,
    limit: Option<i64>,
    whole_task: bool,
}

enum State {
    Open,
    Settled(Option<String>),
    // The CLI may still report the duration of this loop before the next work.
    SettledByWake(i64),
}

impl WorkTime {
    pub fn message(&mut self, at: Option<i64>) {
        self.messages.push(Message { at, end: None });
        if self.is_open() {
            self.stretch_messages = self.messages.len();
        }
    }

    fn open(&mut self, at: Option<i64>, whole_task: bool) {
        self.finish_stretch();
        // A queued input after a settle belongs to the stretch that answers it.
        self.first_pending += self.messages[self.first_pending..]
            .iter()
            .take_while(|message| message.at < at)
            .count();
        self.stretch_messages = self.messages.len();
        self.current = Some(Stretch {
            opener: at,
            resumed: at,
            before_waits: vec![],
            waiting: BTreeSet::new(),
            pending_calls: BTreeSet::new(),
            last_work: None,
            end: None,
            state: State::Open,
            limit: None,
            whole_task,
        });
    }

    fn is_open(&self) -> bool {
        self.current.as_ref().is_some_and(|s| matches!(s.state, State::Open))
    }

    fn continues_reply(&self, id: Option<&str>) -> bool {
        self.current.as_ref().is_some_and(
            |s| matches!(&s.state, State::Settled(Some(closing)) if Some(closing.as_str()) == id),
        )
    }

    fn advance(&mut self, time: Option<i64>) {
        if let Some(s) = &mut self.current {
            s.end = time;
        }
    }

    fn settle(&mut self, reply: Option<&str>) {
        if let Some(s) = &mut self.current
            && !matches!(s.state, State::SettledByWake(_))
        {
            s.state = State::Settled(reply.map(str::to_owned));
        }
    }

    fn claude_duration(&mut self, time: Option<i64>, ms: i64, pending_input: bool) -> bool {
        let Some(s) = &mut self.current else { return false };
        if s.limit.is_some() || pending_input && matches!(s.state, State::Settled(_)) {
            return false;
        }
        if matches!(s.state, State::Open) {
            s.end = time;
            s.state = State::Settled(None);
        }
        s.limit = Some(ms);
        true
    }

    fn claude_work(&mut self, time: Option<i64>, ops: &[Operation]) {
        let Some(s) = &mut self.current else { return };
        s.last_work = time;
        for op in ops {
            match op {
                Operation::Call { id: Some(id), name, .. } => {
                    s.pending_calls.insert(id.clone());
                    if matches!(
                        name.as_str(),
                        "AskUserQuestion"
                            | "ExitPlanMode"
                            | "Write"
                            | "Edit"
                            | "MultiEdit"
                            | "NotebookEdit"
                    ) {
                        if let Some(piece) = s.resumed.take().zip(time) {
                            s.before_waits.push(piece);
                        }
                        s.waiting.insert(id.clone());
                    }
                }
                Operation::Result { id: Some(id), .. } => {
                    s.pending_calls.remove(id);
                    if s.waiting.remove(id) && s.waiting.is_empty() {
                        s.resumed = time;
                    }
                }
                _ => {}
            }
        }
    }

    fn codex_end(
        &mut self,
        at: Option<i64>,
        timing: Option<(i64, i64)>,
        copied_times: bool,
    ) -> Option<i64> {
        let s = self.current.as_mut()?;
        let valid = timing.filter(|(end, _)| {
            copied_times
                || s.opener.is_some_and(|start| end.div_euclid(1000) >= start.div_euclid(1000))
        });
        s.end = valid.map(|(end, _)| end).or(at);
        if s.whole_task
            && let Some((end, ms)) = valid
        {
            s.resumed = Some(end - ms);
            s.limit = Some(ms);
        } else if let Some((end, _)) = valid {
            s.resumed = s.resumed.map(|start| start.min(end));
        }
        s.state = State::Settled(None);
        let end = s.end;
        self.finish_stretch();
        end
    }

    pub fn finish_stretch(&mut self) {
        let Some(s) = self.current.take() else { return };
        if !matches!(s.state, State::Open)
            && let Some(end) = s.end
        {
            self.settles.push(end);
        }
        for message in &mut self.messages[self.first_pending..self.stretch_messages] {
            message.end = s.end.or(s.opener);
        }
        self.first_pending = self.stretch_messages;
        let recorded = s.limit.is_some();
        let mut remaining = s.limit.unwrap_or(i64::MAX);
        let end = match s.state {
            State::SettledByWake(wake) if recorded => Some(wake),
            _ => s.end,
        };
        for (start, stop) in s.before_waits.into_iter().chain(s.resumed.zip(end)) {
            if stop < start {
                continue;
            }
            let length = (stop - start).min(remaining);
            self.pieces.push(Piece { start, end: start + length, recorded });
            remaining -= length;
            if remaining == 0 {
                break;
            }
        }
    }
}

/// A task's recorded clock belongs to the first stretch opened by its prompt or start.
#[derive(Default)]
enum Task {
    #[default]
    Unmarked,
    Started(Option<i64>),
    Claimed {
        explicit_start: bool,
    },
    Ended,
}

/// Remember the latest wake-up and task ownership across prompt boundaries.
#[derive(Default)]
pub(super) struct WorkTracker {
    input: Option<i64>,
    task: Task,
    /// Set on the reader's reducer when the owned reducer leaves the copies out.
    /// A copied task's marker keeps its origin's times, which then time only the
    /// copied turn the reader shows.
    pub copied_times: bool,
}

impl WorkTracker {
    pub fn start_task(&mut self, time: Option<i64>, turn: Option<&mut Turn>) {
        if let Some(turn) = turn {
            turn.work.finish_stretch();
        }
        self.task = Task::Started(time);
        self.input = None;
    }

    pub fn running_prompted_task(&self) -> bool {
        matches!(self.task, Task::Claimed { explicit_start: true })
    }

    fn claim_task(&mut self) {
        let explicit_start =
            matches!(self.task, Task::Started(_) | Task::Claimed { explicit_start: true });
        self.task = Task::Claimed { explicit_start };
    }

    pub fn prompt(&mut self, turn: &mut Turn, at: Option<i64>) {
        self.input = None;
        turn.work.open(at, !matches!(self.task, Task::Claimed { .. }));
        self.claim_task();
    }

    pub fn input(&mut self, time: Option<i64>, wake: bool, turn: Option<&mut Turn>) {
        let stretch = turn.and_then(|t| t.work.current.as_mut());
        if let Some(s) = stretch {
            if wake
                && matches!(s.state, State::Open)
                && s.pending_calls.is_empty()
                && let Some((last, at)) = s.last_work.zip(time)
                && at > last
            {
                s.end = Some(last);
                s.state = State::SettledByWake(at);
            }
            if let State::SettledByWake(at) = s.state {
                self.input = Some(at).max(self.input).max(time);
                return;
            }
        }
        self.input = time;
    }

    fn work(
        &mut self,
        t: &mut Turn,
        time: Option<i64>,
        f: &RecordFacts,
        claude: bool,
        child: bool,
    ) {
        let continuation = claude && t.work.continues_reply(f.response.as_deref());
        if t.work.is_open() || continuation {
            t.work.advance(time);
        } else {
            let task_start = match self.task {
                Task::Started(at) => at,
                _ => None,
            };
            // The child's assignment belongs to the task that supplied it.
            let input = if child { task_start.or(self.input) } else { self.input.or(task_start) };
            t.work.open(input.or(time), task_start.is_some() && input == task_start);
            self.claim_task();
            t.end_reason = "open";
            if input.is_some() || f.activity == Activity::ClosingReply {
                t.work.advance(time);
            }
        }
        if !continuation {
            self.input = None;
        }
        if claude {
            t.work.claude_work(time, &f.ops);
        }
        t.ended_at = time;
    }

    pub fn observe(
        &mut self,
        t: &mut Turn,
        n: i64,
        kind: &str,
        time: Option<i64>,
        f: &RecordFacts,
        claude: bool,
        child: bool,
    ) {
        if matches!(self.task, Task::Ended) {
            return;
        }
        if matches!(
            kind,
            "event_msg.task_complete" | "event_msg.turn_complete" | "event_msg.turn_aborted"
        ) {
            self.task = Task::Ended;
            self.input = None;
            if let Some(end) = t.work.codex_end(time, f.codex_task_timing, self.copied_times) {
                t.ended_at = Some(end);
                t.last_ordinal = n;
                if kind == "event_msg.turn_aborted" {
                    t.footer_ordinal = n;
                    t.end_reason = "interrupted";
                } else {
                    t.end_reason = "completed";
                }
            }
            return;
        }
        if let Some(ms) = f.duration {
            if t.work.claude_duration(time, ms, self.input.is_some()) {
                t.last_ordinal = n;
                t.ended_at = t.work.current.as_ref().and_then(|s| s.end);
                t.end_reason = "completed";
            }
            return;
        }
        if matches!(f.activity, Activity::Work | Activity::ClosingReply) {
            self.work(t, time, f, claude, child);
            t.last_ordinal = n;
            if f.footer {
                t.footer_ordinal = n;
            }
        }
        if f.interrupted {
            if t.work.is_open() {
                t.work.advance(time);
                t.ended_at = time;
            }
            t.last_ordinal = n;
            t.footer_ordinal = n;
            t.end_reason = "interrupted";
            t.work.settle(None);
        } else if matches!(f.activity, Activity::ClosingReply | Activity::SyntheticClose) {
            t.work.settle(f.response.as_deref());
            t.end_reason = "completed";
            t.last_ordinal = n;
            if f.footer {
                t.footer_ordinal = n;
            }
        } else if f.completed {
            t.end_reason = "completed";
        }
    }
}
