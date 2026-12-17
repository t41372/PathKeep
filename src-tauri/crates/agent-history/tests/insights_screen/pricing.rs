//! Synthetic native responses captured and queried through the Insights screen.
use super::*;

fn capture_report(root: &Path, harness: Harness, logs: &Path) -> Value {
    let a = Archive::create_unencrypted(&root.join("archive")).unwrap();
    a.backup(&[SourceRoot { harness, root: logs.into() }], &Default::default()).unwrap();
    report(&a, json!({}), "UTC", TIME, Default::default())
}

fn claude_report(responses: &[(&str, Value)]) -> Value {
    let temp = tempfile::tempdir().unwrap();
    let logs = temp.path().join("logs");
    for (i, (model, usage)) in responses.iter().enumerate() {
        let id = format!("chat-{i}");
        let mut reply = claude_reply(&id, "a", "u", "/work/report", "answer");
        reply["message"]["model"] = json!(model);
        reply["message"]["usage"] = usage.clone();
        claude_main(&logs, &id, &[claude_user(&id, "u", None, "/work/report", "question"), reply]);
    }
    capture_report(temp.path(), Harness::ClaudeCode, &logs)
}

fn assert_estimate(report: &Value, expected: f64) {
    let actual = &report["overview"]["cost"]["estimatedUsd"];
    assert!(
        actual.as_f64().is_some_and(|n| (n - expected).abs() < 1e-12),
        "expected USD {expected}, got {actual}"
    );
}

#[test]
fn advisor_and_fallback_iterations_belong_to_the_model_that_answered() {
    let r = claude_report(&[(
        "claude-opus-5-5",
        json!({
        "input_tokens":100,"output_tokens":2,"speed":"fast","inference_geo":"us",
        "iterations":[
            {"type":"message","model":null,"input_tokens":100,"output_tokens":2},
            {"type":"advisor_message","model":"claude-fable-5-2","input_tokens":200,
             "output_tokens":3,"cache_read_input_tokens":100,"cache_creation_input_tokens":30,
             "cache_creation":{"ephemeral_5m_input_tokens":10,"ephemeral_1h_input_tokens":20}},
            {"type":"fallback_message","model":null,"input_tokens":5,"output_tokens":1}
        ]}),
    )]);
    assert_eq!(r["overview"]["tokens"]["input"], 305);
    let models = r["breakdowns"]["models"].as_array().unwrap();
    let advisor = models.iter().find(|m| m["model"] == "claude-fable-5-2").unwrap();
    assert_eq!(advisor["tokens"], json!({"input":200,"output":3,"cacheRead":100,"cacheWrite":30}));
    assert_estimate(
        &r,
        (105. * 8. + 3. * 40. + 200. * 16. + 3. * 80. + 100. * 0.4 + 10. * 20. + 20. * 32.) * 1.1
            / 1e6,
    );
}

#[test]
fn haiku_prompt_counts_reads_and_writes_at_the_boundary() {
    let usage = |write| {
        json!({"input_tokens":50000,"cache_read_input_tokens":49999,
        "cache_creation_input_tokens":write,"output_tokens":100})
    };
    let r = claude_report(&[("claude-haiku-5-5", usage(1)), ("claude-haiku-5-5", usage(2))]);
    assert_estimate(
        &r,
        (50000. * 0.1 + 49999. * 0.01 + 0.125 + 50. + 50000. * 0.5 + 49999. * 0.05 + 1.25 + 250.)
            / 1e6,
    );
}

#[test]
fn synthetic_zero_is_fully_priced() {
    let r = claude_report(&[("<synthetic>", json!({"input_tokens":0,"output_tokens":0}))]);
    assert_eq!(r["overview"]["cost"]["unpricedConversations"], 0);
    assert_estimate(&r, 0.);
}

#[test]
fn only_the_exact_model_id_has_a_price() {
    let usage = json!({"output_tokens":10});
    let r =
        claude_report(&[("claude-sonnet-5", usage.clone()), ("claude-sonnet-5-preview", usage)]);
    assert_eq!(r["overview"]["cost"]["unpricedConversations"], 1);
    assert_estimate(&r, 0.0001);
}

#[test]
fn codex_priority_long_then_default_short_are_priced_per_response() {
    let temp = tempfile::tempdir().unwrap();
    let logs = temp.path().join("logs");
    let event = |kind, payload| json!({"timestamp":TIME,"type":kind,"payload":payload});
    let settings = |tier| {
        event(
            "event_msg",
            json!({"type":"thread_settings_applied","thread_settings":{"service_tier":tier}}),
        )
    };
    let meter = |total, last| {
        event(
            "event_msg",
            json!({"type":"token_count","info":{"total_token_usage":total,"last_token_usage":last}}),
        )
    };
    let long = json!({"input_tokens":272001,"cached_input_tokens":272000,"output_tokens":10,
        "reasoning_output_tokens":4,"cache_write_input_tokens":5});
    let short = json!({"input_tokens":272000,"cached_input_tokens":271999,"output_tokens":10,
        "reasoning_output_tokens":0,"cache_write_input_tokens":0});
    let both = json!({"input_tokens":544001,"cached_input_tokens":543999,"output_tokens":20,
        "reasoning_output_tokens":4,"cache_write_input_tokens":5});
    let thread = "11111111-1111-4111-8111-111111111111";
    codex_rollout(
        &logs,
        "2026-11-10T12-00-00",
        thread,
        &[
            codex_meta(thread, "/work/report"),
            codex_user("question"),
            event("turn_context", json!({"model":"gpt-6-astra"})),
            settings("priority"),
            meter(long.clone(), long),
            settings("default"),
            meter(both, short),
        ],
    );
    let r = capture_report(temp.path(), Harness::Codex, &logs);
    assert_eq!(
        r["overview"]["tokens"],
        json!({"input":2,"cacheRead":543999,"cacheWrite":5,"output":20})
    );
    assert_estimate(
        &r,
        (40. + 272000. * 4. + 10. * 150. + 5. * 50. + 10. + 271999. + 10. * 50.) / 1e6,
    );
}
