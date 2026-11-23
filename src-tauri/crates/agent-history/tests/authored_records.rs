//! Literal producer envelopes pin authorship, physical positions and loss accounting.
//! These tests consume the adapter contract directly, independently of search and display.
use agent_history::{
    Harness, ParseContext,
    adapters::{
        adapter,
        interpretation::{AuthoredClass::*, Outcome::*, RecordInterpretation},
    },
};
use std::io::Cursor;

fn read(tool: Harness, bytes: &[u8]) -> (agent_history::ParseReport, Vec<RecordInterpretation>) {
    let mut rows = Vec::new();
    let report = adapter(tool)
        .parse_with_records(
            &mut Cursor::new(bytes),
            &ParseContext { max_record_bytes: 1024, ..Default::default() },
            &mut |_| Ok(()),
            &mut |r| {
                rows.push(r);
                Ok(())
            },
        )
        .unwrap();
    rows.sort_by_key(|r| r.locator.ordinal.0);
    (report, rows)
}

#[test]
fn claude_mixed_blocks_preserve_positions_and_count_once() {
    let input = br#"{"type":"assistant","sessionId":"s","message":{"role":"assistant","content":[{"type":"thinking","thinking":"plan","signature":"secret"},{"type":"future"},{"type":"tool_use","name":"Bash","input":{"command":"pwd","description":"secret"}},{"type":"text","text":"done"}]}}
{"type":"user","message":{"content":"hello<system-reminder>injected</system-reminder>world"}}
{"type":"user","isMeta":true,"message":{"content":"injected"}}
{"type":"assistant","message":{"content":[{"type":"future"},{"type":"another"}]}}
"#;
    let (report, rows) = read(Harness::ClaudeCode, input);
    assert_eq!(report.unread_records, 2);
    assert_eq!(rows[0].outcome, Opaque);
    assert_eq!(
        rows[0]
            .parts
            .iter()
            .filter_map(|p| p.text.as_deref().map(|s| (p.number, p.class, s)))
            .collect::<Vec<_>>(),
        [(0, Thinking, "plan"), (2, Agent, "pwd"), (3, Agent, "done")]
    );
    assert!(rows[0].parts.iter().any(|p| p.class == Unread && p.number == 1));
    assert_eq!(
        rows[1].parts.iter().filter_map(|p| p.text.as_deref()).collect::<Vec<_>>(),
        ["hello", "world"]
    );
    assert!(rows[2].parts.iter().all(|p| p.class == Cold));
}

