//! Ranking and spelling must reflect the visible archive. Test them after
//! capture, with real marks, subparts and the reader's two passes.
#[path = "support/search_cases.rs"]
mod cases;
#[allow(dead_code)]
mod support;

use agent_history::{Archive, SearchQuery, archive::ConversationMark, search::ScreenQuery};
use cases::*;
use serde_json::{Value, json};
use support::native::*;

#[test]
fn a_single_han_character_is_an_exclusion() {
    let f = Fixture::new();
    f.write("both", &["貓和狗"]);
    f.write("one", &["只有貓"]);
    f.save();
    let result = f.search("貓 -狗");
    assert_eq!(result.order, ["one"]);
    assert_eq!(result.started["understood"]["excluded"], json!(["狗"]));
}

#[test]
fn quotes_inside_a_phrase_do_not_close_it() {
    let f = Fixture::new();
    f.write("one", &["他說「好 的」嗎，我說好"]);
    f.write("apart", &["他說好 再說的嗎"]);
    f.save();
    for q in
        ["\"他說「好 的」嗎\"", "“他說『好 的』嗎”", "「他說“好 的”嗎」", "『他說「好 的」嗎』"]
    {
        check(&f, &[(q, "one")]);
    }
}

fn page(a: &Archive, text: &str, offset: usize) -> agent_history::SearchPage {
    a.search_page(
        &SearchQuery { text: text.into(), harness: None, project_path: None, limit: 1 },
        offset,
    )
    .unwrap()
}

#[test]
fn pages_prefer_exact_words_and_keep_newer_records_first() {
    let f = Fixture::new();
    f.write("older", &["backup first", "backup last"]);
    f.write("many", &[&"backups ".repeat(500)]);
    let mut latest = claude_user("recent", "r", None, "/synthetic", "backup latest");
    latest["timestamp"] = json!("2026-11-20T12:00:00Z");
    claude_main(
        &f.dir.path().join("claude"),
        "recent",
        &[claude_title("recent", "recent"), latest],
    );
    f.save();
    for (i, expected) in
        ["backup latest", "backup last", "backup first", "backups "].iter().enumerate()
    {
        let result = page(&f.archive, "backup", i);
        assert_eq!(result.total, 4);
        assert!(result.items[0].text.starts_with(expected), "{i}: expected {expected}");
    }
}

#[test]
fn exact_means_every_requirement_has_an_exact_match_in_one_message() {
    let f = Fixture::new();
    f.write("partial", &["backup logs", "backups log"]);
    f.write("whole", &["backup log"]);
    f.save();
    let a = run(&f.archive, None, json!({"query":"backup log","order":"relevance"}));
    assert_eq!(a.order, ["whole", "partial"]);
    assert_eq!(page(&f.archive, "backup log", 0).items[0].text, "backup log");
    let re: ScreenQuery =
        serde_json::from_value(json!({"query":"/backup/","order":"relevance"})).unwrap();
    assert!(re.validate().is_err());
}

#[test]
fn long_words_have_no_compound_aliases() {
    let f = Fixture::new();
    f.write("hash", &[&format!("generated{}InnerNeedle", "x".repeat(200))]);
    f.save();
    check(&f, &[("innerneedle", ""), ("generated", "hash")]);
}

#[test]
fn tool_buttons_ignore_filters_but_respect_trash() {
    let f = Fixture::new();
    let root = f.dir.path().join("claude");
    for (name, origin) in [("desk", "claude-desktop"), ("job", "local-agent")] {
        let mut row = claude_user(name, "a", None, "/synthetic", "ready");
        row["entrypoint"] = origin.into();
        claude_main(&root, name, &[claude_title(name, name), row]);
    }
    f.save();
    let cards = f.search("ready").cards;
    let tools = || {
        f.archive
            .chat_counts(
                &serde_json::from_value(json!({"harnesses":["codex"],"flags":["starred"]}))
                    .unwrap(),
            )
            .unwrap()["tools"]
            .clone()
    };
    for name in ["job", "desk"] {
        f.archive
            .mark_conversation(
                cards[name]["id"].as_str().unwrap(),
                &ConversationMark { put_away: Some(true), ..Default::default() },
                true,
            )
            .unwrap();
    }
    assert_eq!(tools(), json!(["claude-code", "cowork"]));
    f.archive
        .mark_conversation(
            cards["desk"]["id"].as_str().unwrap(),
            &ConversationMark { trash: Some(true), ..Default::default() },
            true,
        )
        .unwrap();
    assert_eq!(tools(), json!(["cowork"]));
}

