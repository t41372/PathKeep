//! Responsibilities: writing Codex rollouts with injected context, reasoning with encrypted
//! content, tool calls and their outputs, `event_msg` mirrors of items, token counts and
//! compaction checkpoints.
//! Not responsible for: compressing and placing the rollout file (mod.rs).

use super::*;

/// One Codex rollout being written.
pub struct Codex {
    pub r: Rng,
    pub steer: Steer,
    pub clock: i64,
    pub markers: Vec<Marker>,
    pub encrypted_seen: bool,
}

impl Codex {
    pub fn tick(&mut self) -> String {
        self.clock += self.r.range(100, 30_000) as i64;
        time(self.clock)
    }

    pub fn mark(&mut self, class: Class, place: &'static str) -> Option<String> {
        let text = self.r.marker();
        self.markers.push(Marker { harness: Harness::Codex, class, place, text: text.clone() });
        Some(text)
    }

    pub fn push(&mut self, out: &mut Vec<u8>, kind: &str, payload: Value) {
        let line = json!({"timestamp":self.tick(),"type":kind,"payload":payload});
        self.steer.push(out, &line);
    }

    pub fn message(&mut self, out: &mut Vec<u8>, role: &str, text: &str) {
        let kind = if role == "assistant" { "output_text" } else { "input_text" };
        self.push(
            out,
            "response_item",
            json!({"type":"message","role":role,"content":[{"type":kind,"text":text}]}),
        );
    }

