//! Conversation marks, project edits and the Insights preferences saved with evidence.
use super::*;
use agent_history::query::SessionQuery;
use vault_worker::data_kinds::{chats, insights as reports, projects as folders};

fn sessions(session: &VaultSession) -> Vec<agent_history::query::SessionView> {
    let a = session.vault().unwrap().agent_history().unwrap();
    ["exclude", "only"]
        .into_iter()
        .flat_map(|trash| {
            a.list_sessions(&SessionQuery {
                trash: trash.into(),
                put_away: "include".into(),
                ..Default::default()
            })
            .unwrap()
            .items
        })
        .collect()
}

pub(super) fn marks(session: &VaultSession, sample: Option<Sample>) -> Value {
    if let Some(sample) = sample {
        let chats = sessions(session);
        assert!(chats.iter().any(|c| c.native_id == sample.mark("native")));
        for chat in chats {
            let id = chat.id;
            let positive = chat.native_id != "shared" || !sample.second;
            for edit in [
                json!({"action":"rename","id":id,"title":sample.mark(&chat.native_id)}),
                json!({"action":"star","id":id,"on":positive}),
                json!({"action":"archive","id":id,"on":positive}),
                json!({"action":if positive {"trash"} else {"restore"},"id":id}),
            ] {
                chats::edit(session, request(edit), events()).unwrap();
            }
        }
    }
    let mut out = json!({});
    for chat in sessions(session) {
        out[chat.native_id] =
            json!([chat.title, chat.title_source, chat.starred, chat.put_away, chat.trashed]);
    }
    out
}

pub(super) fn projects(session: &VaultSession, sample: Option<Sample>) -> Value {
    let a = session.vault().unwrap().agent_history().unwrap();
    if let Some(sample) = sample {
        let page = a.project_page(&request(json!({}))).unwrap();
        let mut version = page["version"].clone();
        let mut edit = |action: Value| {
            let reply = folders::edit(
                session,
                request(json!({"version":version,"action":action})),
                events(),
            )
            .unwrap();
            version = reply["version"].clone();
            reply["createdId"].clone()
        };
        let section =
            edit(json!({"kind":"createSection","parent":null,"name":sample.mark("before rename")}));
        edit(json!({"kind":"renameSection","id":section,"name":sample.mark("section")}));
        let cards = page["items"].as_array().unwrap();
        let card = cards
            .iter()
            .find(|c| {
                c["mainFolder"].as_str().is_some_and(|path| {
                    std::path::Path::new(path)
                        .ends_with(std::path::Path::new("work").join(sample.label))
                })
            })
            .expect("live project card");
        let suggestions = a.project_suggestions(Some(card["id"].as_str().unwrap())).unwrap();
        let proposal = &suggestions["items"][0];
        assert!(proposal["id"].is_string(), "{suggestions}");
        edit(json!({"kind":"answer","id":proposal["id"],"decision":"later"}));
        let moved = &proposal["fromProjectId"];
        edit(json!({"kind":"join","from":moved,"into":card["id"]}));
        edit(json!({"kind":"rename","id":card["id"],"name":sample.mark("project")}));
        edit(json!({"kind":"move","id":card["id"],"parent":section}));
        edit(json!({"kind":"collapse","id":section,"collapsed":true}));
    }
    let raw = strings(
        session,
        vault_store::Db::AgentHistoryEvidence,
        "SELECT choices FROM ah_project_choices WHERE singleton=1",
    );
    let choices: Value = serde_json::from_str(raw[0].as_str().unwrap()).unwrap();
    let mut result = json!({});
    for node in choices["nodes"].as_array().into_iter().flatten() {
        result[node["id"].as_str().unwrap()] = node.clone();
    }
    for field in ["names", "rules", "answers"] {
        for (id, value) in choices[field].as_object().into_iter().flatten() {
            result[format!("{field}/{id}")] = value.clone();
        }
    }
    result
}

pub(super) fn insights(session: &VaultSession, sample: Option<Sample>) -> Value {
    if let Some(sample) = sample {
        let patch = json!({
            "range": if sample.second { "7d" } else { "30d" },
            "equivalent": if sample.second { "nonstop" } else { "workdays" },
            "showCost": sample.second,
            "estimateCost": !sample.second
        });
        reports::update(session, request(patch), events()).unwrap();
    }
    json!(session.vault().unwrap().agent_history().unwrap().insight_preferences().unwrap())
}

// edit_agent_project saves one previous arrangement for Undo alongside the current choices.
pub(super) fn undo(session: &VaultSession, _: Option<Sample>) -> Value {
    strings(
        session,
        vault_store::Db::AgentHistoryEvidence,
        "SELECT CASE WHEN previous IS NULL THEN 'null' ELSE json_array(version,json(previous)) END
         FROM ah_project_choices",
    )
}
