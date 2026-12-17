//! Reduce the physical rows of one member. The caller supplies the row stream
//! and the statement destination; this module never opens an archive reader.
use super::*;
use crate::read_model::publication::versioned::{ATTACHMENT, CALL, EXTRA, MIRROR, NOTICE};
use crate::read_model::{publication::fact_pages::Physical, usage::Counter};

#[derive(Default)]
pub(super) struct Summary {
    pub line_tokens: Option<Tokens>,
    pub own: Totals,
    pub own_spans: Vec<(i64, i64)>,
    /// The work of the workers Devin keeps inside the conversation. Like a subagent's, it is not
    /// the conversation's own: the summary keeps it apart and the family totals add it.
    pub branch: Option<Totals>,
    pub activity: std::collections::BTreeMap<i64, (i64, i64)>,
    pub first_prompt: Option<(i64, String)>,
    pub detail: serde_json::Value,
    pub assignment: Option<String>,
    pub reading: crate::insights::ReadingTimes,
    pub started: Option<i64>,
    pub last: Option<i64>,
}
pub(super) struct Member<'a> {
    pub harness: &'a str,
    pub source: &'a str,
    pub current: &'a str,
    pub publication: &'a str,
    pub child: bool,
    pub scheduled: bool,
    pub contributes: bool,
    pub classified: bool,
    pub initial: Counter,
    pub ownership: &'a Ownership,
    /// The rows of each worker Devin keeps inside this conversation (`VersionInput::workers`).
    pub workers: Option<&'a std::collections::HashMap<u64, String>>,
}
/// A call and its result, as the last of each said; a result may come before its call.
#[derive(Default)]
struct Call {
    name: Option<String>,
    ordinal: Option<i64>,
    result_ordinal: Option<i64>,
    status: Option<String>,
    duration: Option<i64>,
    child_ref: Option<String>,
    description: Option<String>,
    agent_type: Option<String>,
}