    pub fn encrypted(&mut self) -> String {
        let size = self.steer.size(&mut self.r, Class::EncryptedReasoning, 600, 60_000);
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
        let mut recent: Vec<String> = Vec::new();
        while out.len() < target {
            let turn = self.r.uuid();
            self.push(
                &mut out,
                "event_msg",
                json!({"type":"task_started","turn_id":turn,"model_context_window":258_400}),
            );
            self.push(&mut out, "turn_context", json!({"turn_id":turn,"cwd":p.cwd,"approval_policy":"on-request",
                "sandbox_policy":{"type":"workspace-write","writable_roots":[p.cwd],"network_access":false},
                "model":"gpt-5.1-codex","effort":"high","summary":"auto"}));
            if self.steer.want(Class::Injected) > 3_000 {
                // A skill the model asked for, which Codex puts in as a user message.
                let name = self.r.pick(IDENTS);
                let size = (self.steer.want(Class::Injected) as usize).clamp(1_500, 20_000);
                let body = prose(&mut self.r, size);
                self.message(&mut out, "user", &format!(
                    "<skill>\n<name>{name}</name>\n<path>/home/dev/.codex/skills/{name}/SKILL.md</path>\n{body}\n</skill>"
                ));
            }
            let size = self.steer.size(&mut self.r, Class::Person, 20, 2_000) / 2;
            let prompt = tagged(prose(&mut self.r, size), marks.person.take());
            self.message(&mut out, "user", &prompt);
            self.push(
                &mut out,
                "event_msg",
                json!({"type":"user_message","message":prompt,"images":[]}),
            );
            recent.push(prompt);
            for _ in 0..self.r.range(1, 8) {
                let summary = match marks.thinking.take() {
                    Some(word) => vec![tagged(prose(&mut self.r, 120), Some(word))],
                    None if self.steer.want(Class::Thinking) > 100 => vec![prose(&mut self.r, 120)],
                    None => vec![],
                };
                let encrypted = self.encrypted();
                self.push(&mut out, "response_item", json!({"type":"reasoning",
                    "summary":summary.iter().map(|text| json!({"type":"summary_text","text":text})).collect::<Vec<_>>(),
                    "content":null,"encrypted_content":encrypted}));
                for text in &summary {
                    self.push(&mut out, "event_msg", json!({"type":"agent_reasoning","text":text}));
                }
                let call = format!("call_{}", self.r.hex(24));
                let want = self.steer.size(&mut self.r, Class::ToolOutput, 200, 60_000);
                let patch = marks.tool_input.is_some()
                    || (marks.shell.is_none() && self.steer.want(Class::ToolInput) > 4_000);
                let output = if patch {
                    let file = p.file(&mut self.r).clone();
                    let size =
                        (self.steer.want(Class::ToolInput).max(0) as usize).clamp(400, 16_000);
                    let mut body = String::new();
                    for line in file.text().iter().cycle().take(4_000) {
                        if body.len() >= size {
                            break;
                        }
                        body.push_str(&format!("+{line}\n"));
                    }
                    if let Some(word) = marks.tool_input.take() {
                        body.push_str(&format!("+// {word}\n"));
                    }
                    let input = format!(
                        "*** Begin Patch\n*** Update File: {}\n@@\n{body}*** End Patch\n",
                        file.path
                    );
                    self.push(
                        &mut out,
                        "response_item",
                        json!({"type":"custom_tool_call","status":"completed",
                        "call_id":call,"name":"apply_patch","input":input}),
                    );
                    let output = json!({"output":format!("Success. Updated the following files:\nM {}\n", file.path),
                        "metadata":{"exit_code":0,"duration_seconds":0.1}})
                    .to_string();
                    self.push(
                        &mut out,
                        "response_item",
                        json!({"type":"custom_tool_call_output","call_id":call,"output":output}),
                    );
                    output
                } else {
                    let (command, text) = match self.r.below(3) {
                        _ if marks.shell.is_some() => {
                            let command =
                                tagged(format!("cargo test -p {}", p.name), marks.shell.take());
                            (
                                command,
                                test_run(&mut self.r, p, want, marks.tool_output.take().as_deref()),
                            )
                        }
                        0 => (
                            format!("cargo test -p {}", p.name),
                            test_run(&mut self.r, p, want, None),
                        ),
                        1 => (
                            format!("rg -n {} src", self.r.pick(IDENTS)),
                            grep_run(&mut self.r, p, want),
                        ),
                        _ => ("git diff".to_owned(), diff_run(&mut self.r, p, want)),
                    };
                    let arguments =
                        json!({"cmd":command,"workdir":p.cwd,"yield_time_ms":10_000}).to_string();
                    self.push(
                        &mut out,
                        "response_item",
                        json!({"type":"function_call","name":"exec_command",
                        "arguments":arguments,"call_id":call}),
                    );
                    let output = format!(
                        "Chunk ID: {}\nWall time: {}.{} seconds\nProcess exited with code 0\nOriginal token count: {}\nOutput:\n{text}",
                        self.r.hex(6),
                        self.r.range(0, 30),
                        self.r.below(10),
                        text.len() / 4
                    );
                    self.push(
                        &mut out,
                        "response_item",
                        json!({"type":"function_call_output","call_id":call,"output":output}),
                    );
                    let mirrored = if self.steer.want(Class::Mirror) > 0 {
                        text.clone()
                    } else {
                        String::new()
                    };
                    let mirror = json!({"type":"item_completed","thread_id":thread,"turn_id":turn,
                        "item":{"type":"CommandExecution","id":call,"command":command,"cwd":p.cwd,"status":"completed",
                        "aggregated_output":mirrored,"exit_code":0,"duration_ms":self.r.range(10, 90_000)}});
                    self.push(&mut out, "event_msg", mirror);
                    text
                };
                recent.push(output);
                if recent.len() > 10 {
                    recent.remove(0);
                }
                let used = self.r.range(10_000, 200_000);
                let usage = json!({"type":"token_count","info":{
                    "total_token_usage":{"input_tokens":used,"cached_input_tokens":used / 2,"output_tokens":used / 40,"reasoning_output_tokens":used / 80,"total_tokens":used + used / 40},
                    "last_token_usage":{"input_tokens":used / 10,"cached_input_tokens":used / 20,"output_tokens":300,"reasoning_output_tokens":120,"total_tokens":used / 10 + 300},
                    "model_context_window":258_400},
                    "rate_limits":{"primary":{"used_percent":12.0,"window_minutes":300,"resets_in_seconds":self.r.range(1, 18_000)},
                    "secondary":{"used_percent":3.0,"window_minutes":10_080,"resets_in_seconds":self.r.range(1, 600_000)}}});
                self.push(&mut out, "event_msg", usage);
            }
            let size = self.steer.size(&mut self.r, Class::Assistant, 30, 3_000);
            let reply = tagged(prose(&mut self.r, size), marks.assistant.take());
            self.message(&mut out, "assistant", &reply);
            let id = format!("msg_{}", self.r.hex(24));
            self.push(&mut out, "event_msg", json!({"type":"item_completed","thread_id":thread,"turn_id":turn,
                "item":{"type":"AgentMessage","id":id,"phase":"final_answer","content":[{"type":"Text","text":reply}]}}));
            self.push(
                &mut out,
                "event_msg",
                json!({"type":"task_complete","turn_id":turn,"last_agent_message":reply}),
            );
            if self.steer.want(Class::Compaction) > 20_000 {
                let size =
                    (self.steer.want(Class::Compaction).max(0) as usize).clamp(3_000, 200_000);
                let summary = self.r.text(1_000, 4_000);
                let mut history = Vec::new();
                let mut bytes = summary.len();
                let mut i = 0;
                while bytes < size {
                    let text = &recent[i % recent.len()];
                    bytes += text.len() + 80;
                    let role = if i % 2 == 0 { "user" } else { "assistant" };
                    let kind = if role == "user" { "input_text" } else { "output_text" };
                    history.push(
                        json!({"type":"message","role":role,"content":[{"type":kind,"text":text}]}),
                    );
                    i += 1;
                }
                self.push(
                    &mut out,
                    "compacted",
                    json!({"message":summary,"replacement_history":history}),
                );
            }
        }
        (thread, out)
    }
}
