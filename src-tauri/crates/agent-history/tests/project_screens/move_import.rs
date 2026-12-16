//! Two independent archives can give the same folders different project IDs.
use super::*;
use agent_history::archive::move_import;
use vault_store::{Config, Db, Store};

#[test]
fn a_move_matches_shared_folders_before_merging_edits_and_ordered_pins() {
    let tmp = tempfile::tempdir().unwrap();
    let base = dunce::canonicalize(tmp.path()).unwrap();
    let folders = [base.join("repo-a"), base.join("repo-b")];
    let native = base.join("pi");
    for (i, folder) in folders.iter().enumerate() {
        git_repository(folder, "main", &[("origin", "https://example.invalid/team/repo.git")]);
        pi(&native, folder.to_str().unwrap(), &format!("chat-{i}"), "saved");
    }
    let local = base.join("local");
    let incoming = base.join("incoming");
    let policy = Grouping { read_git: true, temporary: vec![], home: None };
    let populate = |root: &Path, label: &str| {
        let a = Archive::create_unencrypted(root).unwrap();
        a.set_project_grouping(policy.clone());
        a.backup(&[SourceRoot { harness: Harness::Pi, root: native.clone() }], &Default::default())
            .unwrap();
        let page = list(&a);
        let ids = folders.each_ref().map(|folder| project(&page, folder)["id"].clone());
        edit(&a, json!({"kind":"rename","id":ids[0],"name":label}));
        edit(&a, json!({"kind":"createSection","name":label,"parent":null}));
        let section = list(&a)["arrangement"][0]["id"].clone();
        edit(&a, json!({"kind":"move","id":ids[0],"parent":section}));
        let proposal = a.project_suggestions(None).unwrap()["items"][0]["id"].clone();
        if root == incoming {
            edit(&a, json!({"kind":"rename","id":ids[1],"name":"Incoming name"}));
            edit(&a, json!({"kind":"move","id":ids[1],"parent":section}));
            edit(&a, json!({"kind":"answer","id":proposal,"decision":"later"}));
        }
        (ids, section, proposal)
    };
    let (ids, local_section, proposal) = populate(&local, "Local");
    let (other_ids, incoming_section, _) = populate(&incoming, "Incoming");
    assert_ne!(ids, other_ids);

    let evidence = Db::AgentHistoryEvidence;
    let mut config = Config::new(&local);
    config.databases = vec![evidence, Db::Scratch];
    config.migrations.register(evidence, agent_history::schema_steps(evidence));
    let store = Store::open(config).unwrap();
    store
        .pause()
        .unwrap()
        .with_staged_input(
            evidence,
            incoming.join(vault_layout::database_path(evidence)),
            None,
            |s| move_import::merge(s, "donor", "move", "2026-11-27", &Default::default()),
        )
        .unwrap();
    store.close().unwrap();

    let a = Archive::open(&local, b"").unwrap();
    a.set_project_grouping(policy);
    let page = list(&a);
    assert_eq!(project(&page, &folders[0])["displayName"], "Local");
    assert_eq!(project(&page, &folders[1])["displayName"], "Incoming name");
    let pins: Vec<_> = page["arrangement"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| (n["id"].clone(), n["parent"].clone()))
        .collect();
    assert_eq!(
        pins,
        [
            (local_section.clone(), Value::Null),
            (ids[0].clone(), local_section),
            (incoming_section.clone(), Value::Null),
            (ids[1].clone(), incoming_section),
        ]
    );
    let answers = a.project_suggestions(None).unwrap();
    let answers = answers["items"].as_array().unwrap();
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0]["id"], proposal);
    assert_eq!(answers[0]["decision"], "later");
}
