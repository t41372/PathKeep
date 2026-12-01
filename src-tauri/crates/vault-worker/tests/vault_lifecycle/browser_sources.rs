//! Real browser roots under the fixture home exercise discovery, selection and backup together.
use super::support::Fixture;
use std::{fs, path::Path};
use vault_store::Db;

fn install_chrome(f: &Fixture, root: &Path) {
    f.create_browser();
    fs::create_dir_all(root.parent().unwrap()).unwrap();
    fs::rename(f.sandbox.path().join("chrome"), root).unwrap();
}

#[test]
fn flatpak_binding_survives_native_install_absence_and_rename() {
    let mut f = Fixture::new(false);
    f.use_browser_roots();
    let native = f.sandbox.path().join(".config/google-chrome");
    let flatpak = f.sandbox.path().join(".var/app/com.google.Chrome/config/google-chrome");
    install_chrome(&f, &flatpak);
    assert_eq!(f.backup().run.unwrap().new_visits, 1);
    let archived = || {
        f.vault()
            .store()
            .read(Db::Archive, |s| {
                s.query_one(
                    "SELECT p.id, p.profile_path, w.last_visit_id, v.id FROM source_profiles p
                 JOIN profile_watermarks w ON w.profile_id=p.profile_key
                 JOIN visits v ON v.source_profile_id=p.id
                 WHERE p.profile_key='chrome:Default'",
                    (),
                    |row| {
                        Ok((
                            row.get::<i64>(0)?,
                            row.get::<String>(1)?,
                            row.get::<i64>(2)?,
                            row.get::<i64>(3)?,
                        ))
                    },
                )
            })
            .unwrap()
    };
    let original = archived();
    install_chrome(&f, &native);
    let list =
        || vault_worker::app_snapshot_with_vault(Some(&f.vault()), None).unwrap().browser_profiles;
    let key_at = |root: &Path| {
        list()
            .into_iter()
            .find(|p| Path::new(&p.profile_path) == root.join("Default"))
            .map(|p| p.profile_id)
    };
    assert_eq!(key_at(&flatpak).as_deref(), Some("chrome:Default"));
    assert_eq!(key_at(&native).as_deref(), Some("chrome:native/Default"));
    let away = f.sandbox.path().join("away");
    fs::rename(&flatpak, &away).unwrap();
    assert_eq!(key_at(&native).as_deref(), Some("chrome:native/Default"));
    assert_eq!(f.backup().run.unwrap().new_visits, 0);
    fs::rename(away, &flatpak).unwrap();
    fs::write(
        flatpak.join("Local State"),
        r#"{"profile":{"info_cache":{"Default":{"name":"Renamed"}}}}"#,
    )
    .unwrap();
    let renamed = list().into_iter().find(|p| p.profile_name == "Renamed").unwrap();
    assert_eq!(renamed.profile_id, "chrome:Default");
    assert_eq!(f.backup().run.unwrap().new_visits, 0);
    assert_eq!(archived(), original);
}

/// A direct import that names the native profile's key binds the History file inside that
/// profile, not its folder. Discovery must still treat the folder as the key's owner: a
/// qualified key would leave the saved selection pointing at a profile that "isn't found".
#[test]
fn a_direct_import_of_the_profiles_own_history_keeps_its_key() {
    let mut f = Fixture::new(false);
    f.use_browser_roots();
    let native = f.sandbox.path().join(".config/google-chrome");
    install_chrome(&f, &native);
    vault_worker::import_browser_history_source(
        &f.vault(),
        None,
        &vault_core::BrowserHistoryImportRequest {
            source_path: native.join("Default/History").display().to_string(),
            dry_run: false,
            browser_family: Some("chromium".into()),
            profile_id: Some("chrome:Default".into()),
            browser_name: Some("Chrome".into()),
            profile_name: Some("Default".into()),
        },
    )
    .unwrap();
    let keys: Vec<_> = vault_worker::app_snapshot_with_vault(Some(&f.vault()), None)
        .unwrap()
        .browser_profiles
        .into_iter()
        .map(|p| p.profile_id)
        .collect();
    assert_eq!(keys, ["chrome:Default"]);
}

fn select(f: &Fixture, ids: &[&str]) {
    let v = f.vault();
    let mut config = v.config().clone();
    config.selected_profile_ids = ids.iter().map(|id| id.to_string()).collect();
    vault_core::save_config(&vault_core::ControlGate::acquire(v.paths()), &config).unwrap();
}

