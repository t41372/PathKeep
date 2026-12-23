//! Failure modes: the second kind loses its last-on protection, changing unrelated settings
//! manufactures consent, previews attach or write a store, or cancellation loses its terminal.
#[allow(dead_code)]
#[path = "root_admission/support.rs"]
mod support;
use serde_json::{from_value, json, to_value};
use support::Fixture;
use vault_core::{CapturePolicy, ControlGate, DataKind, KindState, load_config, save_config};
use vault_worker::data_kinds::{self as kinds, Refusal, preview};

#[test]
fn either_kind_as_last_on_is_protected_with_every_other_state() {
    let fixture = Fixture::new(true);
    source_rules::grant(&fixture);
    for (kind, other) in
        [(DataKind::Browsing, DataKind::AgentHistory), (DataKind::AgentHistory, DataKind::Browsing)]
    {
        for other_state in [KindState::On, KindState::Paused, KindState::Off] {
            for state in [KindState::Off, KindState::Paused] {
                let mut config = load_config(&fixture.paths()).unwrap();
                config.capture_policy = match kind {
                    DataKind::Browsing => {
                        CapturePolicy { agent_history: other_state, ..Default::default() }
                    }
                    DataKind::AgentHistory => CapturePolicy {
                        agent_history: KindState::On,
                        browsing: other_state,
                        ..Default::default()
                    },
                };
                config.selected_profile_ids = vec!["chrome:Default".into()];
                config.capture_policy.selection_ref = Some("chosen".into());
                config.capture_policy.enabled_tools.insert(vault_core::AgentTool::Pi);
                save_config(&ControlGate::acquire(&fixture.paths()), &config).unwrap();
                let request = kinds::SetState {
                    kind,
                    state,
                    expected_policy_token: config.capture_policy.token(),
                };
                let mut changed = Vec::new();
                let result =
                    kinds::set_state(&fixture.session, request, |event| changed.push(event));
                let current = kinds::settings().unwrap();
                if other_state == KindState::On {
                    let response = result.unwrap();
                    assert_eq!(response.snapshot.policy_token, current.policy_token);
                    assert_eq!(current.policy.state(kind), state);
                    assert_eq!(changed.len(), 1);
                    assert_eq!(
                        to_value(&changed[0]).unwrap(),
                        json!({"policyToken":current.policy_token,"changedKinds":[kind]})
                    );
                } else {
                    assert_eq!(
                        result.unwrap_err().downcast::<Refusal>().unwrap().code(),
                        "last-active-kind"
                    );
                    assert_eq!(current.policy, config.capture_policy);
                    assert!(changed.is_empty());
                }
                assert_eq!(current.policy.state(other), other_state);
            }
        }
    }
}

#[test]
fn preview_reads_on_the_target_volume_and_writes_no_capture_rows() {
    use vault_store::Db;
    let fixture = Fixture::new(true);
    let source = fixture.temp.path().join("pi-sessions");
    std::fs::create_dir(&source).unwrap();
    for i in 0..270 {
        std::fs::write(source.join(format!("{i}.jsonl")), b"ignored").unwrap()
    }
    let before = fixture.observe();
    let request = || {
        from_value(json!({"purpose":"onboarding","pickedFolder":{"tool":"pi","path":source}}))
            .unwrap()
    };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let before_free = fs4::available_space(&fixture.root).unwrap();
        let mut frames = preview::start(&fixture.session, request()).unwrap();
        let mut finished = false;
        while let Some(frame) = frames.next_frame().await {
            if frame["type"] == "finished" {
                let payload = &frame["payload"];
                assert_eq!(payload["totals"]["files"], "270");
                let available = payload["availableBytes"].as_str().unwrap().parse::<u64>().unwrap();
                let after_free = fs4::available_space(&fixture.root).unwrap();
                // Target-volume readings can change while the rest of the machine writes.
                assert!(
                    available.abs_diff(before_free).min(available.abs_diff(after_free))
                        < 64 * 1024 * 1024
                );
                let id = payload["previewId"].as_str().unwrap();
                let root = payload["rows"][0]["rootId"].as_str().unwrap().to_owned();
                assert_eq!(preview::reviewed_sources(id, &[root]).unwrap()[0].root, source);
                let root = payload["rows"][0]["rootId"].as_str().unwrap().to_owned();
                std::fs::rename(&source, source.with_extension("previous")).unwrap();
                std::fs::create_dir(&source).unwrap();
                assert_eq!(
                    preview::reviewed_sources(id, &[root])
                        .unwrap_err()
                        .downcast::<Refusal>()
                        .unwrap()
                        .code(),
                    "root-changed"
                );
                finished = true;
            }
        }
        assert!(finished);
        let mut cancelled = preview::start(&fixture.session, request()).unwrap();
        let ack = preview::cancel(
            from_value(json!({"requestIdOrStreamId":cancelled.started.stream_id})).unwrap(),
        )
        .unwrap();
        assert_eq!(ack, json!({"state":"cancelled"}));
        assert_eq!(cancelled.next_frame().await.unwrap()["type"], "cancelled");
        assert!(cancelled.next_frame().await.is_none());
    });
    let rows=fixture.vault().store().read(Db::AgentHistoryEvidence,|s|s.query_one(
        "SELECT (SELECT count(*) FROM ah_sources)+(SELECT count(*) FROM ah_revisions)+(SELECT count(*) FROM ah_backup_runs)",(),|r|Ok(r.get::<i64>(0)?))).unwrap();
    assert_eq!(rows, 0);
    assert_eq!(before, fixture.observe());
}

