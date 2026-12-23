//! The task list distinguishes loss of selected bytes from limits of the parser.
//! All samples use native files and real owner completion events.
use super::*;
use serde_json::Value;
use std::{
    path::Path,
    sync::{Arc, mpsc},
    time::Duration,
};
use vault_worker::data_kinds::backups;

pub(super) fn review(f: &Fixture, root: &Path, tool: &str) -> Value {
    let mut frames = preview::start(
        &f.session,
        from_value(json!({"purpose":"enable","pickedFolder":{"tool":tool,"path":root}})).unwrap(),
    )
    .unwrap();
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        loop {
            let frame = frames.next_frame().await.unwrap();
            if frame["type"] == "finished" {
                break frame["payload"].clone();
            }
        }
    })
}
pub(super) fn enable_request(p: &Value) -> backups::Enable {
    from_value(json!({"previewId":p["previewId"],"selectedRootIds":[p["rows"][0]["rootId"]],"readGit":false,
        "expectedPolicyToken":kinds::settings().unwrap().policy_token,"requestId":uuid::Uuid::new_v4().to_string()})).unwrap()
}
pub(super) fn finished(
    f: &Fixture,
    submit: impl FnOnce(backups::Events) -> anyhow::Result<Value>,
) -> (Value, Value) {
    let (tx, rx) = mpsc::channel();
    submit(Arc::new(move |name, event| {
        if name == "pathkeep://kind-backup-finished" {
            tx.send(event).unwrap();
        }
    }))
    .unwrap();
    let event = rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let rows = backups::tasks(&f.session, from_value(json!({"group":"today","limit":20})).unwrap())
        .unwrap();
    let task = rows["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["taskId"] == event["taskId"])
        .unwrap()
        .clone();
    let run = backups::get_run(&f.session, from_value(json!({"runRef":task["runRef"]})).unwrap())
        .unwrap();
    assert_eq!(run["result"], event["result"]);
    (task, run)
}
fn start(f: &Fixture) -> (Value, Value) {
    finished(f, |events| {
        backups::start(&f.session,from_value(json!({"scope":{"type":"kind","kind":"agent-history"},"requestId":uuid::Uuid::new_v4().to_string()})).unwrap(),events)
    })
}
fn count(f: &Fixture) -> Value {
    backups::task_summary(&f.session, from_value(json!({})).unwrap()).unwrap()["attentionCount"]
        .clone()
}
fn control(task: &Value, action: &str) -> backups::Control {
    from_value(json!({"taskId":task["taskId"],"expectedToken":task["snapshotToken"],"action":action,"requestId":uuid::Uuid::new_v4().to_string()})).unwrap()
}
pub(super) fn pi(path: &Path, id: &str, version: u64) {
    write(path,format!("{{\"type\":\"session\",\"id\":\"{id}\",\"version\":{version},\"cwd\":\"/synthetic\"}}\n").as_bytes())
}
#[test]
fn source_loss_partial_attention_and_successful_retry() {
    let f = Fixture::new(true);
    let folder = f.temp.path().join("pi");
    let file = folder.join("sessions/one.jsonl");
    pi(&file, "one", 1000);
    let req = enable_request(&review(&f, &folder, "pi"));
    let other = folder.with_extension("offline");
    std::fs::rename(&folder, &other).unwrap();
    assert!(backups::enable(&f.session, req, Arc::new(|_, _| {})).is_err());
    assert_eq!(kinds::settings().unwrap().policy.agent_history, KindState::Off);
    std::fs::rename(&other, &folder).unwrap();
    pi(&folder.join("sessions/two.jsonl"), "two", 1000);
    let (task, run) = finished(&f, |e| {
        backups::enable(&f.session, enable_request(&review(&f, &folder, "pi")), e)
    });
    assert_eq!(task["state"], "succeeded");
    assert_eq!(task["attention"], true);
    assert_eq!(task["formatNotices"], json!([{"tool":"pi","version":"1000"}]));
    assert_eq!(run["summary"]["unknownFormat"], "2");
    assert_eq!(run["roots"][0]["availability"], "unknown-format");
    assert_eq!(count(&f), "1");
    f.session.close_vault().unwrap();
    let (repeat, _) = start(&f);
    assert_eq!(repeat["attention"], false);
    assert_eq!(count(&f), "1");
    review_findings::dismiss_notice(&f, &task, "1000");
    assert_eq!(count(&f), "0");
    assert_eq!(start(&f).0["attention"], false);
    pi(&file, "one", 1001);
    let (next, _) = start(&f);
    assert_eq!(next["formatNotices"], json!([{"tool":"pi","version":"1001"}]));
    assert_eq!(count(&f), "1");
}

#[test]
fn folder_lost_after_enable_remains_actionable_until_a_successful_retry() {
    let f = Fixture::new(true);
    let folder = f.temp.path().join("pi");
    let file = folder.join("sessions/one.jsonl");
    pi(&file, "one", 3);
    let review_one = review(&f, &folder, "pi");
    finished(&f, |e| backups::enable(&f.session, enable_request(&review_one), e));
    let offline = folder.with_extension("offline");
    std::fs::rename(&folder, &offline).unwrap();
    let (partial, run) = start(&f);
    assert_eq!(partial["state"], "partial");
    assert_eq!(partial["attention"], true);
    assert_eq!(run["roots"][0]["availability"], "root-missing");
    assert_eq!(run["summary"]["filesAbsent"], "0");
    f.session.close_vault().unwrap();
    assert_eq!(count(&f), "1");
    std::fs::rename(&offline, &folder).unwrap();
    let added = f.temp.path().join("second-pi");
    pi(&added.join("sessions/two.jsonl"), "two", 3);
    let other = review(&f, &added, "pi");
    let mut patch = json!({"selectedRootIds":[review_one["rows"][0]["rootId"],other["rows"][0]["rootId"]],"expectedToken":kinds::settings().unwrap().policy_token});
    assert_eq!(
        kinds::update_sources(&f.session, from_value(patch.clone()).unwrap(), |_| {})
            .unwrap_err()
            .to_string(),
        "enable-preview-required"
    );
    patch["previewId"] = other["previewId"].clone();
    kinds::update_sources(&f.session, from_value(patch).unwrap(), |_| {}).unwrap();
    let (retried, detail) =
        finished(&f, |e| backups::control(&f.session, control(&partial, "retry"), e));
    assert_eq!(retried["state"], "succeeded");
    assert_eq!(detail["summary"]["filesVisited"], "1");
    assert_eq!(count(&f), "0");
    std::fs::remove_file(file).unwrap();
    assert_eq!(start(&f).1["summary"]["filesAbsent"], "1");
}

/// What search says about folders the last backup could not read. Failure modes: a folder the
/// backup found missing leaves search saying it read everything; the folder still counts after
/// a backup reads it in full again; a folder taken out of the backup counts for good, since no
/// backup reads it again.
#[test]
fn a_folder_the_backup_could_not_open_counts_in_search_until_read_again_or_left_out() {
    let f = Fixture::new(true);
    let folder = f.temp.path().join("pi");
    pi(&folder.join("sessions/one.jsonl"), "one", 3);
    finished(&f, |e| backups::enable(&f.session, enable_request(&review(&f, &folder, "pi")), e));
    let unread_folders = || {
        let archive = f.vault().agent_history().unwrap();
        archive.synchronize_search().unwrap();
        let query: agent_history::search::ScreenQuery =
            from_value(json!({"query":"synthetic"})).unwrap();
        let mut end = Value::Null;
        archive
            .stream_conversations(None, &query, &Default::default(), |kind, frame| {
                if kind == "finished" {
                    end = frame;
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(end["indexLag"], 0, "{end}");
        let folders = end["partlyRead"]["folders"].as_u64().unwrap_or(0);
        assert_eq!(end["complete"], folders == 0, "{end}");
        folders
    };
    assert_eq!(unread_folders(), 0);
    let offline = folder.with_extension("offline");
    std::fs::rename(&folder, &offline).unwrap();
    assert_eq!(start(&f).1["roots"][0]["availability"], "root-missing");
    assert_eq!(unread_folders(), 1, "the backup could not read it");
    std::fs::rename(&offline, &folder).unwrap();
    assert_eq!(start(&f).0["state"], "succeeded");
    assert_eq!(unread_folders(), 0, "read in full again");
    std::fs::rename(&folder, &offline).unwrap();
    assert_eq!(start(&f).0["state"], "partial");
    assert_eq!(unread_folders(), 1);
    let added = f.temp.path().join("second-pi");
    pi(&added.join("sessions/two.jsonl"), "two", 3);
    let other = review(&f, &added, "pi");
    let only_the_other = json!({"selectedRootIds":[other["rows"][0]["rootId"]],
        "expectedToken":kinds::settings().unwrap().policy_token,"previewId":other["previewId"]});
    kinds::update_sources(&f.session, from_value(only_the_other).unwrap(), |_| {}).unwrap();
    assert_eq!(start(&f).0["state"], "succeeded");
    assert_eq!(unread_folders(), 0, "taken out of the backup");
}

#[test]
fn empty_and_malformed_files_show_the_same_notes_without_new_attention() {
    let f = Fixture::new(true);
    let folder = f.temp.path().join("claude");
    write(&folder.join("projects/test/empty.jsonl"), b"");
    let file = native::claude_main(
        &folder,
        "mixed",
        &[native::claude_user("mixed", "u", None, "/synthetic", "kept")],
    );
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .open(&file)
        .unwrap()
        .write_all(b"broken-json\n")
        .unwrap();
    let first = finished(&f, |e| {
        backups::enable(&f.session, enable_request(&review(&f, &folder, "claude-code")), e)
    });
    f.session.close_vault().unwrap();
    for (index, (task, run)) in [first, start(&f)].into_iter().enumerate() {
        assert_eq!(task["state"], "succeeded", "{run}");
        assert_eq!(task["attention"], false);
        assert_eq!(run["noteCount"], "2");
        assert_eq!(run["newNoteCount"], if index == 0 { "2" } else { "0" });
        assert_eq!(run["warningCount"], "0");
        assert_eq!(run["notes"].as_array().unwrap().len(), 2);
        assert_eq!(count(&f), "0");
    }
    let rows = backups::sources(&f.session, from_value(json!({"limit":10})).unwrap()).unwrap();
    let root = rows["items"].as_array().unwrap().iter().find(|r| r["enabled"] == true).unwrap();
    assert_eq!(root["noteCount"], "2");
    assert_eq!(root["newNoteCount"], "0");
    assert_eq!(root["notes"].as_array().unwrap().len(), 2);
}

#[test]
fn older_deepseek_files_are_notes_and_only_a_newer_version_needs_attention() {
    let f = Fixture::new(true);
    let root = f.temp.path().join("deepseek");
    let put = |id: &str, version: u64| {
        let path = native::deepseek_folder(&root, id).join(format!("session.v{version}.jsonl"));
        write(
            &path,
            format!("{}\n", native::deepseek_header(id, version, "/synthetic")).as_bytes(),
        );
    };
    put("old", 3);
    let (task, old) = finished(&f, |e| {
        backups::enable(&f.session, enable_request(&review(&f, &root, "deepseek")), e)
    });
    assert_eq!(task["attention"], false);
    assert_eq!(old["result"], "success");
    assert_eq!(old["notes"][0]["code"], "deepseek-format-limited");
    put("future", 8);
    let (task, new) = start(&f);
    assert_eq!(new["result"], "success");
    assert_eq!(task["formatNotices"], json!([{"tool":"deepseek","version":"8"}]));
    let (repeat, notes) = start(&f);
    assert_eq!(repeat["attention"], false);
    assert_eq!(notes["newNoteCount"], "0");
}

#[cfg(unix)]
#[test]
fn a_selected_file_with_denied_read_permission_requires_attention() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new(true);
    let root = f.temp.path().join("pi");
    pi(&root.join("sessions/readable.jsonl"), "readable", 3);
    let grant = review(&f, &root, "pi");
    let protected = root.join("sessions/private.jsonl");
    pi(&protected, "private", 3);
    std::fs::set_permissions(&protected, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::File::open(&protected).is_ok() {
        // A privileged test runner can read this inode despite its mode.
        return;
    }
    let (task, run) = finished(&f, |e| backups::enable(&f.session, enable_request(&grant), e));
    assert_eq!(task["attention"], true);
    assert_eq!(run["result"], "partial");
    assert_eq!(run["summary"]["filesCaptured"], "1");
    assert_eq!(run["summary"]["unavailable"], "1");
    assert_eq!(run["warnings"][0]["code"], "source_capture_unavailable");
}

#[test]
fn publication_failure_stops_capture_and_keeps_the_committed_prefix() {
    use vault_store::{Db, Priority};
    let f = Fixture::new(true);
    let root = f.temp.path().join("pi");
    for id in ["one", "two", "three"] {
        pi(&root.join(format!("sessions/{id}.jsonl")), id, 3);
    }
    let request = enable_request(&review(&f, &root, "pi"));
    f.session
        .vault()
        .unwrap()
        .store()
        .write(Db::AgentHistoryReadModel, Priority::Interactive, |s| {
            s.execute("CREATE UNIQUE INDEX fixture_one_session ON ah_sessions(harness)", ())?;
            Ok(())
        })
        .unwrap();
    let (task, run) = finished(&f, |e| backups::enable(&f.session, request, e));
    assert_eq!(run["result"], "partial");
    assert_eq!(task["attention"], true);
    assert_eq!(run["warningCount"], "1");
    assert_eq!(run["warnings"][0]["code"], "archive-publication-failed");
    assert_eq!(run["summary"]["filesCaptured"], "2");
    assert_eq!(run["summary"]["newRoots"], "1");
}

#[path = "consent.rs"]
mod consent;

#[cfg(unix)]
#[path = "remount.rs"]
mod remount;

#[path = "review.rs"]
mod review_findings;

#[test]
fn only_the_index_phase_can_wait_and_resume() {
    let f = Fixture::new(true);
    super::source_rules::grant(&f);
    pi(&f.temp.path().join("chosen-pi/sessions/test.jsonl"), "pause-index", 3);
    let (index_tx, index_rx) = std::sync::mpsc::channel();
    let (finished_tx, finished_rx) = std::sync::mpsc::channel();
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let release = barrier.clone();
    backups::start(&f.session,from_value(json!({"scope":{"type":"kind","kind":"agent-history"},"requestId":uuid::Uuid::new_v4().to_string()})).unwrap(),Arc::new(move|name,row|{
        if name=="pathkeep://background-task-changed" && row["phase"]=="index"{
            index_tx.send(row).unwrap();release.wait();
        }else if name=="pathkeep://kind-backup-finished"{finished_tx.send(row).unwrap();}
    })).unwrap();
    let indexing = index_rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let paused =
        backups::control(&f.session, control(&indexing, "pause"), Arc::new(|_, _| {})).unwrap();
    barrier.wait();
    let waiting =
        backups::tasks(&f.session, from_value(json!({"group":"waiting","limit":10})).unwrap())
            .unwrap();
    assert_eq!(waiting["items"][0]["taskId"], indexing["taskId"]);
    assert_eq!(paused["task"]["actions"], json!(["cancel", "resume"]));
    assert!(finished_rx.try_recv().is_err());
    backups::control(&f.session, control(&paused["task"], "resume"), Arc::new(|_, _| {})).unwrap();
    assert_eq!(finished_rx.recv_timeout(Duration::from_secs(15)).unwrap()["result"], "success");
}

#[test]
fn identityless_format_notices_are_per_tool_and_can_be_dismissed_without_a_version() {
    let f = Fixture::new(true);
    let root = f.temp.path().join("codex");
    let put = |name: &str| {
        write(
            &root.join("sessions").join(format!("rollout-{name}.jsonl")),
            b"{\"kind\":\"thread.opened\",\"body\":{}}\n",
        )
    };
    put("one");
    put("two");
    let notice = json!({"tool":"codex","version":null});
    let (task, run) = finished(&f, |e| {
        backups::enable(&f.session, enable_request(&review(&f, &root, "codex")), e)
    });
    let check = |run: &Value, files: usize, fresh: usize| {
        assert_eq!(run["result"], "success");
        assert_eq!(run["warnings"], json!([]));
        assert_eq!(run["summary"]["unclassified"], "0");
        assert_eq!(run["summary"]["unknownFormat"], files.to_string());
        let notes = run["notes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["code"] == "unsupported-format")
            .collect::<Vec<_>>();
        assert_eq!(notes.len(), files);
        assert_eq!(notes.iter().filter(|n| n["isNew"] == true).count(), fresh);
        assert!(notes.iter().all(|n| n["detail"].is_null()));
    };
    check(&run, 2, 2);
    assert_eq!(run["formatNotices"], json!([notice]));
    assert_eq!(task["formatNotices"], json!([notice]));
    assert_eq!(task["actions"], json!(["dismiss-notice"]));
    assert_eq!(count(&f), "1");
    let dismiss = |task: &Value| {
        let req = json!({"taskId":task["taskId"],"action":"dismiss-notice","notice":notice,"expectedToken":task["snapshotToken"],"requestId":uuid::Uuid::new_v4().to_string()});
        let result =
            backups::control(&f.session, from_value(req).unwrap(), Arc::new(|_, _| {})).unwrap();
        assert_eq!(result["task"]["attention"], false);
        let detail =
            backups::get_run(&f.session, from_value(json!({"runRef":task["runRef"]})).unwrap())
                .unwrap();
        assert!(detail.get("formatNotices").is_none());
    };
    dismiss(&task);
    f.session.close_vault().unwrap();
    let (repeat, detail) = start(&f);
    check(&detail, 2, 0);
    assert_eq!(repeat["attention"], false);
    assert_eq!(count(&f), "0");
    put("three");
    // A CLI capture records the file note. Only the following desktop run can claim it.
    f.session
        .vault()
        .unwrap()
        .agent_history()
        .unwrap()
        .backup(
            &[agent_history::SourceRoot {
                harness: agent_history::Harness::Codex,
                root: root.clone(),
            }],
            &Default::default(),
        )
        .unwrap();
    let (third, detail) = start(&f);
    check(&detail, 3, 0);
    assert_eq!(third["formatNotices"], json!([notice]));
    put("four");
    let (fourth, detail) = start(&f);
    check(&detail, 4, 1);
    assert_eq!(fourth["formatNotices"], json!([notice]));
    assert_eq!(count(&f), "2");
    dismiss(&third);
    assert_eq!(count(&f), "1");
    dismiss(&fourth);
    assert_eq!(count(&f), "0");
}

#[test]
fn an_interrupted_desktop_run_leaves_its_file_notice_for_the_next_run() {
    let f = Fixture::new(true);
    let root = f.temp.path().join("codex");
    write(&root.join("sessions/rollout-future.jsonl"), b"{\"kind\":\"thread.opened\"}\n");
    let request = enable_request(&review(&f, &root, "codex"));
    let session = f.session.clone();
    let (_, run) = finished(&f, |forward| {
        backups::enable(
            &f.session,
            request,
            Arc::new(move |name, row| {
                // Indexing starts after the file note has been committed.
                if name == "pathkeep://background-task-changed" && row["phase"] == "index" {
                    backups::control(&session, control(&row, "cancel"), Arc::new(|_, _| {}))
                        .unwrap();
                }
                forward(name, row);
            }),
        )
    });
    assert_eq!(run["result"], "interrupted");
    assert!(run.get("formatNotices").is_none());
    assert_eq!(run["notes"][0]["code"], "unsupported-format");

    let (_, next) = start(&f);
    assert_eq!(next["notes"][0]["isNew"], false);
    assert_eq!(next["formatNotices"], json!([{"tool":"codex","version":null}]));
}

#[test]
fn dismissing_the_versionless_notice_keeps_a_numbered_notice_from_the_same_tool() {
    let f = Fixture::new(true);
    let folder = f.temp.path().join("pi");
    pi(&folder.join("sessions/future-version.jsonl"), "future", 1001);
    write(&folder.join("sessions/future-envelope.jsonl"), b"{\"kind\":\"thread.opened\"}\n");
    let (task, run) = finished(&f, |e| {
        backups::enable(&f.session, enable_request(&review(&f, &folder, "pi")), e)
    });
    let numbered = json!({"tool":"pi","version":"1001"});
    let no_version = json!({"tool":"pi","version":null});
    assert_eq!(run["formatNotices"], json!([no_version, numbered]));
    let req = json!({"taskId":task["taskId"],"action":"dismiss-notice","notice":no_version,
        "expectedToken":task["snapshotToken"],"requestId":uuid::Uuid::new_v4().to_string()});
    let remaining =
        backups::control(&f.session, from_value(req).unwrap(), Arc::new(|_, _| {})).unwrap();
    assert_eq!(remaining["task"]["formatNotices"], json!([numbered]));
    assert_eq!(remaining["task"]["attention"], true);
}

/// 2026-12-02, the user's real Codex folders: eleven images that conversations pointed to had
/// been deleted long before PathKeep read them, and every backup since the first said "not
/// everything was saved" and Codex "some files couldn't be read", although every file was
/// saved. Nobody can save a file that is gone before the backup reads it, so it is a note on the
/// conversation that points to it, and the run summary counts notes by reason exactly.
#[test]
fn an_attachment_gone_before_the_backup_is_a_note_on_its_conversation() {
    let f = Fixture::new(true);
    // The folder as the system resolves it. macOS's temp folder is a link, and an attachment
    // named through the link is taken for one outside the folder.
    let folder = dunce::canonicalize(f.temp.path()).unwrap().join("codex");
    let here = folder.join("attachments/here.png");
    write(&here, b"an image that is still there");
    // As in the user's folders: a path relative to where Codex ran, and the file long gone.
    let gone = "shot.png";
    let thread = "10000000-0000-4000-8000-000000000001";
    // Codex names a rollout by its start time with dashes; Windows refuses `:` in file names.
    let rollout = native::codex_rollout(
        &folder,
        "2026-11-10T12-00-00",
        thread,
        &[
            native::codex_meta(thread, "/synthetic/work"),
            json!({"timestamp":native::TIME,"type":"event_msg","payload":{"type":"user_message",
                "message":"look at these","local_images":[here, gone]}}),
            native::codex_user("look at these"),
            native::codex_reply(thread, "r", "seen both"),
        ],
    );
    let (task, run) = finished(&f, |e| {
        backups::enable(&f.session, enable_request(&review(&f, &folder, "codex")), e)
    });
    assert_eq!(task["state"], "succeeded", "{run}");
    assert_eq!(task["attention"], false);
    assert_eq!(run["result"], "success");
    assert_eq!(run["warningCount"], "0");
    assert_eq!(run["perTool"][0]["availability"], "available");
    assert_eq!(run["roots"][0]["availability"], "available");
    let notes = run["notes"].as_array().unwrap();
    let note = notes
        .iter()
        .find(|n| n["code"] == "attachment_not_retained")
        .unwrap_or_else(|| panic!("no note for the deleted image: {run}"));
    assert_eq!(note["detail"], "missing");
    let name = rollout.file_name().unwrap().to_str().unwrap();
    assert!(
        note["path"].as_str().is_some_and(|p| p.ends_with(name)),
        "the note names the conversation's file: {note}"
    );
    assert_eq!(
        run["noteGroups"],
        json!([{"tool":"codex","code":"attachment_not_retained","detail":"missing","count":"1"}]),
        "{run}"
    );
    assert_eq!(run["warningGroups"], json!([]));
}

/// The run summary counts what couldn't be saved by tool and reason, exactly, however many
/// samples the run keeps.
#[cfg(unix)]
#[test]
fn files_the_backup_could_not_read_are_counted_by_reason() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new(true);
    let root = f.temp.path().join("pi");
    pi(&root.join("sessions/readable.jsonl"), "readable", 3);
    let grant = review(&f, &root, "pi");
    for name in ["one", "two"] {
        let protected = root.join(format!("sessions/{name}.jsonl"));
        pi(&protected, name, 3);
        std::fs::set_permissions(&protected, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::File::open(&protected).is_ok() {
            // A privileged test runner can read this inode despite its mode.
            return;
        }
    }
    let (_, run) = finished(&f, |e| backups::enable(&f.session, enable_request(&grant), e));
    assert_eq!(run["result"], "partial");
    assert_eq!(
        run["warningGroups"],
        json!([{"tool":"pi","code":"source_capture_unavailable","detail":null,"count":"2"}]),
        "{run}"
    );
    assert_eq!(run["noteGroups"], json!([]));
}

#[path = "search_open.rs"]
mod search_open;
