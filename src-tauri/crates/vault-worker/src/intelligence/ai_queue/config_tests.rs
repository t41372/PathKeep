//! Responsibilities: a failed build of a newly chosen model leaves the complete index of the
//! model chosen before serving, untouched, after services change while unlocked.
//! Not responsible for: provider quality. Failure cases: the worker resolves the provider from
//! fresh settings but keeps or removes indexes by the Vault's stale ones, so the complete
//! fallback is removed as unconfigured; or the failed build is recorded as ready.
//! Provider resolution must also use an isolated keyring: a headless native secret service can
//! stall before the replacement reaches HTTP, hiding the intended failure behind a timeout.
use super::*;
use std::io::{BufRead, Read, Write};
use std::net::TcpListener;
use vault_core::{AiProviderConfig, AiProviderRuntime};
use vault_store::{Db, Priority};

#[test]
fn fresh_execution_settings_protect_a_complete_fallback_from_a_failed_new_model() {
    let _environment = crate::tests::lock_env();
    let keyring = tempfile::tempdir().unwrap();
    // The guard serializes this process-wide override and restores it after the test.
    unsafe {
        std::env::set_var(crate::tests::TEST_KEYRING_OVERRIDE_ENV, keyring.path());
    }
    let vault = vault_core::Vault::open_temp().unwrap();
    vault.store().write(Db::Archive,Priority::Batch,|s| {
        s.execute("INSERT INTO source_profiles(id,browser_kind,profile_name,profile_path,profile_key,discovered_at) VALUES(1,'chrome','Default','/fixture','profile','')",())?;
        for id in 1..=2_i64 {
            let url=format!("https://fixture.test/{id}");
            s.execute("INSERT INTO pages(id,url,canonical_url,registrable_domain) VALUES(?1,?2,?2,'fixture.test')",vault_store::params![id,url.as_str()])?;
            s.execute("INSERT INTO urls(id,page_id,url,title,source_profile_id,created_by_run_id,first_visit_ms,first_visit_iso,last_visit_ms,last_visit_iso) VALUES(?1,?1,?2,?2,1,0,?1,'2026-10-29T00:00:00Z',?1,'2026-10-29T00:00:00Z')",vault_store::params![id,url.as_str()])?;
            s.execute("INSERT INTO visits(id,url_id,source_profile_id,created_by_run_id,visit_time_ms,visit_time_iso) VALUES(?1,?1,1,0,?1,'2026-10-29T00:00:00Z')",[id])?;
        }
        s.execute("UPDATE archive_totals SET value=2 WHERE name='visits'",())?;Ok(())
    }).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stopped = stop.clone();
    let service = std::thread::spawn(move || {
        // Every text of model `before` gets a vector; model `after` gets a fatal response.
        // Every request reaches this real local HTTP endpoint. Returns how many each model got.
        let (mut before, mut after) = (0, 0);
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while !stopped.load(std::sync::atomic::Ordering::SeqCst) {
            assert!(std::time::Instant::now() < deadline, "the fixture service waited too long");
            let mut stream = match listener.accept() {
                Ok((stream, _)) => stream,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(error) => panic!("accept fixture request: {error}"),
            };
            // macOS hands the listener's non-blocking mode to the accepted socket, and a read
            // that beats the request there fails instead of waiting for the timeout below.
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let request: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let inputs = request["input"].as_array().map_or(1, Vec::len);
            let (status, body) = match request["model"].as_str() {
                Some("before") => {
                    before += 1;
                    let data = (0..inputs)
                        .map(|index| serde_json::json!({"object":"embedding","index":index,"embedding":[1.0,0.0,0.0]}))
                        .collect::<Vec<_>>();
                    ("200 OK", serde_json::json!({"object":"list","model":"before","data":data,"usage":{"prompt_tokens":1,"total_tokens":1}}).to_string())
                }
                Some("after") => {
                    after += 1;
                    (
                        "400 Bad Request",
                        r#"{"error":{"message":"fixture rejected input"}}"#.to_owned(),
                    )
                }
                other => panic!("unexpected model {other:?}"),
            };
            write!(stream,"HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
        (before, after)
    });
    let provider = AiProviderConfig {
        id: "added-after-open".into(),
        default_model: "before".into(),
        purpose: AiProviderPurpose::Embedding,
        enabled: true,
        base_url: Some(format!("http://{address}/v1")),
        ..Default::default()
    };
    let mut config = vault.config().clone();
    config.initialized = true;
    config.ai.enabled = true;
    config.ai.semantic_index_enabled = true;
    config.ai.embedding_provider_id = Some(provider.id.clone());
    config.ai.embedding_providers = vec![provider.clone()];
    let current = vault.with_config(config.clone());
    let request = AiIndexRequest { provider_id: Some(provider.id.clone()), ..Default::default() };
    tokio_runtime()
        .unwrap()
        .block_on(vault_core::build_ai_index(
            &current,
            &AiProviderRuntime { config: provider.clone(), api_key: None },
            &request,
        ))
        .unwrap();
    let before = vault_core::ai::page_vectors::current(&current, &provider.id, "before")
        .unwrap()
        .expect("the first model's index is published");
    assert!(before.complete && before.pages == 2, "{before:?}");

    // Services change while unlocked: the Vault still has the settings it opened with.
    config.ai.embedding_providers[0].default_model = "after".into();
    let current = vault.with_config(config.clone());
    let job = ai_queue::enqueue_index_job(&current, &request, false).unwrap();
    let claimed = ai_queue::claim_ai_job_by_id(&current, job.id, 300).unwrap().unwrap();
    let error = execute_claimed_index_job(&vault, vault.paths(), &config, None, claimed, &request)
        .expect_err("the replacement must fail on the fixture's response");
    assert!(
        format!("{error:#}").contains("fixture rejected input"),
        "expected the fixture's HTTP failure, received {error:#}"
    );
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let (asked_before, asked_after) = service.join().unwrap();
    assert!(asked_before >= 1 && asked_after >= 1, "{asked_before} / {asked_after}");

    assert_eq!(
        vault_core::ai::page_vectors::current(&current, &provider.id, "before").unwrap(),
        Some(before),
        "the complete index of the model chosen before is kept as it was"
    );
    let after = vault_core::ai::page_vectors::current(&current, &provider.id, "after").unwrap();
    assert!(after.as_ref().is_none_or(|g| !g.complete), "{after:?}");
    vault
        .store()
        .read(Db::Intelligence, move |s| {
            assert_eq!(
                s.query_one("SELECT state FROM ai_index_ledger WHERE model='before'", (), |r| {
                    Ok(r.get::<String>(0)?)
                })?,
                "ready"
            );
            assert_ne!(
                s.query_one("SELECT state FROM ai_index_ledger WHERE model='after'", (), |r| {
                    Ok(r.get::<String>(0)?)
                })?,
                "ready",
                "a failed first build is not ready"
            );
            Ok(())
        })
        .unwrap();
    assert_eq!(
        vault_core::semantic_index::load_state(&current).unwrap().serving.unwrap().model,
        "before"
    );
}