#[test]
fn readable_chrome_keeps_safari_denial_scoped_to_its_profile() {
    use std::os::unix::fs::PermissionsExt;

    let f = Fixture::new(false);
    f.create_browser();
    let safari = f.sandbox.path().join("safari");
    fs::create_dir(&safari).unwrap();
    fs::write(safari.join("History.db"), []).unwrap();
    fs::set_permissions(&safari, fs::Permissions::from_mode(0o000)).unwrap();
    let snapshot = vault_worker::app_snapshot_with_vault(Some(&f.vault()), None);
    let doctor = vault_worker::doctor_report(&f.vault());
    fs::set_permissions(&safari, fs::Permissions::from_mode(0o700)).unwrap();
    let snapshot = snapshot.unwrap();

    assert!(
        snapshot
            .browser_profiles
            .iter()
            .any(|p| p.profile_id == "chrome:Default" && p.history_readable)
    );
    assert!(snapshot.browser_discovery_issues.iter().any(|issue| {
        issue.profile_id.as_deref() == Some("safari:default")
            && issue.code == "source-permission-denied"
    }));
    assert_eq!(snapshot.browser_discovery_issue, None);

    let report = doctor.unwrap();
    let sources = report.checks.iter().find(|check| check.code == "browser-sources").unwrap();
    assert!(!sources.ok);
    assert!(sources.detail.contains("safari:default"));
    assert!(sources.detail.contains(safari.to_str().unwrap()));
    assert!(report.checks.iter().any(|check| check.code == "archive-db" && check.ok));
}

#[test]
fn denied_roots_preserve_safari_reason_and_readable_backup() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new(false);
    f.create_browser();
    select(&f, &["chrome:Default", "firefox:work", "safari:default"]);
    let firefox = f.sandbox.path().join("firefox");
    let safari = f.sandbox.path().join("safari");
    fs::create_dir_all(firefox.join("work")).unwrap();
    fs::create_dir_all(&safari).unwrap();
    fs::write(safari.join("History.db"), []).unwrap();
    for root in [&safari, &firefox] {
        fs::set_permissions(root, fs::Permissions::from_mode(0o000)).unwrap();
    }
    let snapshot = vault_worker::app_snapshot_with_vault(Some(&f.vault()), None);
    let backup = vault_worker::run_backup_now(&f.vault(), None, false);
    for root in [&safari, &firefox] {
        fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let snapshot = snapshot.unwrap();
    let report = backup.unwrap();
    assert_eq!(
        report.run.unwrap().new_visits,
        1,
        "a denied root must not discard readable discoveries"
    );
    let profile =
        snapshot.browser_profiles.iter().find(|p| p.profile_id == "safari:default").unwrap();
    assert_eq!(profile.history_path.as_deref(), safari.join("History.db").to_str());
    assert_eq!(profile.access_issue.as_deref(), Some("source-permission-denied"));
    let json = serde_json::to_value(snapshot).unwrap();
    let issues = json["browserDiscoveryIssues"].as_array().unwrap();
    assert_eq!(issues.len(), 2);
    for (key, path) in [("firefox", firefox), ("safari", safari)] {
        assert!(issues.iter().any(|issue| issue["browserKey"] == key
            && issue["rootPath"] == path.to_str().unwrap()
            && issue["code"] == "source-permission-denied"));
    }
}

#[test]
fn platform_roots_keep_distinct_profiles_and_collapse_directory_aliases() {
    let mut f = Fixture::new(false);
    f.use_browser_roots();
    // The fixture replaces and restores the process environment under its exclusive guard.
    unsafe { std::env::set_var("XDG_CONFIG_HOME", "relative-config") };
    let home = f.sandbox.path();
    let legacy = home.join(".mozilla/firefox");
    let xdg = home.join(".config/mozilla/firefox");
    for (root, path, name) in [(&legacy, "same", "Legacy"), (&xdg, "nested/same", "Modern")] {
        fs::create_dir_all(root.join(path)).unwrap();
        fs::write(root.join(path).join("places.sqlite"), []).unwrap();
        fs::write(
            root.join("profiles.ini"),
            format!("[Profile0]\nName={name}\nIsRelative=1\nPath={path}\n"),
        )
        .unwrap();
    }
    std::os::unix::fs::symlink(legacy.join("same"), xdg.join("alias")).unwrap();
    let snap = home.join("snap/chromium/common/chromium");
    install_chrome(&f, &snap);
    let list =
        vault_worker::app_snapshot_with_vault(Some(&f.vault()), None).unwrap().browser_profiles;
    let firefox: Vec<_> = list.iter().filter(|p| p.browser_family == "firefox").collect();
    assert_eq!(firefox.len(), 2, "both Firefox installations must be selectable");
    assert!(firefox.iter().any(|p| p.profile_id == "firefox:same" && p.profile_name == "Legacy"));
    assert!(
        firefox
            .iter()
            .any(|p| p.profile_id == "firefox:xdg/nested/same" && p.profile_name == "Modern")
    );
    let chromium =
        list.iter().find(|p| Path::new(&p.profile_path) == snap.join("Default")).unwrap();
    select(&f, &[&chromium.profile_id]);
    assert_eq!(f.backup().run.unwrap().new_visits, 1);
}