#[test]
fn uninitialized_kinds_omit_the_reader_repair_flag() {
    let fixture = Fixture::new(false);
    let list = to_value(kinds::list(&fixture.session).unwrap()).unwrap();
    for row in list["kinds"].as_array().unwrap() {
        assert_eq!(row["availability"], "not-initialized");
        assert!(row.get("readerRebuildRequired").is_none());
    }
}

#[test]
fn damaged_role_has_unknown_inventory_while_browsing_stays_readable() {
    use vault_store::Db;
    let mut fixture = Fixture::new(true);
    fixture.session.close_vault().unwrap();
    drop(fixture.vault.take());
    std::fs::remove_file(fixture.root.join(vault_layout::database_path(Db::AgentHistoryEvidence)))
        .unwrap();
    let result = to_value(kinds::list(&fixture.session).unwrap()).unwrap();
    assert_eq!(result["kinds"][0]["availability"], "available");
    let agent = &result["kinds"][1];
    assert_eq!(agent["state"], "off");
    assert_eq!(agent["availability"], "unavailable");
    assert_eq!(agent["hasSavedData"], serde_json::Value::Null);
    assert!(agent.get("archiveCount").is_none());
    assert!(agent.get("readerRebuildRequired").is_none());
    assert_eq!(agent["failure"]["role"], "evidence");
    assert_eq!(agent["failure"]["reason"], "archive-store-missing");
}

#[allow(dead_code)]
#[path = "../../agent-history/tests/support/fixtures.rs"]
mod fixtures;
#[path = "../../agent-history/tests/support/native.rs"]
mod native;

