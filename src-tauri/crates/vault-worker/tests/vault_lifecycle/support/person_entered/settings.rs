//! Settings read through the archive control, the real App Lock files and the isolated keyring.
use super::*;
use vault_core::{AppConfig, LanguagePreference, load_config};
use vault_worker::{self as w, data_kinds as kinds};

pub(super) const PROVIDER: &str = "invariant-provider";

fn change(session: &VaultSession, edit: impl FnOnce(&mut AppConfig)) {
    let vault = session.vault().unwrap();
    let mut cfg = load_config(vault.paths()).unwrap();
    edit(&mut cfg);
    w::save_user_config_with_vault(Some(&vault), &cfg, None, None).unwrap();
}

pub(super) fn portable(session: &VaultSession, sample: Option<Sample>) -> Value {
    if let Some(sample) = sample {
        change(session, |c| {
            let second = sample.second;
            c.preferred_language =
                if second { LanguagePreference::ZhCn } else { LanguagePreference::ZhTw };
            c.checkpoint_days = if second { 13 } else { 17 };
            c.capture_favicons = second;
            c.selected_profile_ids = vec![sample.mark("profile")];
            c.git_enabled = second;
            c.menu_bar_icon = !second;
            c.explorer_background_prefetch_pages = if second { 3 } else { 7 };
            c.password_kept_elsewhere = !second;
            c.insights_time_zone =
                Some(if second { "Asia/Taipei" } else { "America/Phoenix" }.into());
            c.insights_zone_kept_for = c.insights_time_zone.clone();
            c.enrichment.plugins[0].enabled = second;
            c.deterministic.modules[0].enabled = second;
            c.ai.enabled = !second;
            c.ai.semantic_index_enabled = second;
            c.ai.content_fetch_enabled = second;
            c.ai.auto_index_after_backup = second;
            c.ai.assistant_enabled = !second;
            c.ai.mcp_enabled = second;
            c.ai.skill_enabled = !second;
            c.ai.enrichment_enabled = second;
            c.ai.enrichment_plugins[0].enabled = second;
            c.ai.content_fetch_extractors[0].enabled = second;
            c.ai.content_fetch_domains =
                vec![request(json!({"domain":sample.mark("fetch")+".test","allowed":second}))];
            c.ai.assistant_system_prompt = sample.mark("system prompt");
            c.ai.retrieval_top_k = if second { 5 } else { 11 };
            c.ai.job_queue_concurrency = if second { 2 } else { 3 };
            c.ai.hybrid_rrf_k = if second { 55 } else { 65 };
            c.ai.lexical_weight = if second { 0.5 } else { 1.5 };
            c.ai.semantic_weight = if second { 1.5 } else { 0.5 };
            c.ai.starred_boost = if second { 0.2 } else { 0.3 };
            c.ai.llm_providers = vec![vault_core::AiProviderConfig {
                id: PROVIDER.into(),
                name: sample.mark("provider"),
                default_model: sample.mark("model"),
                base_url: Some("http://127.0.0.1:1".into()),
                notes: Some(sample.mark("provider note")),
                ..Default::default()
            }];
            c.ai.llm_providers[0].model_catalog = vec![sample.mark("model")];
            c.ai.llm_providers[0].enabled = true;
            c.ai.embedding_providers.push(vault_core::AiProviderConfig {
                id: sample.mark("embed"),
                name: sample.mark("encoder"),
                purpose: vault_core::AiProviderPurpose::Embedding,
                enabled: true,
                base_url: Some("http://127.0.0.1:1".into()),
                default_model: sample.mark("encoder-model"),
                dimensions: Some(if second { 384 } else { 256 }),
                ..Default::default()
            });
            c.ai.embedding_provider_id = Some(sample.mark("embed"));
            c.ai.llm_provider_id = Some(PROVIDER.into());
            c.og_image.fetch_mode = if second {
                vault_core::OgImageFetchMode::Off
            } else {
                vault_core::OgImageFetchMode::OnDemand
            };
            c.og_image.fetch_enabled = second;
            c.og_image.blocked_hosts = vec![sample.mark("blocked") + ".test"];
            c.og_image.daily_refetch_budget = if second { 7 } else { 11 };
            c.og_image.new_visit_prefetch_budget = if second { 3 } else { 5 };
            c.og_image.cleanup = vault_core::OgImageCleanupMode::TimeTtl {
                max_age_days: if second { 9 } else { 19 },
            };
        });
    }
    let mut value = json!(load_config(session.vault().unwrap().paths()).unwrap());
    // These have separate ownership, exercised by the corresponding rows.
    for key in [
        "initialized",
        "archiveMode",
        "capturePolicy",
        "dismissedAgentHints",
        "agentViewer",
        "appLock",
        "rememberDatabaseKeyInKeyring",
        "dueAfterHours",
        "scheduleCheckIntervalHours",
    ] {
        value.as_object_mut().unwrap().remove(key);
    }
    for family in ["llmProviders", "embeddingProviders"] {
        for p in value["ai"][family].as_array_mut().unwrap() {
            p.as_object_mut().unwrap().remove("apiKeySaved");
        }
    }
    value
}

pub(super) fn schedule(session: &VaultSession, sample: Option<Sample>) -> Value {
    if let Some(sample) = sample {
        change(session, |c| {
            c.due_after_hours = if sample.second { 7.0 } else { 3.0 };
            c.schedule_check_interval_hours = if sample.second { 3 } else { 2 };
        });
    }
    let c = load_config(session.vault().unwrap().paths()).unwrap();
    let plan = w::preview_schedule_plan(None, None, None).unwrap();
    json!([c.due_after_hours, c.schedule_check_interval_hours, plan.wake_interval_seconds])
}