#[test]
fn selected_browser_sources_keep_readable_missing_and_denied_separate() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new(false);
    f.create_browser();
    let root = f.sandbox.path().join("chrome");
    fs::remove_file(root.join("Local State")).unwrap();
    for name in ["Gone", "Private"] {
        fs::create_dir(root.join(name)).unwrap();
        fs::copy(f.browser(), root.join(name).join("History")).unwrap();
    }
    let ids = ["chrome:Default", "chrome:Gone", "chrome:Private"];
    select(&f, &ids);
    assert_eq!(f.backup().run.unwrap().new_visits, 3);
    fs::rename(root.join("Gone"), f.sandbox.path().join("removed")).unwrap();
    fs::set_permissions(root.join("Private"), fs::Permissions::from_mode(0o000)).unwrap();
    let read = vault_worker::app_snapshot_with_vault(Some(&f.vault()), None);
    fs::set_permissions(root.join("Private"), fs::Permissions::from_mode(0o700)).unwrap();
    let snapshot = read.unwrap();
    assert_eq!(snapshot.config.selected_profile_ids, ids);
    let json = serde_json::to_value(snapshot).unwrap();
    assert_eq!(
        json["selectedBrowserSources"],
        serde_json::json!([
            {"profileId":ids[0],"availability":"readable","lastKnownDisplayName":"Default"},
            {"profileId":ids[1],"availability":"missing","lastKnownDisplayName":"Gone"},
            {"profileId":ids[2],"availability":"denied","lastKnownDisplayName":"Private"}
        ])
    );
    let visits = f
        .vault()
        .store()
        .read(Db::Archive, |s| {
            s.query_one("SELECT COUNT(*) FROM visits WHERE reverted_at IS NULL", (), |r| {
                Ok(r.get::<i64>(0)?)
            })
        })
        .unwrap();
    assert_eq!(visits, 3);
    fs::create_dir_all(root.join("Gone/History")).unwrap();
    let json = serde_json::to_value(
        vault_worker::app_snapshot_with_vault(Some(&f.vault()), None).unwrap(),
    )
    .unwrap();
    assert_eq!(json["selectedBrowserSources"][1]["availability"], "unresolved");
}

#[test]
fn snapshot_keeps_finished_browsing_outcome_through_a_skipped_wake() {
    let f = Fixture::new(false);
    f.create_browser();
    let success = f.backup().run.unwrap();
    select(&f, &["chrome:Default", "firefox:absent"]);
    let partial = f.backup().run.unwrap();
    assert_eq!(partial.status, "partial");
    let v = f.vault();
    let skipped = vault_platform::run_backup(&v, Some(std::time::Duration::from_secs(60))).unwrap();
    assert!(skipped.due_skipped);
    let pi = f.sandbox.path().join("pi");
    super::conversations::corpus::fixtures::pi(&pi, "/fixture", "health", "another kind finished");
    v.agent_history()
        .unwrap()
        .backup(
            &[agent_history::SourceRoot { root: pi, harness: agent_history::Harness::Pi }],
            &Default::default(),
        )
        .unwrap();
    let status = || {
        serde_json::to_value(
            vault_worker::app_snapshot_with_vault(Some(&v), None).unwrap().archive_status,
        )
        .unwrap()
    };
    assert_eq!(
        status()["lastFinishedBackup"],
        serde_json::json!({"outcome":"partial","finishedAt":partial.finished_at})
    );
    assert_eq!(status()["lastSuccessfulBackupAt"], serde_json::json!(success.finished_at));
    let cancel = vault_store::CancelToken::new();
    cancel.cancel();
    let interrupted = vault_core::archive::run_backup_with_control(
        &v,
        None,
        &cancel,
        || vault_platform::discover_browser_profiles(Some(&v)),
        |_| {},
    );
    assert!(interrupted.is_err());
    assert_eq!(status()["lastFinishedBackup"]["outcome"], "interrupted");
    select(&f, &["chrome:Default"]);
    let next = f.backup().run.unwrap();
    assert_eq!(
        status()["lastFinishedBackup"],
        serde_json::json!({"outcome":"success","finishedAt":next.finished_at})
    );
}
