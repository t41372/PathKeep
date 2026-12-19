//! Synthetic Pi transcripts and the desktop preview, grant and dismissal flows they exercise.
use super::*;
use crate::conversations::corpus::fixtures;
use std::path::{Path, PathBuf};
use vault_worker::data_kinds::{self as kinds, backups, preview};

fn write_transcripts(session: &VaultSession, sample: Sample) -> PathBuf {
    let vault = session.vault().unwrap();
    let root = vault.paths().app_root.parent().unwrap().join(sample.mark("picked-pi"));
    fixtures::pi(&root, "/projects/common", "shared", "same conversation");
    let workspace = vault.paths().app_root.parent().unwrap().canonicalize().unwrap();
    let live = workspace.join("work").join(sample.label);
    let gone = workspace.join("moved").join(sample.label);
    // Its own repository, so a capture that reads Git stops here. Without one the reader walks up
    // to whatever repository holds the test's folder (the checkout itself) and files the
    // conversation under that.
    std::fs::create_dir_all(live.join(".git")).unwrap();
    std::fs::write(live.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fixtures::pi(&root, live.to_str().unwrap(), &sample.mark("native"), &sample.mark("prompt"));
    fixtures::pi(
        &root,
        gone.to_str().unwrap(),
        &sample.mark("moved"),
        &sample.mark("older project"),
    );
    let root = root.canonicalize().unwrap();
    // Exercise both the format-notice dismissal and the failed-save acknowledgement.
    let header = json!({
        "type":"session", "id":sample.mark("future"), "version":if sample.second {998} else {999},
        "cwd":"/synthetic", "parentSession":"sessions/absent-parent.jsonl"
    });
    std::fs::write(root.join("sessions/future.jsonl"), format!("{header}\n")).unwrap();
    std::fs::write(
        root.join("sessions/unknown.jsonl"),
        b"{\"kind\":\"unknown-format\",\"body\":{}}\n",
    )
    .unwrap();
    root
}

fn review(session: &VaultSession, root: &Path, first: bool) -> Value {
    let mut frames = preview::start(
        session,
        request(json!({"purpose":if first {"enable"} else {"rescan"},
            "pickedFolder":{"tool":"pi","path":root}})),
    )
    .unwrap();
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        loop {
            let frame = frames.next_frame().await.expect("preview closed");
            if frame["type"] == "finished" {
                break frame["payload"].clone();
            }
            assert_ne!(frame["type"], "failed", "{frame}");
        }
    })
}

fn approve(session: &VaultSession, root: &Path) {
    let policy = kinds::settings().unwrap();
    let first = policy.policy.selection_ref.is_none();
    let plan = review(session, root, first);
    let roots = json!([plan["rows"][0]["rootId"]]);
    let (sent, finished) = std::sync::mpsc::channel();
    let notify: backups::Events = std::sync::Arc::new(move |name, _| {
        if name == "pathkeep://kind-backup-finished" {
            let _ = sent.send(());
        }
    });
    let mut selection = json!({
        "previewId": plan["previewId"], "selectedRootIds": roots, "readGit": !first
    });
    let request_id = uuid::Uuid::new_v4().to_string();
    if first {
        selection["expectedPolicyToken"] = json!(policy.policy_token);
        selection["requestId"] = json!(request_id);
        backups::enable(session, request(selection), notify).unwrap();
    } else {
        selection["expectedToken"] = json!(policy.policy_token);
        kinds::update_sources(session, request(selection), |_| {}).unwrap();
        let run = json!({"scope":{"type":"kind","kind":"agent-history"}, "requestId":request_id});
        backups::start(session, request(run), notify).unwrap();
    }
    finished.recv_timeout(std::time::Duration::from_secs(20)).expect("backup finished");
}

pub(super) fn grant(session: &VaultSession, sample: Option<Sample>) -> Value {
    if let Some(sample) = sample {
        approve(session, &write_transcripts(session, sample));
    }
    let policy = kinds::settings().unwrap().policy;
    let descriptor = policy.selection_ref.as_ref().map(|id| {
        let id = id.clone();
        session
            .vault()
            .unwrap()
            .store()
            .read(vault_store::Db::AgentHistoryEvidence, move |tx| {
                tx.query(
                    "SELECT descriptor_json FROM ah_capture_selections WHERE id=?1",
                    [id],
                    |r| Ok(r.get::<String>(0)?),
                )
            })
            .unwrap()
    });
    json!([policy, descriptor])
}

pub(super) fn dismissals(session: &VaultSession, sample: Option<Sample>) -> Value {
    if sample.is_some() {
        let tasks = backups::tasks(
            session,
            request(json!({"kind":"agent-history","group":"attention","limit":20})),
        )
        .unwrap();
        let task = tasks["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["formatNotices"].get(0).is_some())
            .expect("new format notice");
        let notices = task["formatNotices"].as_array().unwrap();
        assert!(notices.iter().any(|n| n["version"].is_null()), "{task}");
        assert!(notices.iter().any(|n| n["version"].is_string()), "{task}");
        let mut current = task.clone();
        for notice in notices {
            let action = json!({
                "action":"dismiss-notice","taskId":task["taskId"],"notice":notice,
                "expectedToken":current["snapshotToken"],"requestId":uuid::Uuid::new_v4().to_string()
            });
            current = backups::control(session, request(action), events()).unwrap()["task"].clone();
        }
        if current["actions"].as_array().unwrap().contains(&json!("dismiss")) {
            let dismiss = json!({
                "action":"dismiss","taskId":task["taskId"],"expectedToken":current["snapshotToken"],
                "requestId":uuid::Uuid::new_v4().to_string()
            });
            current =
                backups::control(session, request(dismiss), events()).unwrap()["task"].clone();
        } else {
            // The same archive's first sample was set aside and missed what this one missed, so
            // this one is not listed again (`data-spaces.md` §5.2) and offers nothing to dismiss.
            let set_aside = session
                .vault()
                .unwrap()
                .store()
                .read(vault_store::Db::AgentHistoryEvidence, |tx| {
                    tx.query_one(
                        "SELECT count(*) FROM ah_desktop_backups WHERE acknowledged=1",
                        (),
                        |r| Ok(r.get::<i64>(0)?),
                    )
                })
                .unwrap();
            assert!(set_aside > 0, "{current}");
        }
        assert_eq!(current["attention"], false, "{current}");
    }
    let sql = "SELECT d.task_id, notice.tool, notice.version, notice.dismissed, d.acknowledged
               FROM (SELECT run_id,tool,version,dismissed FROM ah_format_notices UNION ALL
                     SELECT run_id,tool,'unversioned',dismissed FROM ah_unversioned_format_notices) notice
               JOIN ah_desktop_backups d ON notice.run_id=d.run_id";
    let rows = session
        .vault()
        .unwrap()
        .store()
        .read(vault_store::Db::AgentHistoryEvidence, |tx| {
            tx.query(sql, (), |r| {
                let task: String = r.get(0)?;
                let tool: String = r.get(1)?;
                let version: String = r.get(2)?;
                let dismissed: i64 = r.get(3)?;
                let acknowledged: i64 = r.get(4)?;
                Ok((format!("{task}/{tool}/{version}"), json!([dismissed, acknowledged])))
            })
        })
        .unwrap();
    json!(rows.into_iter().collect::<std::collections::BTreeMap<_, _>>())
}
