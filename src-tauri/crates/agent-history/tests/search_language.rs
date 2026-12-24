//! Literal acceptance examples, through native capture, the index and reader Find.
#[path = "support/search_cases.rs"]
mod cases;
#[allow(dead_code)]
mod support;
use cases::*;

#[test]
fn unspaced_words_and_script_variants() {
    let f = Fixture::table();
    let speak = "zh1 zh5 zh6 zh7 zh8:2 zh9 zh10 zh12";
    check(
        &f,
        &[
            ("說話", speak),
            ("说话", speak),
            ("\"說話\"", speak),
            ("“說話”", speak),
            ("「說話」", speak),
            ("『說話』", speak),
            ("話說", "zh2 zh8"),
            ("說 話", "zh1:2 zh2:2 zh3:2 zh5:2 zh6:2 zh7:2 zh8:4 zh9:2 zh10:2 zh12:2"),
            ("哈哈", "zh11:2"),
            ("說話 Rust", "zh7:2"),
            ("\"說話\" rust", "zh7:2"),
            ("rust 說話", "zh7:2"),
            ("說話聲音", ""),
            ("說話 聲音", "zh12:2"),
            ("軟體更新", "zh13 zh14"),
            ("软件更新", "zh13 zh14"),
            ("伺服器", "zh16 zh17"),
            ("服务器", "zh16 zh17"),
            ("設定API", "zh18"),
            ("設定 API", "zh18:2 zh19:2"),
            ("ログイン", "ja1 ja4"),
            ("カギ", "ja2"),
            ("カキ", "ja3"),
            ("がんばる", "ja5"),
            ("人々", "ja6"),
            ("로그인", "ko1"),
            ("로그", "ko1 ko2"),
            ("cafe", "en5"),
            ("café", "en5"),
            ("CAFÉ", "en5"),
            ("ABC123", "en6"),
            ("ＡＢＣ", "en6"),
        ],
    );
}

#[test]
fn words_identifiers_paths_and_joining() {
    let f = Fixture::table();
    check(
        &f,
        &[
            ("backup", "en1 en2"),
            ("\"backup\"", "en2"),
            ("cat", "en3 en4"),
            ("\"cat\"", "en4"),
            ("ca", ""),
            ("github", "en7 en8"),
            ("git hub", "en7:2 en8"),
            ("\"github\"", "en8"),
            ("\"git hub\"", "en7"),
            ("setup", "en9 en10"),
            ("set up", "en9 en10:2"),
            ("\"setup\"", "en9"),
            ("user", "id1 id2"),
            ("userD", "id1 id2"),
            ("userData", "id1 id2"),
            ("user_data", "id1 id2"),
            ("fetch", "id1 id2"),
            ("fetchUserData", "id1 id2"),
            ("fetch_user_data", "id1 id2"),
            ("\"fetchUserData\"", "id1"),
            ("\"user\"", ""),
            ("data", "id1 id2"),
            ("response", "id5"),
            ("http", "id5"),
            ("HTTPResp", "id5"),
            ("src/search", "id3"),
            ("tokenizer.rs", "id3"),
            ("src search", "id3:2 id4:2"),
            ("sha2", "id6"),
            ("256", ""),
        ],
    );
}

#[test]
fn original_ranges_survive_folding_and_repeated_positions() {
    let f = Fixture::table();
    for (q, name, text) in [
        ("user", "id1", "fetchUserData"),
        ("user", "id2", "fetch_user_data"),
        ("がんばる", "ja5", "か\u{3099}んは\u{3099}る"),
        ("ログイン", "ja4", "ﾛｸﾞｲﾝ"),
        ("abc", "en6", "ＡＢＣ１２３"),
        ("软件", "zh13", "軟體"),
    ] {
        let a = f.search(q);
        let s = &a.cards[name]["snippets"][0];
        let range = &s["highlight"];
        assert_eq!(
            &s["text"].as_str().unwrap()
                [range[0].as_u64().unwrap() as usize..range[1].as_u64().unwrap() as usize],
            text
        );
    }
    let a = f.search("哈哈");
    let card = &a.cards["zh11"];
    assert_eq!(card["shownHits"], 2);
    let find = run(&f.archive, card["id"].as_str(), serde_json::json!({"query":"哈哈"}));
    for (i, m) in find.matches.iter().enumerate() {
        assert_eq!(m["recordOccurrence"], i);
        assert_eq!(m["range"], serde_json::json!([3 * i, 3 * i + 6]));
    }
}

#[test]
fn hashed_words_keep_their_beginnings() {
    let f = Fixture::new();
    let prefix = "word".repeat(65);
    f.write("long", &[&format!("{prefix}ending")]);
    f.save();
    check(&f, &[("word", "long"), (&prefix, "long"), (&format!("{prefix}other"), "")]);
}

#[test]
fn corrections() {
    let f = Fixture::table();
    for q in ["tokeniser", "tokenzier", "tokeniser please"] {
        let a = f.search(q);
        assert_eq!(a.order, ["id3"]);
        assert_eq!(a.spellings["changes"][0]["to"], serde_json::json!(["tokenizer"]));
    }
    // Any one letter can be missing, the first as well, and the answer says so.
    let a = f.search("ackup");
    assert_eq!(a.order, ["en2"]);
    assert_eq!(a.spellings["changes"], serde_json::json!([{"from":"ackup","to":["backup"]}]));
    check(&f, &[("\"tokeniser\"", ""), ("/tokeniser/", ""), ("backup", "en1 en2")]);
    assert_eq!(f.search("backup").end["similarSpellings"], false);
    let filtered = run(
        &f.archive,
        None,
        serde_json::json!({"query":"tokeniser","filters":{"projectId":"different"}}),
    );
    assert!(filtered.order.is_empty() && filtered.spellings.is_null());
    let id = f.search("tokenizer").cards["id3"]["id"].as_str().unwrap().to_string();
    f.archive
        .mark_conversation(
            &id,
            &agent_history::archive::ConversationMark { trash: Some(true), ..Default::default() },
            true,
        )
        .unwrap();
    let trash = f.search("tokeniser");
    assert!(trash.order.is_empty() && trash.spellings.is_null());
}

#[test]
fn regional_spelling_can_extend_a_direct_prefix() {
    let f = Fixture::new();
    f.write("short", &["我的虚拟机配置"]);
    f.write("extended", &["我的虛擬機器配置"]);
    f.save();
    check(&f, &[("我的虚拟机配置", "short extended"), ("我的虛擬機器配置", "short extended")]);
}
