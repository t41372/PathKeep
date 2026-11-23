//! Synthetic Codex tool calls, their model results and the corresponding completed UI items.
use super::*;

impl Codex {
    pub(super) fn tool_call(
        &mut self,
        out: &mut Vec<u8>,
        p: &Project,
        marks: &mut Marks,
        workload: usize,
    ) -> (Value, Value) {
        let call = format!("call_{}", self.r.hex(24));

        // Most command viewers clip their logs. Occasional full outputs
        // and patch diagnostics account for the long upper tail.
        let limit = if self.r.one_in(6) { 39_000 } else { 8_000 };
        let output_size = self.allowance(Class::ToolOutput, workload).min(limit);
        let mirror_size = self.allowance(Class::Mirror, workload).min(limit);
        let patch = marks.tool_input.is_some() || (marks.shell.is_none() && self.r.one_in(3));
        let (kind, (item, output)) = if patch {
            let size = self.allowance(Class::ToolInput, workload);
            ("custom_tool_call_output", self.patch(out, p, marks, &call, size, output_size))
        } else {
            ("function_call_output", self.shell(out, p, marks, &call, output_size, mirror_size))
        };
        (json!({"type":kind,"call_id":call,"output":output}), item)
    }

    fn patch(
        &mut self,
        out: &mut Vec<u8>,
        p: &Project,
        marks: &mut Marks,
        call: &str,
        size: usize,
        output_size: usize,
    ) -> (Value, String) {
        let path = format!("tests/snapshots/{}.snap", self.r.pick(IDENTS));

        let context = trace(&mut self.r, p, size.max(100));
        let body = tagged(context, marks.tool_input.take());
        let patch = format!(
            "*** Begin Patch\n*** Update File: {path}\n@@\n+{}\n*** End Patch",
            body.trim_end().replace('\n', "\n+")
        );
        self.push(
            out,
            "response_item",
            json!({"type":"custom_tool_call","name":"apply_patch",
                        "input":patch,"call_id":call,"status":"completed"}),
        );
        let (status, output) = if self.r.one_in(4) {
            ("completed", format!("Success. Updated the following files:\nM {path}"))
        } else {
            (
                "failed",
                format!(
                    "apply_patch verification failed for {path}. Current snapshot:\n{}",
                    trace(&mut self.r, p, output_size)
                ),
            )
        };
        let item = json!({"type":"FileChange","id":call,"status":status,
                        "changes":[{"path":path,"kind":{"type":"update"},"diff":patch}]});
        (item, output)
    }

    fn shell(
        &mut self,
        out: &mut Vec<u8>,
        p: &Project,
        marks: &mut Marks,
        call: &str,
        output_size: usize,
        mirror_size: usize,
    ) -> (Value, String) {
        let mut command = format!("cargo test -p {} -- --nocapture", p.name);
        if let Some(test) = marks.shell.take() {
            command.push(' ');
            command.push_str(&test);
        }
        let args = json!({"cmd":command,"workdir":p.cwd,"yield_time_ms":10_000}).to_string();
        self.push(
            out,
            "response_item",
            json!({"type":"function_call","name":"exec_command",
                        "arguments":args,"call_id":call}),
        );
        let (output, log) =
            execution_views(&mut self.r, p, output_size, mirror_size, marks.tool_output.take());
        let item = json!({"type":"CommandExecution","id":call,"command":command,"cwd":p.cwd,
                        "status":"completed","aggregated_output":log,"exit_code":0,"duration_ms":self.r.range(10,90_000)});
        (item, output)
    }
}

/// The model sees the head of stdout up to its tool allowance. The completed UI
/// item includes the tail. Both retain the same run header and short logs in full.
fn execution_views(
    r: &mut Rng,
    p: &Project,
    model_bytes: usize,
    ui_bytes: usize,
    marker: Option<String>,
) -> (String, String) {
    let header = tagged(format!("Running target/debug/deps/{}-{}", p.name, r.hex(16)), marker);
    let common = format!("{header}\n");
    let mut head = common.clone();
    head.push_str(&trace(r, p, model_bytes.saturating_sub(common.len()).max(540)));
    if r.one_in(12) {
        return (head.clone(), head);
    }
    let tail = trace(r, p, ui_bytes.saturating_sub(common.len()).max(300));
    let ui = format!("{common}[earlier output truncated]\n{tail}");
    head.push_str("\n[output truncated]\n");
    (head, ui)
}

/// Build logs and diffs contain both reusable vocabulary and changing paths,
/// offsets and object digests, even within the output of a single command.
fn trace(r: &mut Rng, p: &Project, want: usize) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    while text.len() < want {
        let path = &p.file(r).path;
        let hash = format!("sha384-{}", base64(&r.bytes(48)));
        let offset = r.range(1, 1_000_000);
        match r.below(4) {
            0 => writeln!(
                text,
                "@@ -{offset},1 +{offset},1 @@ {path}\n-{}\n+{hash}",
                base64(&r.bytes(48))
            ),
            1 => writeln!(text, "{path}:{offset} {} {hash}", sentence(r)),
            2 => writeln!(text, "{hash}  target/{}/objects/{}/{path}", r.hex(12), r.hex(40)),
            _ => writeln!(
                text,
                "{offset} {} {path} checksum={hash} expected=sha384-{} elapsed={}us",
                r.pick(VERBS),
                base64(&r.bytes(48)),
                r.next() % 1000000
            ),
        }
        .unwrap();
    }
    text
}