#[test]
fn semantic_passages_keep_cowork_without_a_sidecar() {
    let f = Fixture::new();
    let mut msg = claude_user("room", "u", None, "/synthetic", "find the contract");
    msg["entrypoint"] = "local-agent".into();
    claude_main(&f.dir.path().join("claude"), "room", &[msg]);
    f.save();
    let row = f.archive.embedding_rows(&mut Default::default()).unwrap().remove(0);
    let q = serde_json::from_value(
        json!({"mode":"semantic","query":"contract","filters":{"harnesses":["cowork"]}}),
    )
    .unwrap();
    let page = f.archive.semantic_page(&[(row.record, 0)], &q).unwrap();
    assert_eq!(page[0].1["tool"], "cowork");
    assert_eq!(page[0].1["harness"], "claude-code");
}

#[test]
fn tool_matches_cannot_steal_the_clicked_occurrence() {
    let f = Fixture::new();
    let mut reply = claude_reply("mixed", "a", "u", "/synthetic", "unused");
    reply["message"]["content"] = json!([
 {"type":"tool_use","id":"g","name":"Grep","input":{"pattern":"needle"}},
 {"type":"text","text":"needle in the reply"},
 {"type":"tool_use","id":"h","name":"Grep","input":{"pattern":"needle"}},
 {"type":"text","text":"needle again"}]);
    claude_main(
        &f.dir.path().join("claude"),
        "mixed",
        &[
            claude_title("mixed", "mixed"),
            claude_user("mixed", "u", None, "/synthetic", "begin"),
            reply,
        ],
    );
    f.save();
    let a = f.search("needle");
    let c = &a.cards["mixed"];
    assert_eq!(c["hits"], 2);
    let find = run(&f.archive, c["id"].as_str(), json!({"query":"needle"}));
    assert_eq!(find.matches.len(), 4);
    let preview = &c["snippets"][0];
    let selected = find
        .matches
        .iter()
        .filter(|m| m["recordOccurrence"] == preview["recordOccurrence"])
        .collect::<Vec<_>>();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0]["text"], preview["text"]);
    assert_eq!(selected[0]["role"], "agent");
}