#[test]
fn codex_user_evidence_and_legacy_completed_items_agree() {
    let (_, only) = read(Harness::Codex,br#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"explain instructions"}]}}
"#);
    assert_eq!(only[0].parts[0].class, User);
    let (_, rows)=read(Harness::Codex,br#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"unattributed model context"}]}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"real"}]}}
{"type":"event_msg","payload":{"type":"user_message","message":"real"}}
{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","content":[{"type":"Text","text":"reply"}]}}}
{"type":"response_item","payload":{"type":"function_call","name":"exec_command","arguments":"{\"cmd\":\"pwd\",\"workdir\":\"private\"}"}}
{"type":"event_msg","payload":{"type":"agent_reasoning_raw_content","text":"thinking"}}
"#);
    assert_eq!(rows[0].outcome, Opaque);
    assert_eq!(rows[0].parts[0].class, Cold);
    assert_eq!(
        rows.iter()
            .flat_map(|r| &r.parts)
            .filter_map(|p| p.text.as_deref().map(|s| (p.class, s)))
            .collect::<Vec<_>>(),
        [(User, "real"), (Agent, "reply"), (Agent, "pwd"), (Thinking, "thinking")]
    );
}

#[test]
fn pi_shell_output_and_legacy_hook_stay_cold() {
    let (_,rows)=read(Harness::Pi,br#"{"type":"session","id":"old"}
{"type":"message","message":{"role":"hookMessage","content":"hook"}}
{"type":"message","message":{"role":"bashExecution","command":"pwd","output":"secret"}}
{"type":"message","message":{"role":"assistant","content":[{"type":"toolCall","name":"bash","arguments":{"command":"ls","timeout":3}},{"type":"text","text":"done"}]}}
"#);
    assert!(rows[1].parts.iter().all(|p| p.class == Cold));
    assert_eq!(
        rows.iter().flat_map(|r| &r.parts).filter_map(|p| p.text.as_deref()).collect::<Vec<_>>(),
        ["pwd", "ls", "done"]
    );
}

#[test]
fn deepseek_producer_and_shell_dispatch_are_explicit() {
    let (_,rows)=read(Harness::Deepseek,br#"{"type":"session","id":"d","version":4,"createdAt":0,"delegationDepth":0,"isSeeded":false}
{"type":"user/message","time":0,"seq":0,"surfaceOp":"append","data":{"id":"u","role":"user","source":{"kind":"runtime-context"},"content":[{"type":"text","text":"injected"}]}}
{"type":"user/message","time":1,"seq":1,"surfaceOp":"append","data":{"id":"v","role":"user","source":{"kind":"user"},"content":[{"type":"text","text":"person"}]}}
{"type":"tool/call","time":2,"seq":2,"data":{"callId":"b","name":"bash","arguments":"{\"command\":\"pwd\",\"description\":\"secret\"}"}}
{"type":"future","seq":3,"time":3,"ignorable":true,"data":{}}
"#);
    assert_eq!(rows[1].outcome, Understood);
    assert_eq!(rows[4].outcome, KnownIgnorable);
    assert_eq!(
        rows.iter()
            .flat_map(|r| &r.parts)
            .filter_map(|p| p.text.as_deref().map(|s| (p.class, s)))
            .collect::<Vec<_>>(),
        [(User, "person"), (Agent, "pwd")]
    );
}

#[test]
fn physical_counts_outlive_diagnostic_sampling() {
    let mut bytes = b"\n".to_vec();
    bytes.extend(b"{bad}\n".repeat(150));
    bytes.extend(vec![b'x'; 1025]);
    bytes.push(b'\n');
    let (report, rows) = read(Harness::ClaudeCode, &bytes);
    assert_eq!(report.unread_records, 151);
    assert!(report.diagnostics.len() < 151);
    assert_eq!(rows[0].outcome, KnownIgnorable);
    assert_eq!(rows[150].outcome, Malformed);
    assert_eq!(rows[151].outcome, ResourceLimited);
    assert_eq!(rows[151].locator.start.0, 901);
}

#[test]
fn every_harness_distinguishes_all_five_outcomes_at_physical_addresses() {
    for (tool, header, known) in [
        (
            Harness::Codex,
            r#"{"type":"session_meta","payload":{"id":"c"}}"#,
            r#"{"type":"turn_context","payload":{"turn_id":"one"}}"#,
        ),
        (
            Harness::ClaudeCode,
            r#"{"type":"session-owner","sessionId":"cc"}"#,
            r#"{"type":"user","message":{"content":"prompt"}}"#,
        ),
        (
            Harness::Pi,
            r#"{"type":"session","version":3,"id":"p"}"#,
            r#"{"type":"message","id":"u","parentId":null,"message":{"role":"user","content":"prompt"}}"#,
        ),
        (
            Harness::Deepseek,
            r#"{"type":"session","id":"d","version":4,"createdAt":0,"isSeeded":false,"delegationDepth":0}"#,
            r#"{"type":"turn/start","seq":0,"time":0,"data":{"turn":1}}"#,
        ),
    ] {
        let bytes = format!(
            "{header}\n{known}\n\n{{\"type\":\"future\",\"seq\":1,\"id\":\"u2\",\"parentId\":\"u\"}}\n[\n{}\n",
            "x".repeat(1025)
        );
        let (report, rows) = read(tool, bytes.as_bytes());
        assert_eq!(report.unread_records, 3, "{tool}");
        assert_eq!(
            rows.iter().map(|r| r.outcome).collect::<Vec<_>>(),
            [Understood, Understood, KnownIgnorable, Opaque, Malformed, ResourceLimited],
            "{tool}"
        );
        assert_eq!(rows[5].locator.start.0 + rows[5].locator.length, bytes.len() as u64);
    }
}

#[test]
fn codex_shell_reasoning_and_repeated_native_inputs_keep_their_original_parts() {
    let (_,rows)=read(Harness::Codex,br#"{"type":"response_item","payload":{"type":"function_call","name":"shell","arguments":"{\"command\":[\"bash\",\"-lc\",\"id\"],\"workdir\":\"cold\"}"}}
{"type":"response_item","payload":{"type":"local_shell_call","action":{"type":"exec","command":["sh","-c","ls"]}}}
{"type":"response_item","payload":{"type":"reasoning","summary":[{"type":"summary_text","text":"plan"}],"content":[{"type":"reasoning_text","text":"thought"}],"encrypted_content":"cold"}}
{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"Reasoning","summary_text":["old plan"],"raw_content":["old thought"]}}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>injected</environment_context>"}]}}
{"type":"event_msg","payload":{"type":"user_message","message":"again"}}
{"type":"event_msg","payload":{"type":"user_message","message":"again"}}
"#);
    let text = rows
        .iter()
        .flat_map(|r| &r.parts)
        .filter_map(|p| p.text.as_deref().map(|s| (p.number, p.class, s)))
        .collect::<Vec<_>>();
    assert_eq!(
        text,
        [
            (0, Agent, "id"),
            (0, Agent, "ls"),
            (0, Thinking, "plan"),
            (1, Thinking, "thought"),
            (0, Thinking, "old plan"),
            (1, Thinking, "old thought"),
            (0, User, "again"),
            (0, User, "again")
        ]
    );
}

#[test]
fn deepseek_preserves_legacy_tool_results_and_excludes_unestablished_authorship() {
    let (_,legacy)=read(Harness::Deepseek,br#"{"type":"session","id":"d","version":3,"createdAt":0}
{"type":"tool/result","seq":0,"data":{"message":{"role":"user","source":{"kind":"tool"},"content":[{"type":"tool-result","content":[{"type":"text","text":"legacy output"}]}]}}}
"#);
    assert!(legacy[1].parts.iter().all(|p| p.class == Cold));
    let (_,rows)=read(Harness::Deepseek,br#"{"type":"session","id":"d","version":4,"createdAt":0,"isSeeded":false,"delegationDepth":0}
{"type":"assistant/message","seq":0,"time":0,"surfaceOp":"append","data":{"stream":[],"message":{"id":"a","role":"assistant","source":{"kind":"model","provider":"test","model":"m"},"content":[{"type":"reasoning","text":"plan"},{"type":"future","text":"cold"},{"type":"text","text":"reply"}]}}}
{"type":"tool/call","time":1,"seq":1,"data":{"callId":"p","name":"pwsh","arguments":"{\"command\":\"Get-Date\",\"description\":\"cold\"}"}}
{"type":"user/message","time":2,"seq":2,"surfaceOp":"append","data":{"id":"u","role":"user","source":{"kind":"future-producer"},"content":[{"type":"text","text":"ambiguous"}]}}
"#);
    assert_eq!(rows[1].outcome, Opaque);
    assert_eq!(
        rows[1].parts.iter().map(|p| (p.number, p.class)).collect::<Vec<_>>(),
        [(0, Thinking), (1, Unread), (2, Agent)]
    );
    assert_eq!(rows[2].parts[0].text.as_deref(), Some("Get-Date"));
    assert_eq!((rows[3].outcome, rows[3].parts[0].class), (Opaque, Cold));
}

#[test]
fn codex_model_preamble_without_ui_corroboration_is_cold_in_a_mixed_rollout() {
    let (_,rows)=read(Harness::Codex,br#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"new context producer"}]}}
{"type":"turn_context","payload":{"turn_id":"one"}}
{"type":"event_msg","payload":{"type":"user_message","message":"real request"}}
{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"reply"}]}}
{"type":"event_msg","payload":{"type":"agent_message","message":"reply"}}
"#);
    assert_eq!((rows[0].outcome, rows[0].parts[0].class), (Opaque, Cold));
    assert_eq!(rows[2].parts[0].class, User);
    assert_eq!(rows[3].parts[0].class, Agent);
    assert_eq!(rows[4].parts[0].class, Cold);
}

#[test]
fn unsupported_versions_never_publish_authored_text() {
    for (tool,bytes) in [
        (Harness::Pi, br#"{"type":"session","id":"p","version":198}
{"type":"message","message":{"role":"user","content":"ambiguous"}}
"#.as_slice()),
        (Harness::Deepseek,br#"{"type":"session","id":"d","version":198,"createdAt":1}
{"type":"user/message","seq":0,"data":{"role":"user","source":{"kind":"user"},"content":[{"type":"text","text":"ambiguous"}]}}
"#.as_slice()),
        (Harness::Codex,br#"{"type":"session_meta","payload":{"id":"c","history_mode":"future"}}
{"type":"event_msg","payload":{"type":"user_message","message":"ambiguous"}}
"#.as_slice())
    ]{
        let (report,rows)=read(tool,bytes);
        assert_eq!(report.unread_records,2);
        assert!(rows.iter().all(|r|r.outcome==Opaque && r.parts.iter().all(|p|p.text.is_none())));
    }
}

#[test]
fn pi_mixed_parts_and_claude_synthetic_messages_never_promote_tool_data() {
    let (report,rows)=read(Harness::Pi,br#"{"type":"session","version":3,"id":"p"}
{"type":"message","id":"u","parentId":null,"message":{"role":"user","content":[{"type":"image","data":"cold"},{"type":"text","text":"human"}]}}
{"type":"message","id":"a","parentId":"u","message":{"role":"assistant","content":[{"type":"thinking","thinking":"plan","thinkingSignature":"cold"},{"type":"toolCall","name":"write","arguments":{"command":"cold"}},{"type":"future","text":"cold"},{"type":"text","text":"reply"}]}}
{"type":"message","id":"r","parentId":"a","message":{"role":"toolResult","content":[{"type":"text","text":"cold"},{"type":"image","data":"cold"}]}}
"#);
    assert_eq!(report.unread_records, 1);
    assert_eq!(
        rows[1].parts.iter().map(|p| (p.number, p.class)).collect::<Vec<_>>(),
        [(0, Cold), (1, User)]
    );
    assert_eq!(
        rows[2].parts.iter().map(|p| (p.number, p.class)).collect::<Vec<_>>(),
        [(0, Thinking), (1, Cold), (2, Unread), (3, Agent)]
    );
    assert_eq!(
        rows[3].parts.iter().map(|p| (p.number, p.class)).collect::<Vec<_>>(),
        [(0, Cold), (1, Cold)]
    );
    let (report,rows)=read(Harness::ClaudeCode,br#"{"type":"user","sessionId":"s","isSidechain":true,"message":{"role":"user","content":"launch assignment"}}
{"type":"user","isCompactSummary":true,"message":{"content":"summary"}}
{"type":"user","message":{"content":"[Request interrupted by user]"}}
{"type":"api-request-blob","message":{"role":"assistant","content":[{"type":"text","text":"logged body"}]}}
{"type":"assistant","message":{"role":"user","content":[{"type":"text","text":"unknown author"}]}}
"#);
    assert_eq!(report.unread_records, 1);
    assert!(rows.iter().flat_map(|r| &r.parts).all(|p| p.class == Cold && p.text.is_none()));
}

#[test]
fn native_reasoning_spans_win_over_adjacent_ui_observations() {
    let (_,rows)=read(Harness::Codex,br#"{"type":"response_item","payload":{"type":"reasoning","summary":[{"type":"summary_text","text":"first"},{"type":"summary_text","text":"second"}]}}
{"type":"event_msg","payload":{"type":"agent_reasoning","text":"first"}}
{"type":"event_msg","payload":{"type":"agent_reasoning","text":"second"}}
{"type":"event_msg","payload":{"type":"agent_reasoning","text":"second"}}
"#);
    assert_eq!(rows[0].parts.iter().map(|p| p.class).collect::<Vec<_>>(), [Thinking, Thinking]);
    assert_eq!(
        [rows[1].parts[0].class, rows[2].parts[0].class, rows[3].parts[0].class],
        [Cold, Cold, Thinking]
    );
}
