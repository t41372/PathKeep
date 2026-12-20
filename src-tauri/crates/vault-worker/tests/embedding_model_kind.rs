//! Responsibilities: exercise saved-service checks, connection reports and durable service
//! pauses against the HTTP replies LM Studio 0.4.31 gives two different unusable models.
//! Not responsible for: running LM Studio, loading models or rendering localized advice.
#[allow(dead_code)]
#[path = "agent_ai/provider.rs"]
mod provider;
#[allow(dead_code)]
#[path = "root_admission/support.rs"]
mod support;

use provider::Provider;
use serde_json::{Value, json, to_value};
use support::Fixture;
use vault_core::{
    AiProviderConfig, AiProviderPurpose, AiProviderRuntime, AiRequestFormat, ControlGate, ai_queue,
    load_config, save_config, test_provider_connection,
};
use vault_store::{Db, Priority};

const CHAT: &str = "qwen3-embedding-0.6b-dwq";
const MISSING: &str = "text-embedding-qwen3-embedding-0.6b";
const EMBEDDING: &str = "text-embedding-nomic-embed-text-v1.5";
const REFUSAL: &str = r#"{"error":"No models loaded. Please load a model in the developer page or use the 'lms load' command."}"#;
const MESSAGE: &str =
    "No models loaded. Please load a model in the developer page or use the 'lms load' command.";
const MODELS: &str = r#"{"data":[
{"id":"qwen3-embedding-0.6b-dwq","object":"model","type":"llm","publisher":"mlx-community","arch":"qwen3","compatibility_type":"mlx","quantization":"4bit","state":"loaded","max_context_length":32768,"loaded_context_length":32768},
{"id":"text-embedding-qwen3-embedding-8b","object":"model","type":"embeddings","publisher":"Qwen","arch":"qwen3","compatibility_type":"gguf","quantization":"Q4_K_M","state":"not-loaded","max_context_length":40960},
{"id":"text-embedding-nomic-embed-text-v1.5","object":"model","type":"embeddings","publisher":"nomic-ai","arch":"nomic-bert","compatibility_type":"gguf","quantization":"Q4_K_M","state":"not-loaded","max_context_length":2048},
{"id":"vision","object":"model","type":"vlm"}
],"object":"list"}"#;
const IDS: &str = r#"{"data":[{"id":"qwen3-embedding-0.6b-dwq","object":"model"},{"id":"text-embedding-nomic-embed-text-v1.5","object":"model"},{"id":"only-here","object":"model"}],"object":"list"}"#;