#[test]
fn spellings_only_name_eligible_words_and_precede_cards() {
    let f = Fixture::new();
    f.write("hidden", &["tokeniser"]);
    f.write("wrongrole", &["tokenizer"]);
    f.write("visible", &["issue tokenized"]);
    f.write("unrelated", &["tokenizes"]);
    f.save();
    let id = f.search("tokeniser").cards["hidden"]["id"].as_str().unwrap().to_string();
    f.archive
        .mark_conversation(&id, &ConversationMark { trash: Some(true), ..Default::default() }, true)
        .unwrap();
    let q = ScreenQuery::all("tokeniser issue".into());
    let mut changes = Value::Null;
    let mut phase = false;
    let mut card = None;
    f.archive
        .stream_conversations(None, &q, &Default::default(), |kind, p| {
            match kind {
                "progress" if p["phase"] == "similarSpellings" => phase = true,
                "spellings" => {
                    assert!(phase);
                    changes = p["changes"].clone();
                }
                "groups" => {
                    assert!(!changes.is_null());
                    card = Some(p["items"][0].clone());
                }
                "finished" => {
                    assert_eq!(p["similarSpellings"], true);
                    assert_eq!(p["conversations"], 1);
                }
                _ => {}
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(changes, json!([{"from":"tokeniser","to":["tokenized"]}]));
    let card = card.unwrap();
    assert_eq!(card["title"], "visible");
    let id = card["id"].as_str();
    assert!(run(&f.archive, id, json!({"query":"tokeniser issue"})).matches.is_empty());
    let mut replay = q;
    replay.spellings = serde_json::from_value(changes).unwrap();
    let mut end = Value::Null;
    f.archive
        .stream_conversations(id, &replay, &Default::default(), |kind, p| {
            if kind == "finished" {
                end = p;
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(end["hits"], 2);
    let off = run(&f.archive, None, json!({"query":"tokeniser","roles":["agent"]}));
    assert!(off.spellings.is_null() && off.cards.is_empty());
}

#[test]
fn a_matching_title_prevents_retry_and_a_renamed_title_can_supply_one() {
    let f = Fixture::new();
    f.write("tokeniser", &["other"]);
    f.write("code", &["tokenizer"]);
    f.save();
    let a = f.search("tokeniser");
    assert_eq!(a.order, ["tokeniser"]);
    assert!(a.spellings.is_null());
    f.archive
        .mark_conversation(
            a.cards["tokeniser"]["id"].as_str().unwrap(),
            &ConversationMark { title: Some(Some("tokenized".into())), ..Default::default() },
            true,
        )
        .unwrap();
    let renamed = run(&f.archive, None, json!({"query":"tokeniser","roles":["thinking"]}));
    assert_eq!(renamed.order, ["tokenized"]);
    assert_eq!(renamed.spellings["changes"][0]["to"], json!(["tokenized"]));
}

#[test]
fn hidden_reasoning_does_not_change_the_click_target() {
    let f = Fixture::new();
    let mut reply = claude_reply("mixed", "a", "u", "/synthetic", "unused");
    reply["message"]["content"] = json!([
 {"type":"tool_use","id":"g","name":"Grep","input":{"pattern":"needle"}},
 {"type":"thinking","thinking":"earlier needle"},
 {"type":"text","text":"needle in the reply"}]);
    claude_main(
        &f.dir.path().join("claude"),
        "mixed",
        &[
            claude_title("mixed", "mixed"),
            claude_user("mixed", "u", None, "/synthetic", "begin"),
            reply,
        ],
    );
    f.save();
    let a = run(&f.archive, None, json!({"query":"needle","roles":["agent"]}));
    let c = &a.cards["mixed"];
    assert_eq!(c["hits"], 1);
    let find = run(&f.archive, c["id"].as_str(), json!({"query":"needle"}));
    let preview = &c["snippets"][0];
    let selected =
        find.matches.iter().find(|m| m["recordOccurrence"] == preview["recordOccurrence"]).unwrap();
    assert_eq!(selected["text"], preview["text"]);
}

#[test]
fn corrected_title_constraint_names_the_word_only_with_an_eligible_message() {
    let f = Fixture::new();
    f.write("tokenizer", &["fix crash"]);
    f.write("tokenized", &["other"]);
    f.save();
    let q = "title:tokeniser crash";
    let result = f.search(q);
    assert_eq!(result.order, ["tokenizer"]);
    assert_eq!(result.spellings["changes"][0]["to"], json!(["tokenizer"]));
    let p = page(&f.archive, q, 0);
    assert_eq!(p.total, 1);
    assert_eq!(p.spellings[0].to, ["tokenizer"]);
}

#[test]
fn ranking_crosses_batches_and_emits_each_card_in_final_order() {
    let f = Fixture::new();
    for i in 0..202 {
        let title = format!("topic{i}");
        let mut row = claude_user(
            &title,
            &format!("u{i}"),
            None,
            "/test",
            if i % 2 == 0 { "backup" } else { "backups" },
        );
        row["timestamp"] = json!(format!("2026-11-10T12:{:02}:{:02}.000Z", i / 60, i % 60));
        claude_main(&f.dir.path().join("claude"), &title, &[claude_title(&title, &title), row]);
    }
    f.save();
    let q = serde_json::from_value(json!({"query":"backup","order":"relevance"})).unwrap();
    let mut titles = vec![];
    let mut progress = false;
    f.archive
        .stream_conversations(None, &q, &Default::default(), |kind, p| {
            if kind == "progress" && p["phase"] == "matching" {
                progress = true;
            }
            if kind == "groups" {
                assert!(progress);
                for item in p["items"].as_array().unwrap() {
                    titles.push(item["title"].as_str().unwrap().to_string());
                }
            }
            Ok(())
        })
        .unwrap();
    let mut wanted = (0..202).rev().collect::<Vec<_>>();
    wanted.sort_by_key(|i| i % 2);
    assert_eq!(titles, wanted.iter().map(|i| format!("topic{i}")).collect::<Vec<_>>());
}

#[test]
fn corrections_preserve_path_adjacency_and_report_only_used_components() {
    let f = Fixture::new();
    f.write("source", &["open src/tokenizer.rs"]);
    f.write("other", &["src/tokenized/test.rs"]);
    f.save();
    let query = "src/tokeniser.rs";
    let found = f.search(query);
    assert_eq!(found.order, ["source"]);
    assert_eq!(found.spellings["changes"], json!([{"from":"tokeniser","to":["tokenizer"]}]));
    assert_eq!(found.cards["source"]["hits"], 1);
    assert_eq!(page(&f.archive, query, 0).spellings[0].to, ["tokenizer"]);
    assert!(f.search("\"src/tokeniser.rs\"").order.is_empty());
}

#[test]
fn an_unsuccessful_retry_is_visible_but_names_no_word() {
    let f = Fixture::new();
    f.write("contract", &["backup"]);
    f.save();
    let result = f.search("zzzz");
    assert_eq!(result.end["similarSpellings"], true);
    assert!(result.cards.is_empty() && result.spellings.is_null());
    for query in ["\"zzzz\"", "/zzzz/", "貓", "ab"] {
        assert_eq!(f.search(query).end["similarSpellings"], false);
    }
}

#[test]
fn an_exclusion_in_another_enabled_role_still_disqualifies_the_message() {
    let f = Fixture::new();
    let mut reply = claude_reply("mixed", "a", "u", "/synthetic", "unused");
    reply["message"]["content"] = json!([
 {"type":"thinking","thinking":"check tauri"},
 {"type":"text","text":"finish today"}]);
    claude_main(
        &f.dir.path().join("claude"),
        "mixed",
        &[
            claude_title("mixed", "mixed"),
            claude_user("mixed", "u", None, "/synthetic", "begin"),
            reply,
        ],
    );
    f.save();
    assert!(f.search("today -tauri").cards.is_empty());
    assert_eq!(
        run(&f.archive, None, json!({"query":"today -tauri","roles":["agent"]})).end["hits"],
        1
    );
}

#[test]
fn a_word_that_already_matches_as_a_prefix_needs_no_correction() {
    let f = Fixture::new();
    f.write("log", &["tokenizer backups"]);
    f.save();
    let found = f.search("tokeniser backup");
    assert_eq!(found.order, ["log"]);
    assert_eq!(found.spellings["changes"], json!([{"from":"tokeniser","to":["tokenizer"]}]));
}

#[test]
fn page_totals_still_count_records_unless_the_request_is_title_only() {
    let f = Fixture::new();
    f.write("tokeniser", &["other"]);
    f.write("source", &["tokenizer"]);
    f.save();
    let result = page(&f.archive, "tokeniser", 0);
    assert_eq!(result.total, 0);
    assert!(result.spellings.is_empty());
    let title = page(&f.archive, "title:tokeniser", 0);
    assert_eq!(title.total, 1);
    assert!(title.items[0].title_hit);
}
