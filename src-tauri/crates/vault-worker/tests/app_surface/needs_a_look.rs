//! "Needs a look" on the Tasks page and the rail's count, for backups that run every hour: only a
//! kind's latest finished backup can need a look, and setting it aside holds while later ones miss
//! nothing new (user 2026-12-19: a schedule that hit the same problem every hour left dozens of
//! rows that never went away, even after backups worked again).
use super::*;
use serde_json::Value;
use std::sync::Arc;
use vault_store::{Db, Priority};
use vault_worker::data_kinds::backups;

fn page(f: &Fixture, group: &str) -> Value {
    backups::tasks(
        &f.session,
        from_value(json!({"kind":"browsing","group":group,"limit":100})).unwrap(),
    )
    .unwrap()
}
fn attention(f: &Fixture) -> Vec<String> {
    page(f, "attention")["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["taskId"].as_str().unwrap().to_owned())
        .collect()
}
fn count(f: &Fixture) -> usize {
    backups::task_summary(&f.session, from_value(json!({})).unwrap()).unwrap()["attentionCount"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap()
}
fn dismiss(f: &Fixture, task: &str) {
    let reply = backups::control(
        &f.session,
        from_value(json!({"taskId":task,"action":"dismiss"})).unwrap(),
        Arc::new(|_, _| {}),
    )
    .unwrap();
    assert_eq!(reply["dismissed"], true);
}

/// A browsing run as a backup records it: each chosen browser's outcome, and the warning that
/// names one it couldn't read.
fn run(f: &Fixture, id: i64, run_type: &str, status: &str, missed: &[(&str, &str)]) {
    // Today, in the order of their ids, so "Done today" lists them too. Written in UTC, as the
    // app writes every run's times: "Done today" compares them as text with UTC bounds.
    let noon = chrono::Local::now().date_naive().and_hms_opt(12, 0, 0).unwrap();
    let at = (noon + chrono::Duration::minutes(id % 100))
        .and_local_timezone(chrono::Local)
        .earliest()
        .unwrap()
        .with_timezone(&chrono::Utc)
        .to_rfc3339();
    let mut profiles =
        vec![json!({"profileId":"chrome:Default","outcome":{"status":"complete"},"newVisits":3})];
    let mut warnings = vec![
        json!({"code":"profile-search-terms-captured","message":"note","profileId":"chrome:Default","count":2}),
    ];
    for (profile, code) in missed {
        profiles.push(json!({"profileId":profile,"outcome":{"status":"unavailable","code":code},"newVisits":0}));
        warnings.push(json!({"code":code,"message":code,"profileId":profile}));
    }
    let stats = json!({"profilesProcessed":profiles.len(),"profiles":profiles}).to_string();
    let warnings = Value::Array(warnings).to_string();
    let error = (status == "failed").then_some("the disk was full");
    let ended = (status != "running").then(|| at.clone());
    let (run_type, status) = (run_type.to_owned(), status.to_owned());
    f.vault()
        .store()
        .write(Db::Archive, Priority::Interactive, move |s| {
            s.execute(
                "INSERT INTO runs(id,run_type,trigger,started_at,finished_at,status,profile_scope_json,
                    stats_json,warnings_json,error_message,due_only) VALUES(?1,?2,'schedule',?3,?4,?5,'[]',?6,?7,?8,1)",
                vault_store::params![id, run_type, at, ended, status, stats, warnings, error],
            )?;
            Ok(())
        })
        .unwrap();
}
const SAFARI: (&str, &str) = ("safari:Default", "source-permission-denied");
const CHROME: (&str, &str) = ("chrome:Profile 1", "source-read-failed");
fn backup_rows(f: &Fixture) -> Vec<String> {
    attention(f).into_iter().filter(|id| id.starts_with("browsing:run/9")).collect()
}

#[test]
fn only_the_latest_unfinished_browsing_backup_needs_a_look() {
    let f = Fixture::new(true);
    let before = count(&f);
    run(&f, 901, "backup", "partial", &[SAFARI]);
    run(&f, 902, "backup", "partial", &[SAFARI]);
    // A wake with nothing due, and a backup still running, say nothing about what is missing.
    run(&f, 903, "backup", "skipped", &[]);
    run(&f, 904, "backup", "partial", &[SAFARI]);
    run(&f, 905, "import", "partial", &[SAFARI]);
    run(&f, 906, "backup", "running", &[]);
    assert_eq!(backup_rows(&f), ["browsing:run/905", "browsing:run/904"]);
    assert_eq!(count(&f), before + 2, "the rail counts what the page lists");
    // The earlier ones stay in their history, with nothing to set aside.
    let today = page(&f, "today");
    let row = |id: i64| {
        today["items"].as_array().unwrap().iter().find(|r| r["jobId"] == id).unwrap().clone()
    };
    for id in [901, 902] {
        assert_eq!(row(id)["attention"], false, "{}", row(id));
        assert!(!row(id)["commands"].as_array().unwrap().contains(&json!("dismiss")));
    }
    assert_eq!(row(904)["attention"], true);
}

#[test]
fn a_complete_browsing_backup_clears_what_earlier_ones_missed() {
    let f = Fixture::new(true);
    let before = count(&f);
    run(&f, 901, "backup", "partial", &[SAFARI]);
    run(&f, 902, "backup", "failed", &[]);
    run(&f, 903, "backup", "success", &[]);
    assert!(backup_rows(&f).is_empty());
    assert_eq!(count(&f), before);
    run(&f, 904, "backup", "partial", &[SAFARI]);
    assert_eq!(backup_rows(&f), ["browsing:run/904"]);
}

#[test]
fn a_set_aside_browsing_backup_holds_until_one_misses_something_new() {
    let f = Fixture::new(true);
    let before = count(&f);
    run(&f, 901, "backup", "partial", &[SAFARI]);
    dismiss(&f, "browsing:run/901");
    // An hour later, the same browser is missed for the same reason: nothing new to look at.
    run(&f, 902, "backup", "partial", &[SAFARI]);
    assert!(backup_rows(&f).is_empty());
    assert_eq!(count(&f), before);
    // Another browser is missed too: that is news.
    run(&f, 903, "backup", "partial", &[SAFARI, CHROME]);
    assert_eq!(backup_rows(&f), ["browsing:run/903"]);
    dismiss(&f, "browsing:run/903");
    // Missing less than what was set aside is nothing new either.
    run(&f, 904, "backup", "partial", &[CHROME]);
    assert!(backup_rows(&f).is_empty());
    // A backup that failed outright is.
    run(&f, 905, "backup", "failed", &[]);
    assert_eq!(backup_rows(&f), ["browsing:run/905"]);
    dismiss(&f, "browsing:run/905");
    run(&f, 906, "backup", "failed", &[]);
    assert!(backup_rows(&f).is_empty());
    // Once a backup saved everything, a problem that comes back is new again.
    run(&f, 907, "backup", "success", &[]);
    run(&f, 908, "backup", "partial", &[SAFARI]);
    assert_eq!(backup_rows(&f), ["browsing:run/908"]);
    assert_eq!(count(&f), before + 1);
}

#[cfg(unix)]
#[test]
fn only_the_latest_unfinished_conversation_backup_needs_a_look_until_it_misses_something_new() {
    use super::outcomes::{enable_request, finished, pi, review};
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
    let before = count(&f);
    let start = || {
        finished(&f, |events| {
            backups::start(
                &f.session,
                from_value(json!({"scope":{"type":"kind","kind":"agent-history"},
                "requestId":uuid::Uuid::new_v4().to_string()}))
                .unwrap(),
                events,
            )
        })
        .0
    };
    let agent_attention = || -> Vec<String> {
        backups::tasks(
            &f.session,
            from_value(json!({"kind":"agent-history","group":"attention","limit":100})).unwrap(),
        )
        .unwrap()["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["taskId"].as_str().unwrap().to_owned())
            .collect()
    };
    let (first, _) = finished(&f, |e| backups::enable(&f.session, enable_request(&grant), e));
    assert_eq!(first["state"], "partial");
    let second = start();
    assert_eq!(second["state"], "partial");
    assert_eq!(agent_attention(), [second["taskId"].as_str().unwrap()], "only the latest");
    assert_eq!(count(&f), before + 1);
    let control = |task: &Value| -> backups::Control {
        from_value(
            json!({"taskId":task["taskId"],"expectedToken":task["snapshotToken"],"action":"dismiss",
            "requestId":uuid::Uuid::new_v4().to_string()}),
        )
        .unwrap()
    };
    backups::control(&f.session, control(&second), Arc::new(|_, _| {})).unwrap();
    // The same file can't be read an hour later: nothing new.
    let third = start();
    assert_eq!(third["state"], "partial");
    assert_eq!(third["attention"], false, "{third}");
    assert!(agent_attention().is_empty());
    assert_eq!(count(&f), before);
    // Reading it again saves everything; the next time it can't be read is news.
    std::fs::set_permissions(&protected, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(start()["state"], "succeeded");
    let later = root.join("sessions/later.jsonl");
    pi(&later, "later", 3);
    std::fs::set_permissions(&later, std::fs::Permissions::from_mode(0o000)).unwrap();
    let fifth = start();
    assert_eq!(fifth["state"], "partial");
    assert_eq!(agent_attention(), [fifth["taskId"].as_str().unwrap()]);
    std::fs::set_permissions(&later, std::fs::Permissions::from_mode(0o644)).unwrap();
}
