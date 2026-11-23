//! Responsibilities: writing Codex rollouts with injected context, reasoning with encrypted
//! content, tool calls and their outputs, `event_msg` mirrors of items, token counts and
//! compaction checkpoints.
//! Not responsible for: compressing and placing the rollout file (mod.rs).

use super::*;

mod tools;

/// One Codex rollout being written.
pub struct Codex {
    pub r: Rng,
    pub steer: Steer,
    pub clock: i64,
    pub markers: Vec<Marker>,
    pub encrypted_seen: bool,
}

impl Codex {
    fn tick(&mut self) -> String {
        self.clock += self.r.range(100, 30_000) as i64;
        time(self.clock)
    }

    fn mark(&mut self, class: Class, place: &'static str) -> Option<String> {
        let text = self.r.marker();
        self.markers.push(Marker { harness: Harness::Codex, class, place, text: text.clone() });
        Some(text)
    }

    fn push(&mut self, out: &mut Vec<u8>, kind: &str, payload: Value) {
        let line = json!({"timestamp":self.tick(),"type":kind,"payload":payload});
        self.steer.push(out, &line);
    }

    fn message(&mut self, out: &mut Vec<u8>, role: &str, text: &str) {
        let kind = if role == "assistant" { "output_text" } else { "input_text" };
        self.push(
            out,
            "response_item",
            json!({"type":"message","role":role,"content":[{"type":kind,"text":text}]}),
        );
    }

    fn encrypted(&mut self, size: usize) -> String {
        let data = format!("gAAAAA{}", base64(&self.r.bytes(size * 3 / 4)));
        if !self.encrypted_seen {
            self.encrypted_seen = true;
            let text = fingerprint(&data[6..]);
            self.markers.push(Marker {
                harness: Harness::Codex,
                class: Class::EncryptedReasoning,
                place: "encrypted reasoning",
                text,
            });
        }
        data
    }

    pub fn rollout(&mut self, p: &Project, target: usize, marked: bool) -> (String, Vec<u8>) {
        let thread = self.r.uuid();
        let mut marks = Marks::default();
        let mut branch = format!("work/{}", self.r.pick(IDENTS));
        if marked {
            marks.person = self.mark(Class::Person, "user message");
            marks.assistant = self.mark(Class::Assistant, "assistant message");
            marks.thinking = self.mark(Class::Thinking, "reasoning summary");
            marks.shell = self.mark(Class::ShellCommand, "exec_command arguments.cmd");
            marks.tool_input = self.mark(Class::ToolInput, "apply_patch input (patch body)");
            marks.tool_output = self.mark(Class::ToolOutput, "function_call_output and its mirror");
            marks.injected = self.mark(Class::Injected, "AGENTS.md instructions");
            branch =
                format!("fix/{}", self.mark(Class::Envelope, "session_meta git branch").unwrap());
        }
        let mut out = Vec::new();
        let started = self.tick();
        let meta = json!({"id":thread,"timestamp":started,"cwd":p.cwd,
            "originator":"codex_cli_rs","cli_version":"0.167.1","source":"cli","model_provider":"openai",
            "history_mode":"paginated","git":{"commit_hash":self.r.hex(40),"branch":branch,
            "repository_url":format!("git@example.invalid:dev/{}.git", p.name)}});
        self.push(&mut out, "session_meta", meta);
        let permissions = self.r.text(1_200, 2_400);
        self.message(
            &mut out,
            "developer",
            &format!("<permissions instructions>\n{permissions}\n</permissions instructions>"),
        );
        let agents_md = tagged(self.r.text(1_500, 5_000), marks.injected.take());
        self.message(
            &mut out,
            "user",
            &format!(
                "# AGENTS.md instructions for {}\n\n<INSTRUCTIONS>\n{agents_md}\n</INSTRUCTIONS>",
                p.cwd
            ),
        );
        self.message(&mut out, "user", &format!("<environment_context>\n  <cwd>{}</cwd>\n  <approval_policy>on-request</approval_policy>\n  <sandbox_mode>workspace-write</sandbox_mode>\n  <shell>zsh</shell>\n</environment_context>", p.cwd));
        let instructions = self.r.text(10_000, 30_000);
        self.push(
            &mut out,
            "world_state",
            json!({"full":true,"state":{
            "agents_md":{"directory":p.cwd,"text":instructions},
            "apps_instructions":"","cloud_skills":[],
            "collaboration_mode":{"instructions":"","mode":"default","model":"gpt-5.1-codex"}}}),
        );
        let developer_instructions = self.r.text(11_000, 17_000);
        while out.len() < target {
            let turn = self.r.uuid();
            self.push(
                &mut out,
                "event_msg",
                json!({"type":"task_started","turn_id":turn,
                "model_context_window":258_400}),
            );
            self.push(&mut out, "turn_context", json!({"turn_id":turn,"cwd":p.cwd,
                "approval_policy":"on-request","model":"gpt-5.1-codex","effort":"high",
                "collaboration_mode":{"mode":"default","settings":{"model":"gpt-5.1-codex",
                    "reasoning_effort":"high","developer_instructions":developer_instructions}},
                "sandbox_policy":{"type":"workspace-write","writable_roots":[p.cwd],"network_access":false}}));
            let size = self.steer.size(&mut self.r, Class::Person, 24, 2000);
            let prompt = tagged(prose(&mut self.r, size), marks.person.take());
            self.message(&mut out, "user", &prompt);
            let user = json!({"type":"UserMessage","id":self.r.uuid(),
                "content":[{"type":"text","text":prompt,"text_elements":[]}]});
            self.completed(&mut out, &thread, &turn, user);
            if self.steer.want(Class::Injected) > 1500 {
                let body = prose(&mut self.r, self.steer.want(Class::Injected) as usize);
                self.message(&mut out, "user", &format!("<skill>\n{body}\n</skill>"));
            }

            let mut history = vec![json!({"type":"message","role":"user",
                "content":[{"type":"input_text","text":prompt}]})];
            for n in 0..self.r.range(6, 12) {
                // Short commands are common. A full diff or a build trace supplies
                // the long tail of command results and completed UI items.
                let workload = match self.r.below(100) {
                    0..=49 => self.r.range(2_000, 8_000),
                    50..=93 => self.r.range(12_000, 27_000),
                    _ => self.r.range(85_000, 135_000),
                };
                self.reasoning(&mut out, &mut marks, workload);
                let (result, item) = self.tool_call(&mut out, p, &mut marks, workload);
                self.push(&mut out, "response_item", result.clone());
                history.push(result);
                self.completed(&mut out, &thread, &turn, item);
                self.usage(&mut out, &thread, &turn, n % 3 == 0);
            }
            let size = self.steer.size(&mut self.r, Class::Assistant, 40, 3_000);
            let reply = tagged(prose(&mut self.r, size), marks.assistant.take());
            self.message(&mut out, "assistant", &reply);
            let agent = json!({"type":"AgentMessage","id":self.r.uuid(),"phase":"final_answer",
                "content":[{"type":"Text","text":reply}]});
            self.completed(&mut out, &thread, &turn, agent);
            self.push(
                &mut out,
                "event_msg",
                json!({"type":"task_complete","turn_id":turn,"last_agent_message":reply}),
            );
            if self.steer.want(Class::Compaction) > 15_000 {
                let size = self.steer.want(Class::Compaction) as u64;
                let mut retained = Vec::new();
                let mut bytes = 0;
                for item in history.into_iter().rev() {
                    bytes += encoded(&item);
                    retained.push(item);
                    if bytes >= size {
                        break;
                    }
                }
                retained.reverse();
                let summary = self.r.text(600, 1500);
                self.push(
                    &mut out,
                    "compacted",
                    json!({"message":summary,"replacement_history":retained}),
                );
            }
        }
        (thread, out)
    }