impl Summary {
    pub fn new(started: Option<i64>, last: Option<i64>) -> Self {
        Self { started, last, detail: json!({}), ..Default::default() }
    }
    pub fn member(
        &mut self,
        member: Member<'_>,
        tx: &mut Inserts<'_, '_>,
        visit: impl FnOnce(&mut dyn FnMut(Physical) -> crate::Result<()>) -> crate::Result<()>,
    ) -> crate::Result<()> {
        let Member {
            harness,
            source,
            current,
            publication,
            child,
            scheduled,
            mut contributes,
            classified,
            initial,
            ownership,
            workers,
        } = member;
        let Self {
            own,
            own_spans,
            branch,
            activity,
            first_prompt,
            detail,
            assignment,
            reading,
            started,
            last,
            line_tokens,
        } = self;
        if contributes {
            own.ownership_partial |= ownership.partial;
            contributes &= !ownership.unknown;
        }

        // The reader includes inherited history. Insights and own totals share the owned reducer.
        // It also leaves out the rows of a worker Devin keeps inside the conversation: the reader
        // draws them in the conversation's turns, but each worker's work is reduced on its own,
        // one more agent beside the one that sent it (features/agent-history.md §1.5).
        let mut owned_parser = (ownership.has_copies() || workers.is_some())
            .then(|| Interpreter::new(harness.to_owned(), child, initial));
        let mut parser = Interpreter::new(harness.to_owned(), child, initial);
        parser.scheduled_cowork = scheduled;
        if let Some(owned) = &mut owned_parser {
            owned.scheduled_cowork = parser.scheduled_cowork;
            if ownership.has_copies() {
                parser = parser.showing_copies();
            }
        }
        let mut worker_work = std::collections::BTreeMap::<&str, (Interpreter, Vec<Turn>)>::new();
        let mut insight = crate::insights::Writer::new(publication, source, own_spans);
        let mut displayed = Totals::default();
        let mut display_title = PromptTitle::default();
        // Rows written once the pass knows them: attachments before the first turn go to that
        // turn, and a call's result can come long after the call.
        let mut leading: Vec<(i64, Vec<Value>, Vec<Value>)> = Vec::new();
        let mut first_turn: Option<i64> = None;
        let mut calls: Vec<(String, Call)> = Vec::new();
        let mut call_index: std::collections::HashMap<String, usize> = Default::default();
        visit(&mut |row| {
            let entry = row.entry;
            let n = entry.locator.ordinal.0 as i64;
            let time = entry.timestamp;
            let kind = &entry.kind;
            let role = entry.role.as_deref();
            let obs = row.obs;
            if let Some(first) = obs.mirror_of {
                tx.put(&MIRROR, vec![source.into(), n.into()], vec![(first as i64).into()])?;
                if harness == "codex"
                    && kind == "response_item.message"
                    && role == Some("user")
                    && first > n as u64
                {
                    // Local-image UI inputs can point at temporary paths. Route
                    // each inline chip back to the prepared model row that owns its bytes.
                    for image in &obs.images {
                        tx.put(
                            &ATTACHMENT,
                            vec![
                                source.into(),
                                (first as i64).into(),
                                n.into(),
                                image.key.as_str().into(),
                            ],
                            vec![Value::Null, image.mime.as_deref().into(), Value::Null],
                        )?;
                    }
                }
                // A Claude resume physically replays a row, including its attachments.
                if harness == "claude-code" {
                    return Ok(());
                }
            }
            let facts = &obs.facts;
            let sample = row.sample.as_ref();
            // Antigravity records worker assignments as ordinary input steps in the child body.
            // The child reducer attributes them to the program.
            let prompt = if child && harness != "antigravity" {
                obs.assignment.as_deref()
            } else {
                row.prompt.as_deref()
            };
            let reduced = obs
                .mirror_of
                .is_none()
                .then(|| parser.reduce(n, kind, role, time, prompt, facts, sample));
            for (key, name, display_kind, reason) in row.refs {
                let ui_file = harness == "codex"
                    && display_kind.as_deref() == Some("attachment")
                    && matches!(
                        kind.as_str(),
                        "event_msg.item_completed.UserMessage" | "event_msg.user_message"
                    );
                let display = if ui_file {
                    obs.mirror_of.map_or(n, |original| original as i64)
                } else if kind == "attachment" {
                    parser.turn.as_ref().map_or(-1, |t| t.ordinal)
                } else {
                    n
                };
                let values = vec![
                    name.or_else(|| obs.filename.clone()).into(),
                    display_kind.into(),
                    reason.into(),
                ];
                if display == -1 {
                    leading.push((n, vec![key.into()], values));
                } else {
                    tx.put(
                        &ATTACHMENT,
                        vec![source.into(), display.into(), n.into(), key.into()],
                        values,
                    )?;
                }
            }
            let Some(reduced) = reduced else { return Ok(()) };
            let mut ops = reduced.operations;
            let inherited = row.copied
                || ownership.inherited(
                    entry.locator.ordinal.0,
                    time,
                    obs.envelope_session.as_deref(),
                    row.fork_key.as_ref(),
                );
            if inherited
                && harness == "codex"
                && let Some(original) = &mut owned_parser
            {
                original.inherit_context(facts, sample);
            }
            let worker = workers.and_then(|w| w.get(&(n as u64)));
            if contributes
                && !inherited
                && let Some(agent) = worker
            {
                let (work, turns) = worker_work.entry(agent.as_str()).or_insert_with(|| {
                    (Interpreter::new(harness.to_owned(), true, initial), Vec::new())
                });
                // Its task is what the agent that sent it wrote, not a prompt of the person's.
                if let Some(t) = work.reduce(n, kind, role, time, None, facts, sample).finished {
                    turns.push(t);
                }
            } else if contributes
                && !inherited
                && let Some(original) = owned_parser.as_mut()
            {
                let prior = original.reduce(n, kind, role, time, prompt, facts, sample);
                if let Some(t) = prior.finished {
                    insight.turn(tx, &t, reading)?;
                    own.merge(&t.facts);
                }
            }
            if let Some(notice) = facts.notice {
                let (code, tone) = notice.labels();
                let display = n;
                tx.put(
                    &NOTICE,
                    vec![source.into(), display.into(), n.into()],
                    vec![code.into(), tone.into(), time.into()],
                )?;
            }
            ops.extend(obs.images.iter().map(|image| image.wire()));
            // A media-only prompt may have no renderable text or inline image descriptor.
            // Give its prompt-directory entry a display rank as well.
            if (classified && !entry.visible && !child && row.prompt.is_some())
                || ops.iter().any(|o| o["kind"] == "attachment")
                || facts.notice.is_some()
            {
                tx.put(&EXTRA, vec![source.into(), n.into()], vec![])?;
            }
            if let Some(t) = reduced.finished {
                if contributes && owned_parser.is_none() {
                    insight.turn(tx, &t, reading)?;
                }
                first_turn = Some(first_turn.map_or(t.ordinal, |f| f.min(t.ordinal)));
                turn(tx, source, t, &mut displayed, &mut display_title)?;
            }
            if contributes
                && !inherited
                && let Some(at) = time
            {
                let hour = activity.entry(at.div_euclid(3_600_000)).or_insert((at, at));
                hour.0 = hour.0.min(at);
                hour.1 = hour.1.max(at);
                *started = Some(started.map_or(at, |s| s.min(at)));
                *last = Some(last.map_or(at, |s| s.max(at)));
            }
            for op in &ops {
                let Some(id) = op["callId"].as_str() else { continue };
                let slot =
                    |calls: &mut Vec<(String, Call)>,
                     index: &mut std::collections::HashMap<String, usize>| {
                        *index.entry(id.to_owned()).or_insert_with(|| {
                            calls.push((id.to_owned(), Call::default()));
                            calls.len() - 1
                        })
                    };
                if op["kind"] == "call" {
                    let launch = obs.launches.iter().find(|l| l.id == id);
                    let at = slot(&mut calls, &mut call_index);
                    let call = &mut calls[at].1;
                    call.name = op["name"].as_str().map(str::to_owned);
                    call.ordinal = Some(n);
                    call.description = launch.and_then(|l| l.description.clone());
                    call.agent_type = launch.and_then(|l| l.agent_type.clone());
                } else if op["kind"] == "result" {
                    let at = slot(&mut calls, &mut call_index);
                    let call = &mut calls[at].1;
                    call.result_ordinal = Some(n);
                    call.status = op["status"].as_str().map(str::to_owned);
                    call.duration = op["durationMs"].as_i64();
                    call.child_ref = op["agentId"].as_str().map(str::to_owned);
                }
            }
            annotate_row(tx, source, n, reduced.sender, &ops)?;
            Ok(())
        })?;
        if let Some(t) = parser.turn.take() {
            let t = t.finish();
            if contributes && owned_parser.is_none() {
                insight.turn(tx, &t, reading)?;
            }
            first_turn = Some(first_turn.map_or(t.ordinal, |f| f.min(t.ordinal)));
            turn(tx, source, t, &mut displayed, &mut display_title)?;
        }
        // Records before the first turn show with it, or with themselves when none came.
        for (n, key, values) in leading {
            let mut full = vec![source.into(), first_turn.unwrap_or(n).into(), n.into()];
            full.extend(key);
            tx.put(&ATTACHMENT, full, values)?;
        }
        for (id, call) in calls {
            tx.put(
                &CALL,
                vec![source.into(), id.into()],
                vec![
                    call.name.into(),
                    call.ordinal.into(),
                    call.result_ordinal.into(),
                    call.status.into(),
                    call.duration.into(),
                    call.child_ref.into(),
                    call.description.into(),
                    call.agent_type.into(),
                ],
            )?;
        }
        if contributes {
            if let Some(mut original) = owned_parser {
                if let Some(t) = original.turn.take() {
                    let t = t.finish();
                    insight.turn(tx, &t, reading)?;
                    own.merge(&t.facts);
                }
                own.merge(&original.structure);
            } else {
                own.merge(&displayed);
                own.merge(&parser.structure);
            }
        }
        insight.flush(tx)?;
        // A worker's pages still give the conversation's clock its intervals; only the
        // conversation's own time leaves them out.
        let mut worker_spans = Vec::new();
        for (agent, (mut work, mut turns)) in worker_work {
            turns.extend(work.turn.take().map(Turn::finish));
            let pages = crate::insights::worker_source(source, agent);
            let mut insight = crate::insights::Writer::new(publication, &pages, &mut worker_spans);
            // Nobody reads a worker's replies as they come; its task is no message of the person's.
            let mut unread = crate::insights::ReadingTimes::default();
            let branch = branch.get_or_insert_with(Totals::default);
            for t in &turns {
                insight.turn(tx, t, &mut unread)?;
                branch.merge(&Totals { turns: 0, ..t.facts.clone() });
            }
            insight.flush(tx)?;
            branch.merge(&work.structure);
        }
        if (harness != "deepseek" || source == current)
            && let Some(title) = display_title.title
        {
            let at = display_title.first_time.unwrap_or(i64::MAX);
            if first_prompt.as_ref().is_none_or(|(prior, _)| at < *prior) {
                *first_prompt = Some((at, title));
            }
        }
        if source == current {
            *line_tokens = display_title.tokens;
            *detail = parser.details;
            *assignment = parser.assignment;
        }

        Ok(())
    }
}