fn studio() -> Provider {
    Provider::with_replies(&[
        ("/v1/embeddings", 400, REFUSAL),
        ("/v1/models", 200, IDS),
        ("/api/v0/models", 200, MODELS),
        ("/wrong/models", 200, r#"{"error":"Unexpected endpoint or method. (GET /wrong/models)"}"#),
    ])
}

fn paths(server: &Provider) -> Vec<String> {
    server.requests.lock().unwrap().iter().map(|(path, _)| path.clone()).collect()
}

fn check(url: &str, purpose: &str) -> anyhow::Result<Value> {
    let request = serde_json::from_value(json!({
        "requestFormat":"lm-studio", "purpose":purpose, "apiRootOnly":true, "baseUrl":url
    }))?;
    Ok(to_value(vault_worker::list_ai_provider_models(&request)?)?)
}

#[test]
fn saved_embedding_check_keeps_root_ids_and_joins_native_kinds() {
    let server = studio();
    assert!(check(&server.url.replace("/v1", "/wrong"), "embedding").is_err());
    check(&server.url, "llm").unwrap();
    assert_eq!(paths(&server), ["/wrong/models", "/v1/models"]);
    let models = check(&server.url, "embedding").unwrap();
    assert_eq!(
        models,
        json!([
            {"id":"only-here","kind":"unknown","loaded":null,"loadedContextLength":null,"maxContextLength":null},
            {"id":CHAT,"kind":"chat","loaded":null,"loadedContextLength":null,"maxContextLength":null},
            {"id":EMBEDDING,"kind":"embedding","loaded":null,"loadedContextLength":null,"maxContextLength":null}
        ])
    );
    assert_eq!(paths(&server)[2..], ["/v1/models", "/api/v0/models"]);
}

#[test]
fn saved_embedding_check_does_not_guess_from_embed_in_an_id() {
    for server in [
        Provider::with_replies(&[("/v1/models", 200, IDS), ("/api/v0/models", 404, "")]),
        Provider::with_replies(&[("/v1/models", 200, IDS), ("/api/v0/models", 200, REFUSAL)]),
    ] {
        let models = check(&server.url, "embedding").unwrap();
        assert_eq!(models[1]["id"], CHAT);
        assert_eq!(models[1]["kind"], "unknown");
        assert_eq!(paths(&server), ["/v1/models", "/api/v0/models"]);
    }
}

fn config(url: &str, model: &str) -> AiProviderConfig {
    AiProviderConfig {
        id: "embed".into(),
        name: "LM Studio".into(),
        purpose: AiProviderPurpose::Embedding,
        request_format: AiRequestFormat::LmStudio,
        default_model: model.into(),
        base_url: Some(url.into()),
        enabled: true,
        ..Default::default()
    }
}

fn probe(config: AiProviderConfig) -> Value {
    let provider = AiProviderRuntime { config, api_key: None };
    let report = tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(test_provider_connection(&provider))
        .unwrap();
    let report = to_value(report).unwrap();
    println!("{report}");
    report
}

#[test]
fn studio_reports_a_chat_model_even_when_loaded_or_named_embedding() {
    let _fixture = Fixture::new(false);
    for model in [CHAT, "vision"] {
        let server = studio();
        let report = probe(config(&server.url, model));
        assert_eq!(report["ok"], false);
        assert_eq!(report["errorCode"], "not-embedding-model");
        assert_eq!(report["model"], model);
        assert_eq!(report["modelKind"], "chat");
        assert_eq!(report["message"], MESSAGE);
        assert_eq!(paths(&server), ["/v1/embeddings", "/api/v0/models"]);
        assert_eq!(server.requests.lock().unwrap()[0].1["model"], model);
    }
}

#[test]
fn studio_reports_missing_for_the_same_400_and_requires_an_exact_id() {
    let _fixture = Fixture::new(false);
    for model in [MISSING, "Qwen3-embedding-0.6b-dwq", "qwen3-embedding-0.6b-dwq:latest"] {
        let server = studio();
        let report = probe(config(&server.url, model));
        assert_eq!(report["errorCode"], "bad-model");
        assert_eq!(report["model"], model);
        assert!(report.get("modelKind").is_none());
        assert_eq!(report["message"], MESSAGE);
        assert_eq!(paths(&server), ["/v1/embeddings", "/api/v0/models"]);
    }
}

#[test]
fn unloaded_embedding_is_usable_and_only_failure_reads_the_list() {
    let _fixture = Fixture::new(false);
    let success = Provider::with_replies(&[("/api/v0/models", 200, MODELS)]);
    assert_eq!(probe(config(&success.url, EMBEDDING))["ok"], true);
    assert_eq!(paths(&success), ["/v1/embeddings"]);
    let server = studio();
    let report = probe(config(&server.url, EMBEDDING));
    assert_eq!(report["errorCode"], "provider-error");
    assert_eq!(report["message"], MESSAGE);
    assert_eq!(paths(&server), ["/v1/embeddings", "/api/v0/models"]);
}

#[test]
fn an_unreadable_list_preserves_the_refusal_and_no_reply_is_network_error() {
    let _fixture = Fixture::new(false);
    // Accept and close our own socket without an HTTP response.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let close = std::thread::spawn(move || drop(listener.accept().unwrap()));
    assert_eq!(probe(config(&url, CHAT))["errorCode"], "network-error");
    close.join().unwrap();
    let server = Provider::with_replies(&[
        ("/v1/embeddings", 400, REFUSAL),
        ("/api/v0/models", 503, "offline"),
        ("/v1/models", 503, "offline"),
    ]);
    let report = probe(config(&server.url, CHAT));
    assert_eq!(report["errorCode"], "provider-error");
    assert_eq!(report["message"], MESSAGE);
    assert!(report.get("modelKind").is_none());
}

#[test]
fn other_embedding_services_return_only_their_own_error_text() {
    let _fixture = Fixture::new(false);
    for format in [AiRequestFormat::OpenAi, AiRequestFormat::Ollama] {
        for (replies, expected) in [
            (
                &[("/v1/embeddings", 400, r#"{"error":{"message":"  refused by engine  "}}"#)],
                "refused by engine",
            ),
            (&[("/v1/embeddings", 500, "  engine busy\n")], "engine busy"),
            (&[("/v1/embeddings", 400, REFUSAL)], MESSAGE),
            (&[("/v1/embeddings", 200, REFUSAL)], MESSAGE),
        ] {
            let server = Provider::with_replies(replies);
            let report = probe(AiProviderConfig {
                request_format: format.clone(),
                ..config(&server.url, CHAT)
            });
            assert_eq!(report["errorCode"], "provider-error");
            assert_eq!(report["message"], expected);
            assert_eq!(paths(&server), ["/v1/embeddings"]);
        }
    }
}

#[test]
fn chat_probe_returns_service_text_without_embedding_diagnosis() {
    let _fixture = Fixture::new(false);
    let server = Provider::with_replies(&[("/v1/chat/completions", 400, REFUSAL)]);
    let report =
        probe(AiProviderConfig { purpose: AiProviderPurpose::Llm, ..config(&server.url, CHAT) });
    assert_eq!(report["errorCode"], "provider-error");
    assert_eq!(report["message"], MESSAGE);
    assert_eq!(paths(&server), ["/v1/chat/completions"]);
}

fn assert_service_pause(vault: &vault_core::Vault, attempt: u32, reason: &Value) {
    let status = to_value(vault_core::ai_queue_status(vault).unwrap()).unwrap();
    let build = &status["semanticIndex"]["build"];
    let task = &status["recentJobs"][0];
    println!("{build}\n{task}");
    assert_eq!(task["attempt"], attempt);
    assert_eq!(task["errorCode"], "service-unavailable");
    for item in [build, task] {
        assert_eq!(item["state"], "paused");
        assert_eq!(item["pausedBy"], "service");
        assert_eq!(&item["modelError"], reason);
    }
    assert_eq!(build["pauseMessage"], MESSAGE);
    assert_eq!(task["errorMessage"], MESSAGE);
}

#[test]
fn service_pause_keeps_the_model_verdict_in_settings_and_tasks_until_replay() {
    let request_pair = ["/v1/embeddings", "/api/v0/models"];
    for (model, attempts, reason) in [
        (CHAT, 1, json!({"errorCode":"not-embedding-model","model":CHAT,"modelKind":"chat"})),
        (MISSING, 1, json!({"errorCode":"bad-model","model":MISSING})),
        (EMBEDDING, 3, Value::Null),
    ] {
        let f = Fixture::new(true);
        f.browser_checkpoint();
        let server = studio();
        let mut cfg = load_config(&f.paths()).unwrap();
        cfg.ai.enabled = true;
        cfg.ai.job_queue_paused = false;
        cfg.ai.semantic_index_enabled = true;
        cfg.ai.embedding_provider_id = Some("embed".into());
        cfg.ai.embedding_providers = vec![config(&server.url, model)];
        save_config(&ControlGate::acquire(&f.paths()), &cfg).unwrap();
        let vault = f.vault().with_config(cfg);
        let job = ai_queue::request_index_job(&vault, &Default::default(), false).unwrap().unwrap();
        assert_eq!(job.max_attempts, 3);
        for attempt in 1..=attempts {
            let status = vault_worker::run_ai_queue_jobs(&vault, None, Some(1)).unwrap();
            let task = &status.recent_jobs[0];
            assert_eq!(task.attempt, attempt, "{task:?}");
            assert_eq!(task.error_code.as_deref(), Some("service-unavailable"), "{task:?}");
            if attempt == attempts {
                break;
            }
            assert_eq!(task.state, "queued");
            assert!(to_value(task).unwrap().get("modelError").is_none());
            // Both timestamps come from the same outcome write. Check the backoff before
            // moving the retry forward so the test never sleeps through it.
            let settled =
                chrono::DateTime::parse_from_rfc3339(task.heartbeat_at.as_ref().unwrap()).unwrap();
            let retry = chrono::DateTime::parse_from_rfc3339(&task.available_at).unwrap();
            assert_eq!((retry - settled).num_seconds(), if attempt == 1 { 30 } else { 60 });
            vault
                .store()
                .write(Db::Intelligence, Priority::Interactive, move |s| {
                    s.execute("UPDATE ai_jobs SET available_at=created_at WHERE id=?1", [job.id])?;
                    Ok(())
                })
                .unwrap();
        }
        assert_service_pause(&vault, attempts, &reason);
        assert_eq!(paths(&server), request_pair.repeat(attempts as usize));

        let replay = ai_queue::replay_ai_job(&vault, job.id, false).unwrap();
        assert_eq!(replay.state, "queued");
        assert_eq!(replay.attempt, 0);
        assert!(to_value(replay).unwrap().get("modelError").is_none());
        let state = to_value(vault_core::semantic_index::load_state(&vault).unwrap()).unwrap();
        assert!(state["build"].get("modelError").is_none());

        if !reason.is_null() {
            vault_worker::run_ai_queue_jobs(&vault, None, Some(1)).unwrap();
            assert_service_pause(&vault, 1, &reason);
            assert_eq!(paths(&server), request_pair.repeat(2));
        }
    }
}

#[test]
fn studio_list_outweighs_error_words_and_preserves_known_fallback_codes() {
    let _fixture = Fixture::new(false);
    let server = Provider::with_replies(&[
        ("/v1/embeddings", 200, r#"{"error":"Unexpected endpoint or method. (POST /embeddings)"}"#),
        ("/api/v0/models", 200, MODELS),
    ]);
    assert_eq!(probe(config(&server.url, EMBEDDING))["errorCode"], "bad-endpoint");
    let server = Provider::with_replies(&[
        ("/v1/embeddings", 400, r#"{"error":{"message":"model not found"}}"#),
        ("/api/v0/models", 200, MODELS),
    ]);
    assert_eq!(probe(config(&server.url, CHAT))["errorCode"], "not-embedding-model");
}
