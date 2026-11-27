//! Compare the independent classifications with the stores the owner actually opened and
//! the serializer's full settings schema (including optional fields absent on first launch).
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use vault_store::Db;

type Inventory = BTreeMap<String, BTreeSet<String>>;

fn classified(list: &str) -> Inventory {
    let mut section = "";
    let mut inventory = Inventory::new();
    for line in list.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if let Some(header) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = header;
            inventory.entry(header.into()).or_default();
        } else {
            let mut words = line.split_whitespace();
            let owner = words.next().unwrap();
            for name in words {
                assert!(
                    matches!(owner, "evidence" | "derived" | "bookkeeping")
                        || REGISTRY.iter().any(|r| r.name == owner),
                    "{section}.{name}: add '{owner}' to the registry or classify it"
                );
                inventory.entry(section.into()).or_default().insert(name.into());
            }
        }
    }
    inventory
}

fn compare(actual: Inventory, known: Inventory) {
    for (section, fields) in &actual {
        let names = known
            .get(section)
            .unwrap_or_else(|| panic!("{section}: add it to the registry or classify it"));
        if let Some(field) = fields.difference(names).next() {
            panic!("{section}.{field}: add it to the registry or classify it");
        }
    }
    assert_eq!(actual, known, "stale schema classification");
}

#[test]
fn schema_classification() {
    let f = super::super::Fixture::new(false);
    let v = f.vault();
    let mut actual = Inventory::new();
    for db in Db::ALL {
        let tables = v
            .store()
            .read(db, |tx| {
                tx.query("SELECT name FROM sqlite_schema WHERE type='table'", (), |r| {
                    Ok(r.get::<String>(0)?)
                })
            })
            .unwrap();
        // The engine's own tables hold no one's data and change with the engine.
        let ours = tables
            .into_iter()
            .filter(|t| !t.starts_with("__turso_internal_") && !t.starts_with("sqlite_"));
        actual.insert(format!("{db:?}"), ours.collect());
    }
    compare(actual, classified(include_str!("tables.txt")));

    let schemas = vault_core::persisted_schema::document();
    let mut fields = Inventory::new();
    for name in ["config.json", "app-lock-state.json", "app-lock-passcode.json"] {
        schema_fields(&schemas[name], &schemas[name], name, &mut fields);
    }
    // The actual control wraps the mode in a stamped record outside the settings serializer.
    let stamped: Value =
        serde_json::from_slice(&std::fs::read(&v.paths().config_path).unwrap()).unwrap();
    disk_fields(&stamped, "config.json", &mut fields);
    compare(fields, classified(include_str!("settings-fields.txt")));
    // The scheduler and OS keyring have no archive-side table to enumerate.
    classified(
        "[OS keyring]\nprovider-key provider-secret\nkeychain-choice archive-key\n[OS scheduler]\ninstalled-schedule backup-task",
    );
}

fn schema_fields(root: &Value, schema: &Value, path: &str, fields: &mut Inventory) {
    if let Some(reference) = schema["$ref"].as_str() {
        schema_fields(
            root,
            root.pointer(reference.strip_prefix('#').unwrap()).unwrap(),
            path,
            fields,
        );
    }
    if let Some(properties) = schema["properties"].as_object() {
        for (name, child) in properties {
            fields.entry(path.into()).or_default().insert(name.clone());
            schema_fields(root, child, &format!("{path}.{name}"), fields);
        }
    }
    for choice in ["oneOf", "anyOf", "allOf"] {
        for child in schema[choice].as_array().into_iter().flatten() {
            schema_fields(root, child, path, fields);
        }
    }
    if let Some(items) = schema.get("items") {
        schema_fields(root, items, path, fields);
    }
}

fn disk_fields(value: &Value, path: &str, fields: &mut Inventory) {
    if let Some(object) = value.as_object() {
        for (name, child) in object {
            fields.entry(path.into()).or_default().insert(name.clone());
            disk_fields(child, &format!("{path}.{name}"), fields);
        }
    } else if let Some(items) = value.as_array() {
        for item in items {
            disk_fields(item, path, fields);
        }
    }
}
