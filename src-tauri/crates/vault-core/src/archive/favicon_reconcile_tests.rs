//! Verify weekly favicon reads and resume against Chromium, History and site lookups.
use super::*;
use crate::test_support::store::Probe;
use vault_store::CancelToken;

fn browser() -> (tempfile::TempDir, crate::Vault, crate::BrowserProfile, Connection) {
    let dir = tempdir().unwrap();
    let root = seed_chrome_fixture(dir.path());
    let icons = Connection::open(root.join("Default/Favicons")).unwrap();
    let mut roots = crate::chrome::BrowserRoots::default();
    roots.add("chrome", "native", root);
    let profile = crate::discover_profiles(None, roots).unwrap().profiles.pop().unwrap();
    (dir, crate::Vault::open_temp().unwrap(), profile, icons)
}

fn backup(v: &crate::Vault, profile: &crate::BrowserProfile) {
    crate::archive::run_backup_profiles(
        v,
        None,
        &CancelToken::new(),
        vec![profile.clone()],
        |_| {},
    )
    .unwrap();
}

#[test]
fn favicon_reconcile_resumes_zero_dated_mappings_once() {
    let (_dir, v, profile, icons) = browser();
    backup(&v, &profile);
    let db = Probe::new(&v);
    let cursor = || {
        db.query_row("SELECT last_favicon_last_updated FROM profile_watermarks", (), |r| {
            Ok(r.get::<i64>(0)?)
        })
        .unwrap()
    };
    let positive = cursor();
    assert!(positive > 0);
    let age = || {
        db.execute("UPDATE profile_watermarks SET last_full_scan_at='2000-01-01T00:00:00Z'", ())
            .unwrap()
    };
    age();
    let cancel = CancelToken::new();
    let stopped =
        crate::archive::run_backup_profiles(&v, None, &cancel, vec![profile.clone()], |event| {
            if event.processed_records.is_some_and(|n| n > 0) {
                cancel.cancel();
            }
        });
    assert!(stopped.is_err());
    assert_eq!(cursor(), 0, "the weekly read resets the saved icon floor before visits commit");
    // A previous version, or a later committed icon batch of this full read, left a positive floor.
    db.execute("UPDATE profile_watermarks SET last_favicon_last_updated=?1", [positive]).unwrap();
    icons
        .execute_batch(
            "INSERT INTO favicons VALUES(3,'https://zero.test/icon',1);
        INSERT INTO favicon_bitmaps VALUES(3,16,16,0,X'89504E470D0A1A0A01');
        INSERT INTO icon_mapping VALUES('https://zero.test/page',3);",
        )
        .unwrap();
    backup(&v, &profile);
    assert_eq!(cursor(), positive);
    icons.execute("INSERT INTO icon_mapping VALUES('https://zero.test/second',3)", []).unwrap();
    age();
    backup(&v, &profile);
    backup(&v, &profile);
    let pages = db
        .query(
            "SELECT page_url,COUNT(*) FROM favicons WHERE page_host='zero.test'
                         GROUP BY page_url ORDER BY page_url",
            (),
            |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?)),
        )
        .unwrap();
    assert_eq!(
        pages,
        [("https://zero.test/page".into(), 1), ("https://zero.test/second".into(), 1)]
    );
}

#[test]
fn favicon_reconcile_counts_pages_and_preserves_historical_refetches() {
    let (_dir, v, profile, icons) = browser();
    let day = |n| 1_800_000_000_000_i64 + n * 86_400_000_i64;
    let native = |n| crate::utils::unix_micros_to_chrome_time(day(n) * 1000);
    icons
        .execute_batch(
            "INSERT INTO favicons VALUES (3,'https://vote.test/A',1), (4,'https://vote.test/B',1);
         INSERT INTO icon_mapping VALUES
             ('https://vote.test/P',3), ('https://vote.test/Q',4), ('https://vote.test/R',4);",
        )
        .unwrap();
    icons
        .execute(
            "INSERT INTO favicon_bitmaps VALUES
             (3,16,16,?1,X'89504E470D0A1A0A01'), (4,16,16,?2,X'89504E470D0A1A0A02')",
            params![native(1), native(2)],
        )
        .unwrap();
    backup(&v, &profile);
    for n in [9, 10] {
        icons
            .execute("UPDATE favicon_bitmaps SET last_updated=?1 WHERE icon_id=3", [native(n)])
            .unwrap();
        backup(&v, &profile);
    }
    let expected = |last| {
        crate::utils::image_data_to_data_url(&[137, 80, 78, 71, 13, 10, 26, 10, last]).unwrap()
    };
    let lookups = [3, 9].map(|n| crate::HistoryFaviconLookupEntry {
        profile_id: profile.profile_id.clone(),
        url: "https://vote.test/no-mapping".into(),
        visit_time: day(n),
    });
    let historical = crate::load_history_favicons(&v, lookups.to_vec()).unwrap();
    assert_eq!(historical[0].favicon.as_ref().unwrap().data_url, expected(2));
    assert_eq!(historical[1].favicon.as_ref().unwrap().data_url, expected(1));
    let site = crate::load_site_favicons(&v, vec!["vote.test".into()]).unwrap();
    assert_eq!(
        site[0].favicon.as_ref().unwrap().data_url,
        expected(2),
        "two distinct pages outvote three observations of P"
    );
}
