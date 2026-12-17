//! Responsibilities: writing Claude Code transcripts and their subagent files, with every
//! record kind that makes up the measured bytes: prompts, thinking with signatures, tool
//! calls with `toolUseResult` copies, images, logged requests, attachment lines and
//! reminders. The 2026-11-24 Claude Code sample measured 242 records per native MiB,
//! a 4,335-byte mean and a 1,576-byte median. File-history snapshots cover the
//! project file set. Tool results and signatures vary in length within their byte shares.
//! Not responsible for: file layout and growth (mod.rs).

use super::*;

/// What one tool call put in each part of the transcript.
pub struct ToolRun {
    pub name: &'static str,
    pub input: Value,
    pub output: Value,
    pub copy: Value,
    /// The text the model was sent, kept for request echoes.
    pub text: String,
}

/// One Claude Code transcript being written.
pub struct Thread {
    pub session: String,
    pub agent: Option<String>,
    pub branch: String,
    pub parent: Option<String>,
    pub out: Vec<u8>,
    /// Recent text the model was sent, which a logged request echoes.
    pub recent: Vec<String>,
    pub marks: Marks,
}

/// Writes Claude Code transcripts, steering each class toward its share as it goes.
pub struct Claude {
    pub r: Rng,
    pub steer: Steer,
    pub clock: i64,
    pub system: String,
    pub markers: Vec<Marker>,
    pub image_seen: bool,
    pub signature_seen: bool,
}

impl Claude {
    pub fn tick(&mut self) -> String {
        self.clock += self.r.range(200, 40_000) as i64;
        time(self.clock)
    }

    pub fn mark(&mut self, class: Class, place: &'static str) -> Option<String> {
        let text = self.r.marker();
        self.markers.push(Marker {
            harness: Harness::ClaudeCode,
            class,
            place,
            text: text.clone(),
        });
        Some(text)
    }

    pub fn envelope(
        &mut self,
        t: &mut Thread,
        p: &Project,
        kind: &str,
    ) -> serde_json::Map<String, Value> {
        let uuid = self.r.uuid();
        let mut map = serde_json::Map::new();
        map.insert("parentUuid".into(), json!(t.parent));
        map.insert("isSidechain".into(), json!(t.agent.is_some()));
        map.insert("userType".into(), json!("external"));
        map.insert("entrypoint".into(), json!("cli"));
        map.insert("cwd".into(), json!(p.cwd));
        map.insert("sessionId".into(), json!(t.session));
        map.insert("version".into(), json!(CLAUDE_VERSION));
        map.insert("gitBranch".into(), json!(t.branch));
        if let Some(agent) = &t.agent {
            map.insert("agentId".into(), json!(agent));
        }
        map.insert("type".into(), json!(kind));
        map.insert("uuid".into(), json!(uuid));
        map.insert("timestamp".into(), json!(self.tick()));
        t.parent = Some(uuid);
        map
    }

    pub fn assistant(&mut self, t: &mut Thread, p: &Project, block: Value) {
        let mut map = self.envelope(t, p, "assistant");
        let (input, created, read) =
            (self.r.range(1, 9), self.r.range(0, 30_000), self.r.range(10_000, 160_000));
        map.insert(
            "message".into(),
            json!({"model":"claude-opus-4-5","id":format!("msg_01{}", self.r.hex(22)),
                "type":"message","role":"assistant","content":[block],"stop_reason":null,
                "stop_sequence":null,"usage":{"input_tokens":input,
                "cache_creation_input_tokens":created,"cache_read_input_tokens":read,
                "cache_creation":{"ephemeral_5m_input_tokens":0,"ephemeral_1h_input_tokens":created},
                "output_tokens":self.r.range(1, 3000),"service_tier":"standard"}}),
        );
        map.insert("requestId".into(), json!(format!("req_011C{}", self.r.hex(20))));
        self.steer.push(&mut t.out, &Value::Object(map));
    }

    pub fn user(&mut self, t: &mut Thread, p: &Project, content: Value, copy: Option<Value>) {
        let mut map = self.envelope(t, p, "user");
        map.insert("message".into(), json!({"role":"user","content":content}));
        if let Some(copy) = copy {
            map.insert("sourceToolAssistantUUID".into(), map["parentUuid"].clone());
            map.insert("toolUseResult".into(), copy);
        }
        self.steer.push(&mut t.out, &Value::Object(map));
    }

    pub fn remember(t: &mut Thread, text: &str) {
        t.recent.push(text.to_owned());
        if t.recent.len() > 12 {
            t.recent.remove(0);
        }
    }