fn write(path: &std::path::Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn native_home_presence_and_one_complete_four_tool_preview() {
    const CHILD: &str = "PATHKEEP_NATIVE_PREVIEW_FIXTURE";
    let Some(home) = std::env::var_os(CHILD) else {
        let home = tempfile::tempdir().unwrap();
        let fixture = fixtures::Fixture::four_harnesses(home.path());
        for i in 0..260 {
            native::claude_main(&fixture.roots[0].1, &format!("case-{i}"), &[]);
        }
        native::claude_upload(&fixture.roots[0].1, "case-0", "proof", b"ancillary");
        for ((_, source), name) in
            fixture.roots.iter().zip([".claude", ".codex", ".pi/agent", ".dsh"])
        {
            let dest = home.path().join(name);
            std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
            std::fs::rename(source, dest).unwrap();
        }
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .current_dir(home.path())
            .args([
                "--exact",
                "native_home_presence_and_one_complete_four_tool_preview",
                "--nocapture",
            ])
            .env(CHILD, home.path())
            .env("CHB_AGENT_TOOLS_HOME", home.path())
            .status()
            .unwrap();
        assert!(result.success());
        return;
    };
    let archive = Fixture::new(true);
    let before = archive.observe();
    // Fixture::new isolates all worker tests by default. Use this child's populated fixture.
    unsafe {
        std::env::set_var("CHB_AGENT_TOOLS_HOME", &home);
    }
    let detected =
        preview::detect(from_value(json!({"kinds":["agent-history"]})).unwrap(), None).unwrap();
    let home = std::path::PathBuf::from(home);
    let roots = detected["sources"].as_array().unwrap();
    // Every tool's folder in discovery order; only the four the fixture populated are found.
    #[cfg(windows)]
    let devin = "devin/cli";
    #[cfg(not(windows))]
    let devin = ".local/share/devin/cli";
    let expected = [
        ".claude",
        ".codex",
        ".pi/agent",
        ".dsh",
        devin,
        ".gemini/antigravity",
        ".gemini/antigravity-cli",
        ".gemini/antigravity-ide",
        ".gemini/antigravity-backup",
        "Claude",
    ]
    .map(|p| home.join(p));
    assert_eq!(
        roots
            .iter()
            .map(|r| std::path::PathBuf::from(r["path"].as_str().unwrap()))
            .collect::<Vec<_>>(),
        expected
    );
    let root_count = expected.len();
    assert_eq!(roots.iter().filter(|r| r["found"] == true).count(), 4);
    let ids: Vec<_> = roots.iter().map(|r| &r["rootIds"][0]).collect();
    let mut frames = preview::start(
        &archive.session,
        from_value(json!({"purpose":"enable","rootIds":ids})).unwrap(),
    )
    .unwrap();
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        while let Some(frame) = frames.next_frame().await {
            if frame["type"] == "finished" {
                let report = &frame["payload"];
                assert_eq!(report["rows"].as_array().unwrap().len(), root_count);

                assert_eq!(report["byTool"]["claude-code"]["files"], "262");
                assert_eq!(report["byTool"]["claude-code"]["ancillaryFiles"], "1");
                assert_eq!(report["byTool"]["codex"]["readableRoots"], 1);
                assert_eq!(report["byTool"]["codex"]["roots"], 1);
                assert!(
                    report["byTool"]["deepseek"]["compressedBytes"]
                        .as_str()
                        .unwrap()
                        .parse::<u64>()
                        .unwrap()
                        > 0
                );
                assert!(report["totals"]["files"].as_str().unwrap().parse::<u64>().unwrap() > 262);
                return;
            }
        }
        panic!("missing final inventory")
    });
    assert_eq!(before, archive.observe());
}

#[path = "app_surface/backup.rs"]
mod backup;

