//! Facts from native producer records. Display mirrors and inherited rows may
//! still render through the reader; they do not represent new work here.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

use super::{
    operations::Operation,
    record_facts::{Activity, Checkpoint, Detail, Notice, RecordFacts},
    work_time::{Piece, WorkTime, WorkTracker},
};
use crate::read_model::usage::Counter;
pub(crate) use crate::read_model::usage::Tokens;
fn add_known<T: std::ops::AddAssign + Default>(to: &mut Option<T>, v: Option<T>) {
    if let Some(v) = v {
        *to.get_or_insert_with(Default::default) += v
    }
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct PullRequest {
    pub repository: Option<String>,
    pub number: Option<u64>,
    pub url: Option<String>,
}
impl PullRequest {
    pub(super) fn from_record(v: &Value) -> Option<Self> {
        let url = v["prUrl"].as_str().and_then(|raw| url::Url::parse(raw).ok()).filter(|u| {
            u.scheme() == "https"
                && u.host_str().is_some()
                && u.username().is_empty()
                && u.password().is_none()
        });
        let path = url.as_ref().and_then(|u| u.path_segments()).map(|p| p.collect::<Vec<_>>());
        let github = path.as_deref().and_then(|segments| match segments {
            [owner, repo, "pull", number] => {
                Some((format!("{owner}/{repo}"), number.parse::<u64>().ok()?))
            }
            _ => None,
        });
        let repository = v["prRepository"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| github.as_ref().map(|(repo, _)| repo.clone()));
        let number = v["prNumber"].as_u64().or_else(|| github.map(|(_, n)| n));
        (url.is_some() || repository.is_some() && number.is_some()).then(|| Self {
            repository,
            number,
            url: url.map(String::from),
        })
    }
}
#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Totals {
    pub messages: i64,
    pub turns: i64,
    pub calls: i64,
    pub failed_calls: i64,
    pub added_lines: i64,
    pub removed_lines: i64,
    pub edited_files: BTreeSet<String>,
    pub pull_requests: BTreeSet<PullRequest>,
    pub compactions: i64,
    pub api_errors: i64,
    pub retried_errors: i64,
    pub retry_unknown: i64,
    pub tokens: Option<Tokens>,
    pub reasoning_tokens: Option<i64>,
    pub recorded_usd: Option<f64>,
    pub estimated_usd: Option<f64>,
    pub unpriced_responses: i64,
    pub models: BTreeMap<String, i64>,
    /// Sum of the owned work pieces. A root summary includes each descendant once.
    pub agent_ms: Option<i64>,
    /// Elapsed time over the union of the summary’s pieces, computed at publication.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock_ms: Option<i64>,
    pub recorded_turns: i64,
    pub derived_turns: i64,
    pub unknown_duration_turns: i64,
    pub usage_responses: i64,
    pub conversations: i64,
    pub usage_conversations: i64,
    pub measured_models: BTreeSet<String>,
    pub ownership_partial: bool,
    pub unknown_edit_counts: i64,
}
impl Totals {
    pub(crate) fn wire(&self) -> Value {
        json!({
            "messages":self.messages,"turns":self.turns,"calls":self.calls,"failedCalls":self.failed_calls,
            "addedLines":self.added_lines,"removedLines":self.removed_lines,"editedFileCount":self.edited_files.len(),"unknownEditCounts":self.unknown_edit_counts,
            "pullRequests":self.pull_requests,"compactions":self.compactions,"apiErrors":self.api_errors,
            "tokens":self.tokens,"reasoningTokens":self.reasoning_tokens,"recordedUsd":self.recorded_usd,"estimatedUsd":self.estimated_usd,"unpricedResponses":self.unpriced_responses,
            "agentMs":self.agent_ms,"recordedTurns":self.recorded_turns,"derivedTurns":self.derived_turns,"unknownDurationTurns":self.unknown_duration_turns,
            "usageResponses":self.usage_responses,"ownershipPartial":self.ownership_partial})
    }
    pub(super) fn conversation_wire(&self) -> Value {
        let mut value = self.wire();
        value["summedAgentMs"] = json!(self.agent_ms);
        value["agentMs"] = json!(self.clock_ms);
        value
    }
    pub fn merge(&mut self, x: &Self) {
        self.conversations += x.conversations;
        self.usage_conversations += x.usage_conversations;
        self.ownership_partial |= x.ownership_partial;
        self.measured_models.extend(x.measured_models.iter().cloned());
        self.messages += x.messages;
        self.turns += x.turns;
        self.calls += x.calls;
        self.failed_calls += x.failed_calls;
        self.added_lines += x.added_lines;
        self.removed_lines += x.removed_lines;
        self.edited_files.extend(x.edited_files.iter().cloned());
        self.pull_requests.extend(x.pull_requests.iter().cloned());
        self.compactions += x.compactions;
        self.api_errors += x.api_errors;
        self.retried_errors += x.retried_errors;
        self.retry_unknown += x.retry_unknown;
        if let Some(n) = x.tokens {
            self.tokens.get_or_insert_with(Tokens::default).add(n);
        }
        add_known(&mut self.reasoning_tokens, x.reasoning_tokens);
        add_known(&mut self.recorded_usd, x.recorded_usd);
        add_known(&mut self.estimated_usd, x.estimated_usd);
        self.unpriced_responses += x.unpriced_responses;
        for (m, n) in &x.models {
            *self.models.entry(m.clone()).or_default() += n;
        }
        add_known(&mut self.agent_ms, x.agent_ms);
        self.recorded_turns += x.recorded_turns;
        self.derived_turns += x.derived_turns;
        self.unknown_duration_turns += x.unknown_duration_turns;
        self.usage_responses += x.usage_responses;
        self.unknown_edit_counts += x.unknown_edit_counts;
    }
}
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Turn {
    pub ordinal: i64,
    pub last_ordinal: i64,
    pub footer_ordinal: i64,
    pub prompt: Option<String>,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub end_reason: &'static str,
    pub duration_source: &'static str,
    pub model: Option<String>,
    pub facts: Totals,
    #[serde(skip)]
    native_turn: bool,
    #[serde(skip)]
    pub responses: BTreeMap<String, Response>,
    #[serde(skip)]
    recorded_ms: Option<i64>,
    #[serde(skip)]
    pub(crate) work: WorkTime,
    #[serde(skip)]
    uses_stretches: bool,
    #[serde(skip)]
    pub(crate) edits: BTreeMap<String, (Option<i64>, Value)>,
    /// Calls whose edit the tool's own record filed under the result (`Operation::Edit`).
    #[serde(skip)]
    recorded_edits: BTreeSet<String>,
    #[serde(skip)]
    pub(crate) named_calls: Vec<(Option<i64>, String)>,
    #[serde(skip)]
    pub(crate) answering_models: BTreeMap<String, (Option<i64>, String)>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Response {
    pub ordinal: i64,
    pub at: Option<i64>,
    pub(crate) estimated_usd: Option<f64>,
    pub(crate) tokens: Tokens,
    /// The response row carries the total. Insights also needs each answering model's share.
    #[serde(skip)]
    pub(crate) iteration_tokens: BTreeMap<String, Tokens>,
    #[serde(rename = "reasoningTokens")]
    reasoning: Option<i64>,
    #[serde(rename = "recordedUsd")]
    pub(crate) usd: Option<f64>,
    duration_ms: Option<i64>,
    pub(crate) model: Option<String>,
}
impl Turn {
    pub(crate) fn wire(&self) -> Value {
        json!({"ordinal":self.ordinal,"lastOrdinal":self.last_ordinal,"footerOrdinal":self.footer_ordinal,"prompt":self.prompt,
            "startedAt":self.started_at,"endedAt":self.ended_at,"endReason":self.end_reason,"durationSource":self.duration_source,
            "model":self.model,"facts":self.facts.wire()})
    }
    pub fn finish(mut self) -> Self {
        for r in self.responses.values() {
            self.facts.tokens.get_or_insert_with(Tokens::default).add(r.tokens);
            self.facts.usage_responses += 1;
            add_known(&mut self.facts.reasoning_tokens, r.reasoning);
            add_known(&mut self.facts.recorded_usd, r.usd);
            add_known(&mut self.facts.estimated_usd, r.estimated_usd);
            self.facts.unpriced_responses +=
                i64::from(r.usd.is_none() && r.estimated_usd.is_none());
            if !r.iteration_tokens.is_empty() {
                for (model, tokens) in &r.iteration_tokens {
                    self.facts.measured_models.insert(model.clone());
                    *self.facts.models.entry(model.clone()).or_default() += tokens.output;
                }
            } else if let Some(m) = &r.model {
                self.facts.measured_models.insert(m.clone());
                *self.facts.models.entry(m.clone()).or_default() += r.tokens.output;
            }
        }
        for (_, edit) in self.edits.values() {
            for path in edit["files"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                self.facts.edited_files.insert(path.to_string());
            }
            self.facts.added_lines += edit["addedLines"].as_i64().unwrap_or(0);
            self.facts.removed_lines += edit["removedLines"].as_i64().unwrap_or(0);
            self.facts.unknown_edit_counts += i64::from(edit["addedLines"].is_null());
        }
        self.facts.turns = i64::from(self.prompt.is_some() || self.native_turn);

        self.work.finish_stretch();
        if !self.uses_stretches {
            if matches!(self.end_reason, "completed" | "interrupted")
                && let Some(end) = self.ended_at
            {
                self.work.settles.push(end);
            }
            let elapsed = self.recorded_ms.or_else(|| {
                self.ended_at.zip(self.started_at).and_then(|(e, s)| {
                    (e >= s
                        && (self.last_ordinal != self.ordinal || self.end_reason == "nextPrompt"))
                        .then_some(e - s)
                })
            });
            if let Some(ms) = elapsed
                && let Some(start) = self.started_at.or_else(|| self.ended_at.map(|end| end - ms))
            {
                self.work.pieces.push(Piece {
                    start,
                    end: start + ms,
                    recorded: self.recorded_ms.is_some(),
                });
                for message in &mut self.work.messages {
                    message.end = Some(start + ms);
                }
            } else {
                for message in &mut self.work.messages {
                    message.end = self.ended_at;
                }
            }
        }
        let pieces = &self.work.pieces;
        self.facts.agent_ms =
            (!pieces.is_empty()).then(|| pieces.iter().map(|p| p.end - p.start).sum());
        self.duration_source = if !pieces.is_empty() && pieces.iter().all(|p| p.recorded) {
            self.facts.recorded_turns = 1;
            "recorded"
        } else if self.facts.agent_ms.is_some() {
            self.facts.derived_turns = 1;
            "derived"
        } else {
            self.facts.unknown_duration_turns = 1;
            "unknown"
        };
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Sender {
    Person,
    Program,
    Tool,
}

pub(crate) struct Reduction {
    pub finished: Option<Turn>,
    pub operations: Vec<Value>,
    pub sender: Option<Sender>,
}

pub(crate) struct Interpreter {
    pub harness: String,
    pub turn: Option<Turn>,
    pub model: Option<String>,
    counter: Counter,
    priority: bool,
    pub details: Value,
    pub assignment: Option<String>,
    pub structure: Totals,
    child: bool,
    pub scheduled_cowork: bool,
    deep_version: Option<u64>,
    pending_start: Option<i64>,
    tracker: WorkTracker,
}
impl Interpreter {
    pub fn new(harness: String, child: bool, counter: Counter) -> Self {
        Self {
            deep_version: None,
            scheduled_cowork: false,
            harness,
            child,
            pending_start: None,
            tracker: WorkTracker::default(),
            counter,
            priority: false,
            turn: None,
            model: None,
            structure: Totals::default(),
            details: json!({}),
            assignment: None,
        }
    }
    /// The reader's reducer for a conversation with detected copies. Insights and own
    /// totals come from the owned reducer, so a copied turn can show the time its
    /// origin recorded.
    pub fn showing_copies(mut self) -> Self {
        self.tracker.copied_times = true;
        self
    }
    /// Inherited Codex records establish the baseline and settings for subsequent own usage.
    pub fn inherit_context(&mut self, f: &RecordFacts, sample: Option<&Checkpoint>) {
        self.update_context(f);
        if let Some(sample) = sample {
            sample.apply(&mut self.counter);
        }
    }

    fn update_context(&mut self, f: &RecordFacts) {
        if let Some(model) = &f.set_model {
            self.model = Some(model.clone());
        }
        if let Some(priority) = f.set_priority {
            self.priority = priority;
        }
    }
    pub fn reduce(
        &mut self,
        n: i64,
        kind: &str,
        role: Option<&str>,
        time: Option<i64>,
        prompt_text: Option<&str>,
        f: &RecordFacts,
        checkpoint: Option<&Checkpoint>,
    ) -> Reduction {
        if self.child && self.assignment.is_none() {
            self.assignment =
                prompt_text.filter(|s| !s.trim().is_empty()).map(|s| s.chars().take(160).collect());
        }
        let message = !self.child && (prompt_text.is_some() || f.queued_message);
        let mid_turn =
            f.queued_message || self.harness == "codex" && self.tracker.running_prompted_task();
        let prompt = message && !mid_turn;
        let mut finished = None;
        let uses_stretches = matches!(self.harness.as_str(), "claude-code" | "codex" | "pi");
        if kind == "event_msg.task_started" {
            self.tracker.start_task(time, self.turn.as_mut());
        }
        if !prompt && matches!(f.activity, Activity::Input | Activity::Wake) {
            self.tracker.input(time, f.activity == Activity::Wake, self.turn.as_mut());
        }
        if kind == "turn/start" {
            self.pending_start = time;
        }
        if prompt || self.child && kind == "turn/start" {
            if let Some(mut old) = self.turn.take() {
                if old.end_reason == "open" {
                    old.end_reason = "nextPrompt";
                    if !uses_stretches {
                        old.ended_at = time;
                    }
                }
                finished = Some(old.finish());
            }
            self.turn = Some(Turn {
                uses_stretches,
                ordinal: n,
                last_ordinal: n,
                footer_ordinal: n,
                prompt: prompt.then(|| {
                    prompt_text
                        .unwrap_or_default()
                        .lines()
                        .take(2)
                        .collect::<Vec<_>>()
                        .join("\n")
                        .chars()
                        .take(240)
                        .collect()
                }),
                native_turn: true,
                started_at: self.pending_start.take().or(time),
                ended_at: time,
                end_reason: "open",
                ..Default::default()
            });
        }
        self.update_context(f);
        for (key, value) in &f.detail {
            if *key != Detail::Commit || self.details[key.name()].is_null() {
                self.details[key.name()] = json!(value);
            }
        }
        if let Some(pr) = &f.pr {
            self.structure.pull_requests.insert(pr.clone());
        }
        if self.harness == "deepseek" && kind == "session" {
            self.deep_version = f.deep_version;
        }
        if f.compaction
            && (self.harness != "deepseek"
                || self
                    .deep_version
                    .is_some_and(|v| v <= crate::adapters::deepseek::CURRENT_VERSION))
        {
            self.structure.compactions += 1;
        }
        if f.notice == Some(Notice::ApiError) {
            self.structure.api_errors += 1;
            self.structure.retried_errors += i64::from(f.retried == Some(true));
            self.structure.retry_unknown += i64::from(f.retried.is_none());
        }
        let deep = self.harness == "deepseek";
        let assistant = role == Some("assistant") && (!deep || kind == "assistant/message");
        let work = assistant
            || role == Some("tool")
            || self.child && role == Some("user")
            || kind == "event_msg.token_count";
        if self.turn.is_none() && (work || f.activity == Activity::Work) {
            self.turn = Some(Turn {
                uses_stretches,
                ordinal: n,
                last_ordinal: n,
                footer_ordinal: n,
                native_turn: self.child || self.pending_start.is_some(),
                started_at: self
                    .pending_start
                    .take()
                    .or_else(|| self.child.then_some(time).flatten()),
                ended_at: time,
                end_reason: "open",
                ..Default::default()
            });
        }
        // A subagent's task is a message the agent that sent it wrote.
        let author = if self.child && prompt_text.is_some()
            || self.harness == "devin" && f.program_message
        {
            Sender::Program
        } else {
            Sender::Tool
        };
        let mut sender = f.user_row.then_some(author);
        let Some(t) = self.turn.as_mut() else {
            return Reduction { finished, operations: vec![], sender };
        };
        if uses_stretches {
            if prompt {
                self.tracker.prompt(t, time);
            }
            self.tracker.observe(t, n, kind, time, f, self.harness == "claude-code", self.child);
        } else {
            let interrupted = kind == "turn/abort" || f.interrupted;
            let ended = kind == "turn/end";
            if f.footer || interrupted {
                t.footer_ordinal = n;
            }
            if prompt || work || ended || interrupted || f.duration.is_some() || kind == "tool/call"
            {
                t.last_ordinal = n;
                // Devin gives a node it replaces a new row: a call rewritten once its result
                // came is read after the result, with the call's earlier time.
                t.ended_at = if self.harness == "devin" { t.ended_at.max(time) } else { time };
            }
            if let Some(ms) = f.duration {
                t.recorded_ms = Some(ms);
            }
            if interrupted {
                t.end_reason = "interrupted";
            } else if ended || f.duration.is_some() || assistant && f.completed {
                t.end_reason = "completed";
            }
        }
        if message {
            let author = if self.scheduled_cowork || f.program_message {
                Sender::Program
            } else {
                Sender::Person
            };
            sender = f.user_row.then_some(author);
            if author == Sender::Person {
                t.work.message(time);
                t.facts.messages += 1;
            }
            t.last_ordinal = n;
        }
        let model = f.model.clone().or_else(|| self.model.clone());
        let response_key = || f.response.clone().unwrap_or_else(|| n.to_string());
        if assistant && let Some(m) = &model {
            t.answering_models.insert(response_key(), (time, m.clone()));
            t.model = Some(m.clone());
            t.facts.models.entry(m.clone()).or_default();
        }
        let (amount, reasoning) =
            checkpoint.map_or((f.tokens, f.reasoning), |sample| sample.apply(&mut self.counter));
        if let Some(tokens) = amount {
            let key = response_key();
            let usd = f.usd;
            let estimated_usd =
                super::pricing::estimate_response(f, model.as_deref(), tokens, self.priority);
            let mut iteration_tokens = BTreeMap::<String, Tokens>::new();
            for item in &f.iterations {
                let name = item.model.as_ref().or(model.as_ref()).cloned().unwrap_or_default();
                iteration_tokens.entry(name).or_default().add(item.tokens);
            }
            t.responses.insert(
                key,
                Response {
                    tokens,
                    iteration_tokens,
                    ordinal: n,
                    at: time,
                    duration_ms: f.response_ms,
                    estimated_usd,
                    usd,
                    reasoning,
                    model,
                },
            );
        }
        // The agent's own tool calls. A command Codex ran (`Operation::Command`) is drawn as a
        // step, but it isn't a call the agent made, and its result never counts as a failure.
        for op in &f.ops {
            match op {
                Operation::Call { name, .. } => {
                    t.facts.calls += 1;
                    t.named_calls.push((time, name.clone()));
                }
                Operation::Result { failed: true, .. } => t.facts.failed_calls += 1,
                _ => {}
            }
        }
        let ops: Vec<_> = f.ops.iter().map(Operation::wire).collect();
        for op in &ops {
            if let Some(edit) = op.get("edit") {
                let key =
                    op["callId"].as_str().map(str::to_owned).unwrap_or_else(|| format!("#{n}"));
                // What the tool recorded wins over what the call's arguments suggest, whichever
                // row comes first: Devin can give a replaced call node a row after its result.
                if op["kind"] == "edit" {
                    t.recorded_edits.insert(key.clone());
                    t.edits.insert(key, (time, edit.clone()));
                } else if !t.recorded_edits.contains(&key) {
                    t.edits.insert(key, (time, edit.clone()));
                }
            }
            if matches!(op["status"].as_str(), Some("error" | "denied"))
                && let Some(id) = op["callId"].as_str()
            {
                t.edits.remove(id);
            }
        }
        // An edit a tool filed under its result only counts (`Operation::Edit`): the reader
        // draws the change from the result's text.
        let operations = ops.into_iter().filter(|op| op["kind"] != "edit").collect();
        Reduction { finished, operations, sender }
    }
}