    pub fn prompt(&mut self, t: &mut Thread, p: &Project) {
        let size = self.steer.size(&mut self.r, Class::Person, 30, 12_000);
        let text = tagged(prose(&mut self.r, size), t.marks.person.take());
        if self.steer.want(Class::Image) > 120_000 && self.r.one_in(3) {
            let image = self.image();
            self.user(t, p, json!([{"type":"text","text":text.clone()}, image]), None);
        } else {
            self.user(t, p, json!(text.clone()), None);
        }
        Self::remember(t, &text);
    }

    /// Claude Code's logged copy of an API request: what the model was sent. The record
    /// type is one the research notes list; `hash` and `message.content` follow the
    /// adapter test that reads it, and the text inside is this corpus's guess.
    pub fn request(&mut self, t: &mut Thread) {
        let size = (self.steer.want(Class::Request).max(0) as usize).clamp(4_000, 220_000);
        let mut echo = tagged(self.system.clone(), t.marks.request.take());
        let mut i = t.recent.len();
        while echo.len() < size {
            i = if i == 0 { t.recent.len() } else { i - 1 };
            match t.recent.get(i) {
                Some(text) => {
                    echo.push_str(&format!("\n\n{}: {text}", ["user", "assistant"][i % 2]))
                }
                None => echo.push_str(&format!("\n\n{}", self.system)),
            }
        }
        let end = (0..=size).rev().find(|&at| echo.is_char_boundary(at)).unwrap();
        echo.truncate(end);
        let line = json!({"type":"api-request-blob","sessionId":t.session,"timestamp":self.tick(),
            "hash":self.r.hex(64),"message":{"content":echo}});
        self.steer.push(&mut t.out, &line);
    }

    pub fn attachment(&mut self, t: &mut Thread, p: &Project) {
        let size = (self.steer.want(Class::Attachment).max(0) as usize).clamp(800, 80_000);
        let mut map = self.envelope(t, p, "attachment");
        let word = t.marks.attachment.take();
        let attachment = match self.r.below(3) {
            0 => json!({"type":"nested_memory","path":format!("{}/CLAUDE.md", p.cwd),
                "content":tagged(format!("# {}\n\n{}", p.name, prose(&mut self.r, size)), word)}),
            1 => {
                let mut todos = Vec::new();
                let mut bytes = 0;
                while bytes < size {
                    let content = sentence(&mut self.r);
                    bytes += content.len() * 2 + 40;
                    todos.push(
                        json!({"content":content.clone(),"status":"pending","activeForm":content}),
                    );
                }
                if let Some(word) = word {
                    todos.push(json!({"content":word,"status":"pending","activeForm":"Checking"}));
                }
                json!({"type":"todo_reminder","content":todos,"itemCount":todos.len()})
            }
            _ => {
                let file = p.file(&mut self.r).clone();
                let text = file.text();
                let mut snippet = String::new();
                for line in text.iter().cycle().take(4_000) {
                    if snippet.len() >= size {
                        break;
                    }
                    snippet.push_str(line);
                    snippet.push('\n');
                }
                json!({"type":"edited_text_file","filename":format!("{}/{}", p.cwd, file.path),
                    "snippet":tagged(snippet, word)})
            }
        };
        map.insert("attachment".into(), attachment);
        self.steer.push(&mut t.out, &Value::Object(map));
    }

    pub fn reminder(&mut self, t: &mut Thread, p: &Project) {
        let size = self.r.range(1_000, 9_000);
        let text = tagged(prose(&mut self.r, size), t.marks.injected.take());
        let mut map = self.envelope(t, p, "user");
        map.insert("isMeta".into(), json!(true));
        map.insert(
            "message".into(),
            json!({"role":"user","content":format!("<system-reminder>\n{text}\n</system-reminder>")}),
        );
        self.steer.push(&mut t.out, &Value::Object(map));
    }

    pub fn snapshot(&mut self, t: &mut Thread, p: &Project) {
        let id = self.r.uuid();
        let mut backups = serde_json::Map::new();
        for file in &p.files {
            backups.insert(
                file.path.clone(),
                json!({"backupFileName":format!("{}@v2", self.r.hex(16)),"version":2,"backupTime":self.tick()}),
            );
        }
        let line = json!({"type":"file-history-snapshot","messageId":id,
            "snapshot":{"messageId":id,"trackedFileBackups":backups,"timestamp":self.tick()},
            "isSnapshotUpdate":false});
        self.steer.push(&mut t.out, &line);
    }