#[test]
#[cfg(debug_assertions)]
fn debug_agent_delays_apply_inside_the_native_loops() {
    use agent_history::{Harness, SourceRoot, capture::inventory_root};
    use std::time::{Duration, Instant};
    let name = "debug_agent_delays_apply_inside_the_native_loops";
    if std::env::var_os("PATHKEEP_DELAY_TEST_CHILD").is_none() {
        assert!(
            std::process::Command::new(std::env::current_exe().unwrap())
                // A parallel fixture may have temporarily changed the parent process cwd.
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .args(["--exact", name])
                .env("PATHKEEP_DELAY_TEST_CHILD", "1")
                .env("PATHKEEP_TEST_AGENT_PREVIEW_ENTRY_DELAY_US", "60000")
                .env("PATHKEEP_TEST_AGENT_CAPTURE_FILE_DELAY_US", "300000")
                .status()
                .unwrap()
                .success()
        );
        return;
    }
    let f = Fixture::new(true);
    let root = f.temp.path().join("claude");
    for id in ["one", "two", "three"] {
        native::claude_main(&root, id, &[native::claude_user(id, "u", None, "/synthetic", "body")]);
    }
    let source = SourceRoot { root, harness: Harness::ClaudeCode };
    let start = Instant::now();
    let row = inventory_root(&source, &Default::default(), |_| {}).unwrap();
    assert_eq!(row.counts.files, 3);
    assert!(start.elapsed() >= Duration::from_millis(180), "preview skipped its per-entry delay");
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let request = || {
        from_value(
            json!({"purpose":"enable","pickedFolder":{"path":source.root,"tool":"claude-code"}}),
        )
        .unwrap()
    };
    let mut walk = preview::start(&f.session, request()).unwrap();
    runtime.block_on(async {
        loop {
            let event = walk.next_frame().await.unwrap();
            if event["type"] == "progress" && event["payload"]["done"] != "0" {
                break;
            }
        }
        preview::cancel(from_value(json!({"requestIdOrStreamId":walk.started.stream_id})).unwrap())
            .unwrap();
        assert_eq!(walk.next_frame().await.unwrap()["type"], "cancelled");
    });
    // Change the directory after a paced, nonzero progress frame. A pinned
    // preview can finish counting the old folder, but cannot grant the new one.
    let replacement = f.temp.path().join("replacement");
    write(&replacement.join("projects/other/decoy.jsonl"), &[b'x'; 8192]);
    let original = f.temp.path().join("original");
    let mut swapping = preview::start(&f.session, request()).unwrap();
    runtime.block_on(async {
        let mut attempted = false;
        let mut exchanged = false;
        loop {
            let frame = swapping.next_frame().await.unwrap();
            if !attempted && frame["type"] == "progress" && frame["payload"]["done"] != "0" {
                attempted = true;
                match std::fs::rename(&source.root, &original) {
                    Ok(()) => {
                        std::fs::rename(&replacement, &source.root).unwrap();
                        exchanged = true;
                    }
                    Err(e) if cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {}
                    Err(e) => panic!("replace preview folder: {e}"),
                }
            }
            if frame["type"] == "finished" {
                assert!(attempted);
                let report = &frame["payload"];
                assert_eq!(report["totals"]["files"], row.counts.files.to_string());
                assert_eq!(report["totals"]["sourceBytes"], row.counts.source_bytes.to_string());
                if exchanged {
                    assert_eq!(report["rows"][0]["reason"], "root-changed");
                    assert_eq!(report["rows"][0]["readable"], false);
                    assert!(
                        preview::reviewed_sources(
                            report["previewId"].as_str().unwrap(),
                            std::slice::from_ref(&row.root_id)
                        )
                        .is_err()
                    );
                    std::fs::rename(&source.root, &replacement).unwrap();
                    std::fs::rename(&original, &source.root).unwrap();
                }
                break;
            }
        }
    });
    // Observe a real first save. The listener only sends; capture continues
    // independently while the caller checks the active task and requests cancel.
    let mut reviewed = preview::start(&f.session, request()).unwrap();
    let review = runtime.block_on(async {
        loop {
            let frame = reviewed.next_frame().await.unwrap();
            if frame["type"] == "finished" {
                break frame["payload"].clone();
            }
        }
    });
    let (send, receive) = std::sync::mpsc::channel();
    let req=from_value(json!({"previewId":review["previewId"],"selectedRootIds":[review["rows"][0]["rootId"]],
        "expectedPolicyToken":kinds::settings().unwrap().policy_token,"readGit":false,"requestId":uuid::Uuid::new_v4().to_string()})).unwrap();
    let first = kinds::backups::enable(
        &f.session,
        req,
        std::sync::Arc::new(move |name, payload| {
            if matches!(name, "pathkeep://kind-backup-progress" | "pathkeep://kind-backup-finished")
            {
                let _ = send.send((name, Instant::now(), payload));
            }
        }),
    )
    .unwrap();
    let (_, discovered, p) = receive.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(p["phase"], "discovery");
    let (_, committed, p) = receive.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(p["unit"], "bytes");
    assert!(p["total"].is_null());
    assert!(committed.duration_since(discovered) >= Duration::from_millis(300));
    let active = kinds::backups::task_summary(&f.session, from_value(json!({})).unwrap()).unwrap();
    let row = &active["running"][0];
    assert_eq!(row["taskId"], first["firstSave"]["taskId"]);
    let stop=from_value(json!({"taskId":row["taskId"],"action":"cancel","expectedToken":row["snapshotToken"],"requestId":uuid::Uuid::new_v4().to_string()})).unwrap();
    kinds::backups::control(&f.session, stop, std::sync::Arc::new(|_, _| {})).unwrap();
    loop {
        let (name, _, report) = receive.recv_timeout(Duration::from_secs(10)).unwrap();
        if name == "pathkeep://kind-backup-finished" {
            assert_eq!(report["result"], "interrupted");
            let prefix =
                report["summary"]["filesCaptured"].as_str().unwrap().parse::<usize>().unwrap();
            assert!((1..3).contains(&prefix));
            break;
        }
    }
}

