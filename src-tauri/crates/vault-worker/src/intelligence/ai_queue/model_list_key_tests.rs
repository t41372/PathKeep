//! Responsibilities: a saved AI service's stored key reaches only the address it was saved with,
//! when Settings lists the models for an address that is still being typed.
//! Not responsible for: what the model list contains (`vault-core`'s `model_list`).
//!
//! Ways this can go wrong, written down before the fix:
//! 1. The form points a saved service at another server, and the stored key goes there.
//! 2. `http://<saved server>@<other server>/` looks like the saved server but connects to the
//!    other one.
//! 3. The kind of service changes, and the stored key goes out in the new kind's request.
//! 4. A leftover key of a service that is no longer saved goes to whatever address is asked.
//! 5. Over-blocking: a saved service moved to another path on its own server stops getting its
//!    key, or a key typed into the form is withheld from the address it was typed for.
//!
//! Another port on 127.0.0.1 stands for another server: a second host name would need a network.
use super::*;
use std::io::{BufRead, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use vault_core::{AiProviderConfig, AiProviderModelsRequest, AiRequestFormat};

const STORED: &str = "stored-secret";
const LEFTOVER: &str = "leftover-secret";

/// A model list on 127.0.0.1 that keeps the request line and headers of every request.
struct Service {
    url: String,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Service {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                log.lock().unwrap().push(head);
                // Every format's list parses an empty one: OpenAI's `data`, Anthropic's `data`.
                let body = r#"{"object":"list","data":[]}"#;
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Self { url, seen }
    }

    /// Whether any request this service got carried `secret`, in any header or in the address.
    fn got(&self, secret: &str) -> bool {
        self.seen.lock().unwrap().iter().any(|head| head.contains(secret))
    }

    fn requests(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

fn list(format: AiRequestFormat, base_url: String, provider_id: &str, api_key: Option<&str>) {
    list_ai_provider_models(&AiProviderModelsRequest {
        purpose: AiProviderPurpose::Llm,
        request_format: format,
        base_url: Some(base_url),
        provider_id: Some(provider_id.to_owned()),
        api_key: api_key.map(str::to_owned),
        api_root_only: false,
    })
    .unwrap();
}

#[test]
fn a_stored_key_goes_only_to_the_address_it_was_saved_with() {
    let _environment = crate::tests::lock_env();
    let root = tempfile::tempdir().unwrap();
    // The guard serializes these process-wide overrides and restores them after the test.
    unsafe {
        std::env::set_var(crate::tests::PROJECT_ROOT_OVERRIDE_ENV, root.path());
        std::env::set_var(crate::tests::TEST_KEYRING_OVERRIDE_ENV, root.path().join("keyring"));
    }
    let saved = Service::start();
    let other = Service::start();
    let paths = vault_core::project_paths().unwrap();
    vault_core::config::ensure_paths(&paths).unwrap();
    let mut config = AppConfig {
        initialized: true,
        archive_mode: vault_core::ArchiveMode::Plaintext,
        ..AppConfig::default()
    };
    config.ai.llm_providers = vec![AiProviderConfig {
        id: "saved".into(),
        purpose: AiProviderPurpose::Llm,
        request_format: AiRequestFormat::OpenAi,
        enabled: true,
        base_url: Some(format!("{}/v1", saved.url)),
        default_model: "model".into(),
        ..Default::default()
    }];
    vault_core::save_config(&vault_core::ControlGate::acquire(&paths), &config).unwrap();
    vault_platform::keyring_set_provider_api_key("saved", STORED).unwrap();
    vault_platform::keyring_set_provider_api_key("gone", LEFTOVER).unwrap();

    // 1. Another server.
    list(AiRequestFormat::OpenAi, format!("{}/v1", other.url), "saved", None);
    assert_eq!(other.requests(), 1);
    assert!(!other.got(STORED), "1: another server got the stored key");

    // 2. The saved server as the user name of an address on another one.
    let saved_authority = saved.url.trim_start_matches("http://");
    let other_authority = other.url.trim_start_matches("http://");
    list(
        AiRequestFormat::OpenAi,
        format!("http://{saved_authority}@{other_authority}/v1"),
        "saved",
        None,
    );
    assert_eq!(other.requests(), 2);
    assert!(!other.got(STORED), "2: an address that only names the saved server got the key");

    // 3. Another kind of service at the saved address.
    list(AiRequestFormat::Anthropic, saved.url.clone(), "saved", None);
    assert_eq!(saved.requests(), 1);
    assert!(!saved.got(STORED), "3: another kind of service got the stored key");

    // 4. A key left from a service that is no longer saved.
    list(AiRequestFormat::OpenAi, format!("{}/v1", saved.url), "gone", None);
    assert_eq!(saved.requests(), 2);
    assert!(!saved.got(LEFTOVER), "4: a service that is not saved sent its leftover key");

    // 5. Not over-blocked: another path on the saved server, and a key typed for another one.
    list(AiRequestFormat::OpenAi, format!("{}/api/v1/", saved.url), "saved", None);
    assert!(saved.got(STORED), "5: the saved server lost its key on another path");
    list(AiRequestFormat::OpenAi, format!("{}/v1", other.url), "saved", Some("typed-secret"));
    assert!(other.got("typed-secret"), "5: a typed key was withheld from its address");
    assert!(!other.got(STORED));
}