    pub fn image(&mut self) -> Value {
        let size = (self.steer.want(Class::Image).max(0) as usize).clamp(30_000, 260_000);
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend(self.r.bytes(size * 3 / 4));
        let data = base64(&bytes);
        if !self.image_seen {
            self.image_seen = true;
            let text = fingerprint(&data);
            self.markers.push(Marker {
                harness: Harness::ClaudeCode,
                class: Class::Image,
                place: "image data",
                text,
            });
        }
        json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":data}})
    }

    pub fn thinking(&mut self, t: &mut Thread, p: &Project) {
        let word = t.marks.thinking.take();
        let text = if word.is_some() || self.steer.want(Class::Thinking) > 150 {
            tagged(self.r.text(60, 400), word)
        } else {
            String::new()
        };
        // Mix short and long signatures while steering their total byte share.
        let size = if self.r.one_in(2) {
            self.r.range(200, 500)
        } else {
            self.steer.size(&mut self.r, Class::Signature, 300, 40_000)
        };
        let signature = base64(&self.r.bytes(size * 3 / 4));
        if !self.signature_seen {
            self.signature_seen = true;
            let text = fingerprint(&signature);
            self.markers.push(Marker {
                harness: Harness::ClaudeCode,
                class: Class::Signature,
                place: "thinking signature",
                text,
            });
        }
        self.assistant(t, p, json!({"type":"thinking","thinking":text,"signature":signature}));
    }

    pub fn reply(&mut self, t: &mut Thread, p: &Project) -> String {
        let size = self.steer.size(&mut self.r, Class::Assistant, 40, 6_000);
        let text = tagged(prose(&mut self.r, size), t.marks.assistant.take());
        self.assistant(t, p, json!({"type":"text","text":text.clone()}));
        Self::remember(t, &text);
        text
    }

