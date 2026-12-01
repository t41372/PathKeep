//! Takeout file discovery, shape errors and unreadable records through preview and import.
use super::*;

#[cfg(unix)]
#[test]
fn takeout_accounting_names_a_denied_subtree() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir().unwrap();
    let denied = dir.path().join("denied");
    fs::create_dir(&denied).unwrap();
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o000)).unwrap();
    let result = inspect::gather_takeout_files(dir.path());
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        format!("{:#}", result.expect_err("incomplete walk")).contains(denied.to_str().unwrap())
    );
}

#[test]
fn takeout_accounting_accepts_empty_arrays_and_reports_malformed_documents() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("BrowserHistory.json");
    for (json, status) in [
        (r#"{"Browser History":[]}"#, "previewed"),
        ("[]", "previewed"),
        (r#"{"Bookmarks":[]}"#, "parse-error"),
        (r#"{"Browser History":[]} xyz"#, "parse-error"),
    ] {
        fs::write(&path, json).unwrap();
        let report = inspect_takeout(
            &sample_paths(dir.path()),
            &TakeoutRequest { source_path: path.display().to_string(), dry_run: true },
        )
        .unwrap();
        assert_eq!(report.recognized_files[0].status, status, "{json}");
    }
}

#[test]
fn takeout_accounting_agrees_across_files_batch_and_run() {
    let v = crate::Vault::open_temp().unwrap();
    let dir = tempdir().unwrap();
    let chrome = dir.path().join("Chrome");
    fs::create_dir(&chrome).unwrap();
    fs::write(
        chrome.join("History.json"),
        r#"{"Browser History":[
        {"url":"https://input.test/a","time_usec":1000000},{"url":""},{"time_usec":2000000},
        {"url":"https://input.test/b","time_usec":"bad"}]}"#,
    )
    .unwrap();
    fs::write(
        chrome.join("BrowserHistory.json"),
        r#"[
        {"url":123},{"url":"https://input.test/c"},
        "Your data is encrypted and cannot be exported"]"#,
    )
    .unwrap();
    fs::write(
        chrome.join("履歴.json"),
        r#"{"Browser History":[{"Encrypted":"Your data is encrypted and cannot be exported"}]}"#,
    )
    .unwrap();
    let expected = json!({"skipped-missing-url":3,"skipped-missing-timestamp":2});
    for dry_run in [true, false] {
        let report = import_takeout(
            &v,
            &TakeoutRequest { source_path: dir.path().display().to_string(), dry_run },
        )
        .unwrap();
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["skippedByReason"], expected);
        assert_eq!(report.candidate_items, 1);
        let withheld: Vec<_> =
            report.note_details.iter().filter(|n| n.code == "takeout-data-withheld").collect();
        assert_eq!(withheld.len(), 2);
        assert!(withheld.iter().all(|n| n.count.is_none() && n.source.is_some()));
        let files = json["recognizedFiles"].as_array().unwrap();
        assert_eq!(files.len(), 3);
        for (filename, counts) in [
            ("History.json", json!({"skipped-missing-url":2,"skipped-missing-timestamp":1})),
            ("BrowserHistory.json", json!({"skipped-missing-url":1,"skipped-missing-timestamp":1})),
        ] {
            let file = files
                .iter()
                .find(|r| Path::new(r["path"].as_str().unwrap()).ends_with(filename))
                .unwrap();
            assert_eq!(file["skippedByReason"], counts);
        }
    }
    let db = Probe::new(&v);
    let saved_totals = || {
        for sql in [
            "SELECT summary_json FROM import_batches ORDER BY id DESC LIMIT 1",
            "SELECT stats_json FROM runs WHERE run_type='import' ORDER BY id DESC LIMIT 1",
        ] {
            let detail: String = db.query_row(sql, (), |r| Ok(r.get(0)?)).unwrap();
            let detail: Value = serde_json::from_str(&detail).unwrap();
            assert_eq!(detail["skippedItems"], 5, "{sql}");
            assert_eq!(detail["skippedByReason"], expected);
        }
    };
    saved_totals();
    let tail = dir.path().join("zz");
    fs::create_dir(&tail).unwrap();
    fs::write(tail.join("BrowserHistory.json"), "[] trailing garbage").unwrap();
    let failed = import_takeout(
        &v,
        &TakeoutRequest { source_path: dir.path().display().to_string(), dry_run: false },
    );
    assert!(failed.is_err());
    saved_totals();
}

/// Twins (one page at one instant) are numbered by counting within the current instant, which
/// holds only for a file listed newest first, as every real export checked is. A file in any
/// other order must say that twins may have merged; a newest-first file must not, and keeps both.
#[test]
fn takeout_says_when_a_file_is_not_newest_first() {
    let note = |report: &TakeoutInspection| {
        report.note_details.iter().filter(|n| n.code == "takeout-out-of-order").count()
    };
    let import = |json: &str| {
        let v = crate::Vault::open_temp().unwrap();
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join("Chrome")).unwrap();
        fs::write(dir.path().join("Chrome/History.json"), json).unwrap();
        let request =
            |dry_run| TakeoutRequest { source_path: dir.path().display().to_string(), dry_run };
        let preview = import_takeout(&v, &request(true)).unwrap();
        let report = import_takeout(&v, &request(false)).unwrap();
        let visits: i64 =
            Probe::new(&v).query_row("SELECT COUNT(*) FROM visits", (), |r| Ok(r.get(0)?)).unwrap();
        (note(&preview), note(&report), visits)
    };
    let newest_first = r#"{"Browser History":[
        {"url":"https://order.test/b","time_usec":3000000},
        {"url":"https://order.test/a","time_usec":2000000},
        {"url":"https://order.test/a","time_usec":2000000},
        {"url":"https://order.test/c","time_usec":1000000}]}"#;
    assert_eq!(import(newest_first), (0, 0, 4), "in order: no note, and the twins are two visits");
    let oldest_first = r#"{"Browser History":[
        {"url":"https://order.test/c","time_usec":1000000},
        {"url":"https://order.test/a","time_usec":2000000},
        {"url":"https://order.test/b","time_usec":3000000}]}"#;
    let (previewed, imported, _) = import(oldest_first);
    assert_eq!((previewed, imported), (1, 1), "preview and import both say it");
}