    fn reasoning(&mut self, out: &mut Vec<u8>, marks: &mut Marks, workload: usize) {
        let size = self.allowance(Class::EncryptedReasoning, workload);
        let encrypted = self.encrypted(size.max(760));
        let summary = if marks.thinking.is_some() || self.steer.want(Class::Thinking) > 90 {
            vec![
                json!({"type":"summary_text","text":tagged(prose(&mut self.r,60), marks.thinking.take())}),
            ]
        } else {
            vec![]
        };
        self.push(
            out,
            "response_item",
            json!({"type":"reasoning","summary":summary,
                    "content":null,"encrypted_content":encrypted}),
        );
    }

    fn allowance(&self, class: Class, workload: usize) -> usize {
        let share = self.steer.share(class);
        (self.steer.want(class) + (share * workload as f64) as i64).max(0) as usize
    }

    fn completed(&mut self, out: &mut Vec<u8>, thread: &str, turn: &str, item: Value) {
        self.push(
            out,
            "event_msg",
            json!({"type":"item_completed","thread_id":thread,"turn_id":turn,
            "completed_at_ms":self.clock,"item":item}),
        );
    }

    fn usage(&mut self, out: &mut Vec<u8>, thread: &str, turn: &str, response: bool) {
        let input = self.r.range(10_000, 200_000);
        let usage = |n| {
            json!({"input_tokens":n,"cached_input_tokens":n/2,"output_tokens":n/40,
            "reasoning_output_tokens":n/80,"total_tokens":n+n/40})
        };
        let total = usage(input);
        let last = usage(input / 10);
        let limits = json!({"limit_id":"codex","limit_name":null,"primary":{"used_percent":12.0,
            "window_minutes":300,"resets_at":self.clock/1000+18000},"secondary":{"used_percent":3.0,
            "window_minutes":10080,"resets_at":self.clock/1000+600000},"credits":null,"plan_type":"plus"});
        self.push(
            out,
            "event_msg",
            json!({"type":"token_count","info":{"total_token_usage":total,
            "last_token_usage":last,"model_context_window":258400},"rate_limits":limits}),
        );
        if response {
            let id = self.r.uuid();
            self.push(
                out,
                "token_usage_record",
                json!({"response_id":id,"root_turn_id":turn,
                "session_id":thread,"thread_id":thread,"thread_token_usage":total,"turn_id":turn,
                "turn_token_usage":last,"usage":last}),
            );
        }
    }
}