    /// Picks the tool call that brings the classes closest to their shares.
    pub fn tool(&mut self, t: &mut Thread, p: &Project) -> ToolRun {
        let s = &self.steer;
        let first_marked = t.marks.shell.is_some() || t.marks.tool_output.is_some();
        let want = if !self.r.one_in(4) {
            150
        } else {
            self.steer.size(&mut self.r, Class::ToolOutput, 150, 100_000)
        };
        if !first_marked && s.want(Class::Image) > 60_000 {
            let image = self.image();
            let note = format!("Took a screenshot of http://localhost:1420/{}", p.name);
            return ToolRun {
                name: "mcp__browser__screenshot",
                input: json!({"fullPage":false}),
                output: json!([{"type":"text","text":note.clone()}, image]),
                copy: json!([{"type":"text","text":note.clone()}]),
                text: note,
            };
        }
        if t.marks.tool_input.is_some() || (!first_marked && s.want(Class::ToolInput) > 5_000) {
            let file = p.file(&mut self.r).clone();
            let size = (s.want(Class::ToolInput).max(0) as usize).clamp(500, 24_000);
            let mut content = String::new();
            for line in file.text().iter().cycle().take(5_000) {
                if content.len() >= size {
                    break;
                }
                content.push_str(line);
                content.push('\n');
            }
            let content = tagged(content, t.marks.tool_input.take());
            let path = format!("{}/{}", p.cwd, file.path);
            let note = format!("File created successfully at: {path}");
            return ToolRun {
                name: "Write",
                input: json!({"file_path":path,"content":content.clone()}),
                output: json!(note.clone()),
                copy: json!({"type":"create","filePath":path,"content":content,"structuredPatch":[]}),
                text: note,
            };
        }
        if !first_marked && s.want(Class::StructuredCopy) - s.want(Class::ToolOutput) > 12_000 {
            let file = p.file(&mut self.r).clone();
            let text = file.text();
            let at = self.r.below(text.len().saturating_sub(10).max(1));
            let old: Vec<String> = text.iter().skip(at).take(4).cloned().collect();
            let mut new = old.clone();
            new.push(code_line(&mut self.r));
            let path = format!("{}/{}", p.cwd, file.path);
            let shown: Vec<String> =
                text.iter().skip(at.saturating_sub(4)).take(want / 40 + 4).cloned().collect();
            let output = format!(
                "The file {path} has been updated. Here's the result of running `cat -n` on a snippet of the edited file:\n{}",
                numbered(&shown, at.saturating_sub(4) + 1)
            );
            return ToolRun {
                name: "Edit",
                input: json!({"file_path":path,"old_string":old.join("\n"),"new_string":new.join("\n")}),
                output: json!(output.clone()),
                copy: json!({"filePath":path,"oldString":old.join("\n"),"newString":new.join("\n"),
                    "originalFile":text.join("\n"),"structuredPatch":[{"oldStart":at + 1,"oldLines":4,
                    "newStart":at + 1,"newLines":5,"lines":new.iter().map(|l| format!("+{l}")).collect::<Vec<_>>()}],
                    "userModified":false,"replaceAll":false}),
                text: output,
            };
        }
        let marked_input = t.marks.shell.take();
        let marked_output = t.marks.tool_output.take();
        let kind =
            if marked_input.is_some() || marked_output.is_some() { 1 } else { self.r.below(4) };
        match kind {
            0 => {
                let file = p.file(&mut self.r).clone();
                let text = file.text();
                let start = self.r.below(text.len());
                let mut end = start;
                let mut bytes = 0;
                while end < text.len() && bytes < want {
                    bytes += text[end].len() + 8;
                    end += 1;
                }
                let raw = text[start..end].join("\n");
                let output = numbered(&text[start..end], start + 1);
                let path = format!("{}/{}", p.cwd, file.path);
                ToolRun {
                    name: "Read",
                    input: json!({"file_path":path,"offset":start + 1,"limit":end - start}),
                    output: json!(output.clone()),
                    copy: json!({"type":"text","file":{"filePath":path,"content":raw,
                        "numLines":end - start,"startLine":start + 1,"totalLines":text.len()}}),
                    text: output,
                }
            }
            1 => {
                let module = self.r.pick(MODULES);
                let command = tagged(format!("cargo test -p {} {module} --", p.name), marked_input);
                let output = test_run(&mut self.r, p, want, marked_output.as_deref());
                ToolRun {
                    name: "Bash",
                    input: json!({"command":command,"description":format!("Run the {module} tests")}),
                    output: json!(output.clone()),
                    copy: json!({"stdout":output.clone(),"stderr":"","interrupted":false,"isImage":false}),
                    text: output,
                }
            }
            2 => {
                let pattern = self.r.pick(IDENTS);
                let output = grep_run(&mut self.r, p, want);
                let files: Vec<&str> = output.lines().filter_map(|l| l.split(':').next()).collect();
                ToolRun {
                    name: "Grep",
                    input: json!({"pattern":pattern,"path":format!("{}/src", p.cwd),"output_mode":"content","-n":true}),
                    output: json!(output.clone()),
                    copy: json!({"mode":"content","numFiles":files.len(),"filenames":files,
                        "content":output.clone(),"numLines":output.lines().count()}),
                    text: output,
                }
            }
            _ => {
                let output = diff_run(&mut self.r, p, want);
                ToolRun {
                    name: "Bash",
                    input: json!({"command":"git diff","description":"Show the working tree changes"}),
                    output: json!(output.clone()),
                    copy: json!({"stdout":output.clone(),"stderr":"","interrupted":false,"isImage":false}),
                    text: output,
                }
            }
        }
    }

    pub fn step(&mut self, t: &mut Thread, p: &Project) {
        if self.steer.want(Class::Request) > 6_000 || t.marks.request.is_some() {
            self.request(t);
        }
        // Each step is its own request; with interleaved thinking, many open with a
        // thinking block of their own.
        if self.r.one_in(2) {
            self.thinking(t, p);
        }
        let run = self.tool(t, p);
        let id = format!("toolu_01{}", self.r.hex(22));
        self.assistant(t, p, json!({"type":"tool_use","id":id,"name":run.name,"input":run.input}));
        self.user(
            t,
            p,
            json!([{"tool_use_id":id,"type":"tool_result","content":run.output,"is_error":false}]),
            Some(run.copy),
        );
        Self::remember(t, &run.text);
        if self.r.one_in(2) {
            self.snapshot(t, p);
        }
    }

    pub fn turn(&mut self, t: &mut Thread, p: &Project, prompt: bool) {
        if prompt {
            self.prompt(t, p);
        }
        if self.steer.want(Class::Attachment) > 2_000 || t.marks.attachment.is_some() {
            self.attachment(t, p);
        }
        if t.marks.injected.is_some() || self.r.one_in(6) {
            self.reminder(t, p);
        }
        self.thinking(t, p);
        for _ in 0..self.r.range(1, 7) {
            self.step(t, p);
        }
        self.reply(t, p);
        let mut map = self.envelope(t, p, "system");
        map.insert("subtype".into(), json!("turn_duration"));
        map.insert("durationMs".into(), json!(self.r.range(2_000, 600_000)));
        map.insert("isMeta".into(), json!(false));
        self.steer.push(&mut t.out, &Value::Object(map));
    }

