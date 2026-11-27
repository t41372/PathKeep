//! Release-specific witnesses come from the v0.5 desktop fixture's recorded replies.
use super::*;
use crate::support::Fixture;
use std::{fs, path::Path};

#[test]
fn open_v05() {
    let f = Fixture::new(false);
    let empty = operations::observe(&f.session, None);
    f.session.close_vault().unwrap();
    let root = f.sandbox.path().join("release");
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/v0.5-archive");
    let expected: Value =
        serde_json::from_slice(&fs::read(fixture.join("expected.json")).unwrap()).unwrap();
    let data = fs::File::open(fixture.join("data.tar.gz")).unwrap();
    tar::Archive::new(flate2::read::GzDecoder::new(data)).unpack(&root).unwrap();
    unsafe {
        std::env::set_var("CHB_PROJECT_ROOT", &root);
    }
    let paths = vault_core::project_paths_with_root(&root);
    let original: Value = serde_json::from_slice(&fs::read(&paths.config_path).unwrap()).unwrap();
    let config = vault_core::load_config(&paths).unwrap();
    vault_core::unlock_app_session(
        &paths,
        &config,
        &request(json!({"passcode":expected["appLockPasscode"],"useBiometric":false})),
    )
    .unwrap();
    let v = f
        .session
        .open_password(paths, config.clone(), expected["password"].as_str().unwrap().into())
        .unwrap();
    let restored = vault_core::load_config(v.paths()).unwrap();
    let settings: Value = serde_json::from_slice(&serde_json::to_vec(&restored).unwrap()).unwrap();
    for (field, old) in original.as_object().unwrap() {
        assert_eq!(settings[field], *old, "released setting {field}");
    }
    // The release configured a passcode and left automatic locking off. Exercise its actual
    // verifier with the gate enabled in memory, without resaving the release control.
    let mut challenge = restored;
    challenge.app_lock.enabled = true;
    vault_core::unlock_app_session(
        v.paths(),
        &challenge,
        &request(json!({
            "passcode":expected["appLockPasscode"],"useBiometric":false
        })),
    )
    .unwrap();
    for entry in REGISTRY {
        match entry.after(Operation::Release) {
            Empty => assert_eq!(
                (entry.probe)(&f.session, None),
                empty[entry.name],
                "0.5 fixture: {}",
                entry.name
            ),
            Historical => (), // Checked against the release control and the recorded desktop replies below.
            _ => panic!("missing historical expectation for {}", entry.name),
        }
    }
    let dashboard = vault_worker::dashboard_snapshot(&v).unwrap();
    assert_eq!(
        json!([dashboard.total_profiles, dashboard.total_visits]),
        json!([expected["totalProfiles"], expected["totalVisits"]])
    );
    for (url, n) in expected["pages"].as_object().unwrap() {
        let url = url.clone();
        let query = "SELECT count(*) FROM visits v JOIN urls u ON u.id=v.url_id
                   WHERE u.url=?1 AND v.reverted_at IS NULL AND v.same_as IS NULL";
        let visits = v
            .store()
            .read(vault_store::Db::Archive, move |tx| {
                tx.query_one(query, [url], |row| Ok(row.get::<i64>(0)?))
            })
            .unwrap();
        assert_eq!(json!(visits), *n);
    }
    let batches =
        vault_worker::app_snapshot_with_vault(Some(&v), None).unwrap().recent_import_batches;
    let imported:Vec<_>=batches.into_iter().map(|batch|json!({
        "sourceKind":batch.source_kind, "importedItems":batch.imported_items, "status":batch.status
    })).collect();
    assert_eq!(json!(imported), expected["importBatches"]);
    assert_eq!(
        strings(
            &f.session,
            vault_store::Db::Archive,
            "SELECT profile_name FROM source_profiles WHERE browser_version='browser-direct'"
        ),
        json!(["Old laptop"])
    );
    for field in ["savedPageText", "savedPageTextOther"] {
        let page = &expected[field];
        let url = page["url"].as_str().unwrap().to_owned();
        let id = v
            .store()
            .read(vault_store::Db::Archive, move |tx| {
                tx.query_one(
                    "SELECT v.id FROM visits v JOIN urls u ON v.url_id=u.id WHERE u.url=?1 LIMIT 1",
                    [url],
                    |r| Ok(r.get::<i64>(0)?),
                )
            })
            .unwrap();
        let records = vault_worker::list_visit_enrichment(&v, id).unwrap();
        let record = json!(&records[0]);
        for (key, wanted) in page["record"].as_object().unwrap() {
            assert_eq!(record[key], *wanted, "{field}.{key}");
        }
        let bytes = fs::read(root.join(page["blob"].as_str().unwrap())).unwrap();
        let hash = vault_core::utils::sha256_hex(&bytes);
        assert!(page["blob"].as_str().unwrap().ends_with(&format!("{hash}.txt")));
    }
    let copies = vault_worker::list_recovery_snapshots().unwrap();
    let copy = &expected["safetyCopy"];
    assert!(copies.iter().any(|c| Path::new(&c.path).ends_with(copy["name"].as_str().unwrap())
        && json!(c.encrypted) == copy["encrypted"]
        && json!(c.source_op) == copy["sourceOp"]));
    let stars = vault_worker::list_stars(&v, None, Default::default(), None, None).unwrap().items;
    assert_eq!(stars.len(), expected["stars"].as_array().unwrap().len());
    for row in expected["stars"].as_array().unwrap() {
        assert!(stars.iter().any(|s| json!([s.entity_kind, s.entity_key, s.title])
            == json!([row["entityKind"], row["entityKey"], row["title"]])));
    }
    for row in expected["annotations"].as_array().unwrap() {
        let note = vault_worker::get_annotation(&v, row["url"].as_str().unwrap()).unwrap().unwrap();
        assert_eq!(json!([note.notes, note.tags]), json!([row["notes"], row["tags"]]));
    }
    let row = &expected["chat"];
    let chat =
        vault_worker::load_ai_conversation(&v, row["id"].as_str().unwrap()).unwrap().unwrap();
    assert_eq!(json!(chat.summary.title), row["title"]);
    assert!(chat.messages.iter().any(|m| m.role == "assistant" && m.content == row["answer"]));
}
