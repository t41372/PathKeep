//! Freeze page order, visibility and counts across shared lexical code changes.
//! Uses the native Takeout importer, page projection and owner search session.
use browser_history_fixtures::{TakeoutBrowserHistoryFixture, TakeoutBrowserRecord};
use vault_core::{HistoryQuery, Vault};

#[test]
fn browsing_language_contract() {
    let vault = Vault::open_temp().unwrap();
    let source = tempfile::tempdir().unwrap();
    let mut history = TakeoutBrowserHistoryFixture::new();
    let titles = [
        "說話",
        "话说",
        "说话",
        "他說過這句話",
        "GitHub",
        "git hub",
        "Rust backups",
        "Rust tauri",
        "café",
        "ＣＡＦＥ",
        "カギ",
        "カキ",
        "軟體",
        "软件",
        "東京の大学",
        "東京大学",
        "台北 天氣",
        "天氣 台北",
        "tokenizer",
        "fetchUserData",
        "site:example",
        "Rust backups",
    ];
    for (i, title) in titles.iter().enumerate() {
        let page = if i == 21 { 6 } else { i };
        history = history.add_record(TakeoutBrowserRecord {
            url: format!("https://example.invalid/d{page}"),
            title: Some((*title).into()),
            visit_time_unix_ms: 1_800_000_000_000 + i as i64,
            page_transition: Some("LINK".into()),
            client_id: None,
            favicon_url: None,
            ptoken: None,
        });
    }
    history.write(&source.path().join("Chrome/BrowserHistory.json")).unwrap();
    let import = vault_core::TakeoutRequest {
        source_path: source.path().display().to_string(),
        dry_run: false,
    };
    assert_eq!(vault_core::import_takeout(&vault, &import).unwrap().imported_items, titles.len());
    vault.search().cycle().unwrap();
    let mut observed = String::new();
    for q in [
        "說話",
        "說 話",
        "“說話”",
        "github",
        "git hub",
        "gh",
        "\"gh\"",
        "back",
        "Rust OR github",
        "Rust -tauri",
        "intitle:backup",
        "site:example.invalid after:2026",
        "cafe",
        "カキ",
        "软件",
        "東京大学",
        "台北 天氣",
        "tokeniser",
        "user",
        "\"site:example\"",
        "/說話/",
    ] {
        let result = vault_core::search::history(
            &vault,
            HistoryQuery {
                q: Some(q.trim_matches('/').into()),
                regex_mode: Some(q.starts_with('/')),
                group_by_url: Some(true),
                limit: Some(100),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(result.total_exact);
        assert_eq!(result.items.len(), result.total);
        let order = result
            .items
            .iter()
            .map(|item| (item.url.rsplit('/').next().unwrap(), item.visit_count.unwrap()))
            .collect::<Vec<_>>();
        let line = format!(
            "BROWSER {q:?} {} {:?} {} {order:?}",
            result.total, result.total_visits, result.similar_spellings
        );
        println!("{line}");
        observed.push_str(&line);
        observed.push('\n');
    }
    assert_eq!(observed, include_str!("fixtures/search-language.txt"));
}