    /// A subagent: the parent's assignment, then tool calls and a report.
    pub fn subagent(
        &mut self,
        p: &Project,
        session: &str,
        branch: &str,
        target: usize,
        marks: Marks,
    ) -> (String, Vec<u8>, String) {
        let agent = self.r.hex(17);
        let mut t = Thread {
            session: session.into(),
            agent: Some(agent.clone()),
            branch: branch.into(),
            parent: None,
            out: Vec::new(),
            recent: Vec::new(),
            marks,
        };
        let assignment = self.r.text(300, 1_500);
        self.user(&mut t, p, json!(assignment), None);
        Self::remember(&mut t, &assignment);
        let mut report = String::new();
        while t.out.len() < target {
            if self.steer.want(Class::Attachment) > 2_000 {
                self.attachment(&mut t, p);
            }
            self.thinking(&mut t, p);
            for _ in 0..self.r.range(2, 8) {
                self.step(&mut t, p);
            }
            report = self.reply(&mut t, p);
        }
        (agent, t.out, report)
    }

    /// A main transcript of about `target` bytes and subagents of about `subagents` bytes.
    pub fn session(
        &mut self,
        p: &Project,
        target: usize,
        subagents: usize,
        marked: bool,
    ) -> (String, Vec<u8>, Vec<(String, Vec<u8>)>) {
        let session = self.r.uuid();
        let mut marks = Marks::default();
        let mut sub_marks = Marks::default();
        let mut branch = format!("work/{}", self.r.pick(IDENTS));
        if marked {
            marks.person = self.mark(Class::Person, "prompt");
            marks.assistant = self.mark(Class::Assistant, "reply");
            marks.thinking = self.mark(Class::Thinking, "thinking text");
            marks.shell = self.mark(Class::ShellCommand, "Bash input.command");
            marks.tool_input = self.mark(Class::ToolInput, "Write input.content (file contents)");
            marks.tool_output =
                self.mark(Class::ToolOutput, "Bash result and toolUseResult.stdout");
            marks.request = self.mark(Class::Request, "logged API request");
            marks.attachment = self.mark(Class::Attachment, "attachment body");
            marks.injected = self.mark(Class::Injected, "system reminder (isMeta)");
            branch = format!("fix/{}", self.mark(Class::Envelope, "gitBranch").unwrap());
            sub_marks.assistant = self.mark(Class::Assistant, "subagent reply");
            sub_marks.tool_output = self.mark(Class::ToolOutput, "subagent tool result");
        }
        let mut t = Thread {
            session: session.clone(),
            agent: None,
            branch: branch.clone(),
            parent: None,
            out: Vec::new(),
            recent: Vec::new(),
            marks,
        };
        let count = if subagents == 0 { 0 } else { self.r.range(1, 4) };
        let mut files = Vec::new();
        let mut spawned = 0;
        while t.out.len() < target {
            self.turn(&mut t, p, true);
            while spawned < count && t.out.len() * (count + 1) >= target * (spawned + 1) {
                let description = format!("{} the {}", self.r.pick(VERBS), self.r.pick(IDENTS));
                let prompt = self.r.text(300, 1_500);
                let id = format!("toolu_01{}", self.r.hex(22));
                self.assistant(&mut t, p, json!({"type":"tool_use","id":id,"name":"Task",
                    "input":{"description":description,"prompt":prompt.clone(),"subagent_type":"general-purpose"}}));
                let marks = std::mem::take(&mut sub_marks);
                let (agent, bytes, report) =
                    self.subagent(p, &session, &branch, subagents / count, marks);
                files.push((agent.clone(), bytes));
                let copy = json!({"status":"completed","prompt":prompt,"agentId":agent,
                    "content":[{"type":"text","text":report.clone()}],"totalDurationMs":self.r.range(5_000, 900_000),
                    "totalTokens":self.r.range(5_000, 200_000),"totalToolUseCount":self.r.range(1, 60)});
                self.user(
                    &mut t,
                    p,
                    json!([{"tool_use_id":id,"type":"tool_result","content":[{"type":"text","text":report}]}]),
                    Some(copy),
                );
                spawned += 1;
            }
        }
        (session, t.out, files)
    }
}