pub(super) fn keychain(session: &VaultSession, sample: Option<Sample>) -> Value {
    if let Some(sample) = sample {
        change(session, |c| c.remember_database_key_in_keyring = sample.label != "copy");
    }
    json!(load_config(session.vault().unwrap().paths()).unwrap().remember_database_key_in_keyring)
}

pub(super) fn secret(session: &VaultSession, sample: Option<Sample>) -> Value {
    if let Some(sample) = sample {
        w::store_ai_provider_api_key(
            &request(json!({"providerId":PROVIDER,"apiKey":sample.mark("provider-key")})),
            Some(&session.vault().unwrap()),
            None,
        )
        .unwrap();
    }
    json!(vault_platform::keyring_get_provider_api_key(PROVIDER).unwrap())
}

pub(super) fn lock(session: &VaultSession, sample: Option<Sample>) -> Value {
    if let Some(sample) = sample {
        w::configure_app_lock_passcode(&request(
            json!({"passcode":sample.mark("passcode"),"recoveryHint":sample.mark("hint")}),
        ))
        .unwrap();
        change(session, |c| {
            c.app_lock.enabled = true;
            c.app_lock.idle_timeout_minutes = if sample.second { 11 } else { 17 };
        });
        w::unlock_app_ui_session(&request(
            json!({"passcode":sample.mark("passcode"),"useBiometric":false}),
        ))
        .unwrap();
    }
    let vault = session.vault().unwrap();
    let cfg = load_config(vault.paths()).unwrap();
    let secret = vault.paths().app_root.join("app-lock-passcode.json");
    json!([cfg.app_lock, std::fs::read(secret).ok().map(|b| vault_core::utils::sha256_hex(&b))])
}

pub(super) fn hints(_: &VaultSession, sample: Option<Sample>) -> Value {
    if let Some(sample) = sample {
        kinds::dismiss_hint(
            request(json!({"hint":if sample.second {"auto-delete"} else {"intro"}})),
            events(),
        )
        .unwrap();
    }
    json!(kinds::settings().unwrap().dismissed_hints)
}
pub(super) fn viewer(session: &VaultSession, sample: Option<Sample>) -> Value {
    if let Some(sample) = sample {
        let scratch = session
            .vault()
            .unwrap()
            .paths()
            .app_root
            .parent()
            .unwrap()
            .join(sample.mark("scratch"));
        kinds::viewer::set(session,request(json!({"scratchLocations":[scratch],"readerCollapseToolCalls":sample.second,"readerShowThinking":!sample.second,
            "assistantMayRead":!sample.second,"buildSemanticIndex":false,"mcpMayRead":sample.second})),events()).unwrap();
    }
    json!(load_config(session.vault().unwrap().paths()).unwrap().agent_viewer)
}

pub(super) fn encryption(session: &VaultSession, _: Option<Sample>) -> Value {
    let vault = session.vault().unwrap();
    let mode = load_config(vault.paths()).unwrap().archive_mode;
    if mode == vault_core::ArchiveMode::Plaintext {
        assert!(!vault.paths().artifact_path(vault_layout::ArtifactId::Envelope).exists());
        return json!("plaintext");
    }
    for (password, name) in [
        (crate::support::PASSWORD, "initial password"),
        (crate::support::NEW_PASSWORD, "new password"),
        (crate::support::EXPORT_PASSWORD, "move password"),
    ] {
        if vault_core::Vault::unlock_data_key(vault.paths(), password).is_ok() {
            return json!(name);
        }
    }
    panic!("encrypted archive accepts none of the fixture passwords")
}

// Setup consumes the draft. Only a first-run control can be given a value.
pub(super) fn draft(session: &VaultSession, _: Option<Sample>) -> Value {
    json!(load_config(session.vault().unwrap().paths()).unwrap().onboarding_choices)
}

#[test]
fn initialization_consumes_the_onboarding_draft() {
    let fixture = crate::support::Fixture::new(false);
    let root = fixture.sandbox.path().join("first-run");
    unsafe {
        std::env::set_var("CHB_PROJECT_ROOT", &root);
    }
    let choices = kinds::save_onboarding_choices(request(
        json!({"kinds":["browsing","agent-history"],"agentTools":["pi"],"readGit":false}),
    ))
    .unwrap();
    let paths = vault_core::project_paths_with_root(&root);
    let mut config = load_config(&paths).unwrap();
    assert_eq!(config.onboarding_choices.as_ref(), Some(&choices));
    config.initialized = true;
    let session = VaultSession::default();
    w::initialize_archive_database_with_progress(&session, &config, None, |_| {}).unwrap();
    assert_eq!(draft(&session, None), Value::Null);
    session.close_vault().unwrap();
}

pub(super) fn installed_schedule(session: &VaultSession, sample: Option<Sample>) -> Value {
    let plan = w::preview_schedule_plan(None, None, None).unwrap();
    // Linux exposes a manual systemd plan. There is no worker install to exercise there.
    if !plan.apply_supported {
        return json!("manual");
    }
    if let Some(sample) = sample {
        if sample.second {
            w::remove_schedule_plan(&plan).unwrap();
        } else {
            w::apply_schedule_plan(&plan).unwrap();
        }
    }
    let status = w::schedule_status(Some(&session.vault().unwrap()), None, None).unwrap();
    json!(!status.detected_files.is_empty())
}
