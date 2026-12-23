//! The owner must recognize approvals saved before a restart without letting
//! a replacement borrow them. Real filesystem remounts live in agent-history.
use super::*;
use crate::source_rules::walk;
use std::{fs, os::unix::fs::MetadataExt, time::UNIX_EPOCH};
use vault_store::{Db, Priority};

// Keep the format written by 90bbbf24e independent of the current grant code.
// Both attempts used this same selection, including its original order.
fn previous_mount(f: &Fixture, rows: &[&Value]) {
    let roots = rows
        .iter()
        .map(|row| {
            let path = Path::new(row["path"].as_str().unwrap()).canonicalize().unwrap();
            let m = path.metadata().unwrap();
            let created =
                m.created().ok().map(|t| t.duration_since(UNIX_EPOCH).unwrap().as_nanos());
            format!(
                r#"{{"id":{},"tool":{},"path":{},"directory":"unix:{}:{}:{created:?}"}}"#,
                row["rootId"],
                row["tool"],
                json!(path),
                m.dev() + 1,
                m.ino(),
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let selection = kinds::settings().unwrap().policy.selection_ref.unwrap();
    let scope = format!(r#"{{"selectionId":"{selection}","roots":[{roots}],"readGit":false}}"#);
    f.vault()
        .store()
        .write(Db::AgentHistoryEvidence, Priority::Interactive, move |tx| {
            tx.execute(
                "UPDATE ah_capture_selections SET descriptor_json=?1",
                [format!("[{roots}]")],
            )?;
            tx.execute("UPDATE ah_desktop_backups SET scope_json=?1", [scope])?;
            // The last complete backup is old enough for a scheduled wake.
            tx.execute(
                "UPDATE ah_backup_runs SET started_at=0,finished_at=1 WHERE status='complete'",
                (),
            )?;
            assert_eq!(native::previous_mount_facts(tx)?, 2);
            Ok(())
        })
        .unwrap();
}

fn run_detail(f: &Fixture, run: &Value) -> Value {
    backups::get_run(&f.session, from_value(json!({"runRef":run["runRef"]})).unwrap()).unwrap()
}

#[test]
fn a_restart_preserves_approval_but_only_the_original_folders_can_finish_a_retry() {
    let f = Fixture::encrypted();
    let home = f.temp.path().join("agent-tools");
    let pi = home.join(".pi/agent");
    let claude = home.join(".claude");
    let away = home.join("away");
    fixtures::pi(&pi, "/synthetic", "original", "oldpineedle");
    native::claude_main(
        &claude,
        "chat",
        &[native::claude_user("chat", "u", None, "/synthetic", "oldclaudeneedle")],
    );
    std::thread::sleep(Duration::from_millis(2100));
    let preview = walk(&f, json!({"purpose":"enable","tools":["pi","claude-code"]})).unwrap();
    let rows: Vec<_> =
        preview["rows"].as_array().unwrap().iter().filter(|r| r["readable"] == true).collect();
    let ids: Vec<_> = rows.iter().map(|r| &r["rootId"]).collect();
    let request = from_value(json!({
        "previewId":preview["previewId"], "selectedRootIds":ids, "readGit":false,
        "expectedPolicyToken":kinds::settings().unwrap().policy_token, "requestId":uuid::Uuid::new_v4()
    })).unwrap();
    let (_, first) = finished(&f, |events| backups::enable(&f.session, request, events));
    assert_eq!(first["summary"]["filesCaptured"], "2");

    // Give the previous build a real, retryable failure.
    fs::rename(&claude, &away).unwrap();
    let (earlier, _) = start(&f);
    assert_eq!(earlier["state"], "partial");
    fs::rename(&away, &claude).unwrap();
    previous_mount(&f, &rows);
    f.session.close_vault().unwrap();
    fs::rename(&claude, &away).unwrap();
    native::claude_main(
        &claude,
        "other",
        &[native::claude_user("other", "x", None, "/synthetic", "unapprovedneedle")],
    );
    fixtures::pi(&pi, "/synthetic", "new", "newpineedle");
    let reopened = f
        .session
        .open_password(f.paths(), load_config(&f.paths()).unwrap(), support::PASSWORD.into())
        .unwrap();
    let wake = backups::start_shared(&f.session, true).unwrap().wait().unwrap();
    assert_eq!(wake["trigger"], "scheduled", "{wake}");
    let run = run_detail(&f, &wake);
    let by_tool =
        |tool: &str| run["roots"].as_array().unwrap().iter().find(|r| r["tool"] == tool).unwrap();
    assert_eq!(by_tool("pi")["availability"], "available");
    assert_eq!(by_tool("claude-code")["availability"], "root-changed");
    assert_eq!(run["warningCount"], "1");
    let archive = reopened.agent_history().unwrap();
    for (word, expected) in
        [("oldpineedle", 1), ("newpineedle", 1), ("oldclaudeneedle", 1), ("unapprovedneedle", 0)]
    {
        let result = archive
            .search(&agent_history::SearchQuery {
                text: word.into(),
                harness: None,
                project_path: None,
                limit: 5,
            })
            .unwrap();
        assert_eq!(result.total, expected, "{word}");
    }
    let revisions = reopened
        .store()
        .read(Db::AgentHistoryEvidence, |tx| {
            tx.query("SELECT id FROM ah_revisions WHERE state='complete'", (), |r| {
                Ok(r.get::<i64>(0)?)
            })
        })
        .unwrap();
    for id in revisions {
        let mut bytes = Vec::new();
        archive.write_raw(id, &mut bytes).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("unapprovedneedle"));
    }

    let sources = backups::sources(&f.session, from_value(json!({"limit":10})).unwrap()).unwrap();
    let saved = sources["items"].as_array().unwrap().iter().find(|r| r["tool"] == "pi").unwrap();
    let fresh = walk(&f, json!({"purpose":"rescan","rootIds":[saved["rootId"]]})).unwrap();
    assert!(saved["directoryToken"].is_string());
    assert_eq!(saved["directoryToken"], fresh["rows"][0]["directoryToken"]);

    let retry = || control(&run_detail(&f, &earlier)["task"], "retry");
    let refused = backups::control(&f.session, retry(), Arc::new(|_, _| {})).unwrap();
    assert_eq!(refused["previewRequired"], true);
    fs::rename(&claude, home.join("other")).unwrap();
    fs::rename(away, claude).unwrap();
    let (retried, _) = finished(&f, |events| backups::control(&f.session, retry(), events));
    assert_eq!(retried["state"], "succeeded");
    let task = earlier["taskId"].as_str().unwrap().to_owned();
    let acknowledged = reopened
        .store()
        .read(Db::AgentHistoryEvidence, move |tx| {
            tx.query_one(
                "SELECT acknowledged FROM ah_desktop_backups WHERE task_id=?1",
                [task],
                |r| Ok(r.get::<i64>(0)?),
            )
        })
        .unwrap();
    assert_eq!(acknowledged, 1);
}
