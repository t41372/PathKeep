//! A search that could not read everything says how many of the conversations it searched
//! that is, and the list shows exactly those. Failure modes: a subagent's unread part names
//! the subagent, which the list never shows; two unread parts of one conversation count
//! twice; a conversation in the trash is counted although search skips it; a put-away one is
//! counted while the list hides it; a search filtered to other conversations still says some
//! were not read; the filter keeps a conversation read in full; a search for words few
//! conversations hold counts only the unread ones whose read part holds them, so it says it
//! read everything; no conversation holding them stops the count.
#[allow(dead_code)]
#[path = "support/fixtures.rs"]
mod fixtures;
#[path = "support/native.rs"]
mod native;
use agent_history::{
    Archive, Harness, SourceRoot,
    archive::ConversationMark,
    capture::BackupOptions,
    chats::{Flag, ListQuery},
    search::ScreenQuery,
};
use serde_json::{Value, json};
use std::io::Write;

fn write(path: &std::path::Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// A record type newer than PathKeep knows: kept as it is, not read into search.
fn add_future_record(path: &std::path::Path) {
    let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    file.write_all(b"{\"type\":\"future\"}\n").unwrap();
}

fn finished(a: &Archive, term: &str, filters: ListQuery) -> Value {
    let mut end = Value::Null;
    let mut query = ScreenQuery::all(term.into());
    query.filters = filters;
    a.stream_conversations(None, &query, &Default::default(), |kind, payload| {
        if kind == "finished" {
            end = payload;
        }
        Ok(())
    })
    .unwrap();
    end
}

fn titles(a: &Archive, flags: Vec<Flag>) -> Vec<String> {
    let list = a.chat_list(&ListQuery { flags, ..Default::default() }).unwrap();
    let mut titles = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["title"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    titles.sort();
    titles
}

#[test]
fn unread_parts_are_counted_and_listed_as_the_list_shows_conversations() {
    let t = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    let root = t.path().join("claude");
    let cwd = "/project";
    let main = |name: &str, future: bool| {
        let path = native::claude_main(
            &root,
            name,
            &[
                native::claude_user(name, &format!("{name}-u"), None, cwd, name),
                native::claude_reply(name, &format!("{name}-a"), &format!("{name}-u"), cwd, "ok"),
            ],
        );
        if future {
            add_future_record(&path);
        }
    };
    main("read in full", false);
    main("its own part unread", true);
    main("only its subagent unread", false);
    add_future_record(&native::claude_subagent(
        &root,
        "only its subagent unread",
        "agent-kid.jsonl",
        "kid",
        cwd,
        "child work",
    ));
    main("both parts unread", true);
    add_future_record(&native::claude_subagent(
        &root,
        "both parts unread",
        "agent-two.jsonl",
        "two",
        cwd,
        "child work",
    ));
    main("unread and binned", true);
    main("unread and put away", true);
    a.backup(
        &[SourceRoot { harness: Harness::ClaudeCode, root }],
        &BackupOptions { read_git: false, ..Default::default() },
    )
    .unwrap();
    let id = |title: &str| {
        let list = a.chat_list(&ListQuery::default()).unwrap();
        list["items"].as_array().unwrap().iter().find(|row| row["title"] == title).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (binned, away) = (id("unread and binned"), id("unread and put away"));
    let mark = |id: &str, mark: ConversationMark| {
        a.mark_conversation(id, &mark, true).unwrap();
    };
    mark(&binned, ConversationMark { trash: Some(true), ..Default::default() });
    mark(&away, ConversationMark { put_away: Some(true), ..Default::default() });

    let end = finished(&a, "ok", ListQuery::default());
    assert_eq!(end["indexLag"], 0);
    assert_eq!(end["complete"], false);
    assert_eq!(end["partlyRead"], json!({"conversations":4,"folders":0}));
    let listed = [
        "both parts unread",
        "its own part unread",
        "only its subagent unread",
        "unread and put away",
    ];
    assert_eq!(titles(&a, vec![Flag::PartlyRead]), listed);
    let counts = a.chat_counts(&ListQuery { flags: vec![Flag::PartlyRead], ..Default::default() });
    assert_eq!(counts.unwrap()["matchingRoots"], 4);
    // The same filter in a search keeps the same conversations.
    let flagged = ListQuery { flags: vec![Flag::PartlyRead], ..Default::default() };
    assert_eq!(finished(&a, "ok", flagged)["conversations"], 4);
    // A search of other conversations read them all.
    let codex = ListQuery {
        harnesses: vec![agent_history::chats::Tool::Native(Harness::Codex)],
        ..Default::default()
    };
    let end = finished(&a, "ok", codex);
    assert_eq!(
        (end["complete"].clone(), end["partlyRead"].clone()),
        (json!(true), json!({"conversations":0,"folders":0}))
    );
    // Searching the trash counts what is in it.
    let trash = ListQuery { flags: vec![Flag::Trash], ..Default::default() };
    assert_eq!(finished(&a, "ok", trash)["partlyRead"], json!({"conversations":1,"folders":0}));
    // Combined with another flag it narrows, as every flag does.
    assert_eq!(titles(&a, vec![Flag::PartlyRead, Flag::Archived]), ["unread and put away"]);
    assert_eq!(titles(&a, vec![Flag::PartlyRead, Flag::Trash]), ["unread and binned"]);

    mark(&binned, ConversationMark { trash: Some(false), ..Default::default() });
    let end = finished(&a, "ok", ListQuery::default());
    assert_eq!(end["partlyRead"], json!({"conversations":5,"folders":0}));
}

#[test]
fn a_search_for_words_few_conversations_hold_counts_every_unread_one() {
    // Search reads only the conversations whose read parts hold the words. One with a part
    // not read may hold them there, so it counts whatever the part read holds.
    let t = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&t.path().join("archive")).unwrap();
    let root = t.path().join("claude");
    let cwd = "/project";
    native::claude_main(
        &root,
        "holds the word",
        &[
            native::claude_user("holds the word", "w-u", None, cwd, "tell me about zanzibar"),
            native::claude_reply("holds the word", "w-a", "w-u", cwd, "an island"),
        ],
    );
    let unread = native::claude_main(
        &root,
        "part unread",
        &[
            native::claude_user("part unread", "p-u", None, cwd, "something else"),
            native::claude_reply("part unread", "p-a", "p-u", cwd, "fine"),
        ],
    );
    add_future_record(&unread);
    a.backup(
        &[SourceRoot { harness: Harness::ClaudeCode, root }],
        &BackupOptions { read_git: false, ..Default::default() },
    )
    .unwrap();
    let ended = |term: &str| {
        let end = finished(&a, term, ListQuery::default());
        assert_eq!(end["indexLag"], 0, "{term}");
        (end["conversations"].clone(), end["complete"].clone(), end["partlyRead"].clone())
    };
    let unread_one = json!({"conversations":1,"folders":0});
    assert_eq!(ended("zanzibar"), (json!(1), json!(false), unread_one.clone()));
    assert_eq!(ended("quetzalcoatlus"), (json!(0), json!(false), unread_one));
}