#[test]
fn paused_without_a_grant_can_only_activate_via_a_readable_preview() {
    let f = Fixture::new(true);
    let pause = || {
        kinds::set_state(&f.session,from_value(json!({"kind":"agent-history","state":"paused","expectedPolicyToken":kinds::settings().unwrap().policy_token})).unwrap(),|_|{}).unwrap()
    };
    let snapshot = to_value(pause()).unwrap();
    assert_eq!(snapshot["kinds"][1]["hasBackupSource"], false);
    let source = f.temp.path().join("pi");
    fixtures::pi(&source, "/synthetic", "review", "saved");
    let preview = || {
        let mut stream = preview::start(
            &f.session,
            from_value(json!({"purpose":"enable","pickedFolder":{"path":source,"tool":"pi"}}))
                .unwrap(),
        )
        .unwrap();
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(
            async {
                loop {
                    let frame = stream.next_frame().await.unwrap();
                    if frame["type"] == "finished" {
                        break frame["payload"].clone();
                    }
                }
            },
        )
    };
    let review = preview();
    let root_ids = json!([review["rows"][0]["rootId"]]);
    let token = snapshot["policyToken"].clone();
    assert_eq!(kinds::update_sources(&f.session,from_value(json!({"previewId":review["previewId"],"expectedToken":token,"selectedRootIds":root_ids,"toolChanges":{"pi":true}})).unwrap(),|_|{}).unwrap_err().to_string(),"enable-preview-required");
    let enable = |review: &serde_json::Value| {
        kinds::backups::enable(&f.session,from_value(json!({"previewId":review["previewId"],"expectedPolicyToken":token,"selectedRootIds":root_ids,"readGit":false,"requestId":uuid::Uuid::new_v4().to_string()})).unwrap(),std::sync::Arc::new(|_,_|{}))
    };
    let hidden = source.with_extension("offline");
    std::fs::rename(&source, &hidden).unwrap();
    assert_eq!(enable(&review).unwrap_err().to_string(), "root-changed");
    assert_eq!(to_value(kinds::list(&f.session).unwrap()).unwrap()["kinds"][1]["state"], "paused");
    std::fs::rename(hidden, &source).unwrap();
    assert_eq!(enable(&preview()).unwrap()["state"], "on");
    assert_eq!(to_value(pause()).unwrap()["kinds"][1]["hasBackupSource"], true);
    f.session.close_vault().unwrap();
}

#[path = "app_surface/outcomes.rs"]
mod outcomes;

#[path = "app_surface/conversations.rs"]
mod conversations;
#[path = "app_surface/source_rules.rs"]
mod source_rules;

#[path = "app_surface/needs_a_look.rs"]
mod needs_a_look;
#[path = "app_surface/screen_gaps.rs"]
mod screen_gaps;

#[cfg(unix)]
#[test]
fn attachment_groups_cover_one_conversation_beyond_the_warning_sample_limit() {
    use std::os::unix::fs::PermissionsExt;
    use vault_worker::data_kinds::backups;

    let f = Fixture::new(true);
    let root = f.temp.path().join("codex");
    let private = root.join("private");
    let mut images = Vec::new();
    for n in 0..140 {
        let path = format!("private/{n}.png");
        write(&root.join(&path), b"unreadable");
        images.push(path);
    }
    images.push("deleted.png".into());
    native::codex_rollout(
        &root,
        native::TIME,
        "chat",
        &[
            native::codex_meta("chat", "/p"),
            json!({"type":"event_msg","payload":{"type":"user_message","message":"Compare these","local_images":images}}),
        ],
    );
    let grant = outcomes::review(&f, &root, "codex");
    std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o000)).unwrap();
    let denied = std::fs::File::open(private.join("0.png")).is_err();
    let (_, run) = outcomes::finished(&f, |e| {
        backups::enable(&f.session, outcomes::enable_request(&grant), e)
    });
    std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o700)).unwrap();
    if denied {
        assert_eq!(run["warnings"].as_array().unwrap().len(), 50);
        assert_eq!(
            run["warningGroups"],
            json!([{"tool":"codex","code":"attachment_not_retained","detail":"authority_unavailable","count":"140"}])
        );
    }
    assert_eq!(
        run["noteGroups"],
        json!([{"tool":"codex","code":"attachment_not_retained","detail":"missing","count":"1"}])
    );
}
