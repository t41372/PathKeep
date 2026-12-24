//! A tiny captured archive. Keep expected results independent of the analyzer and index.
#![allow(dead_code)]
use super::support::native::*;
use agent_history::{Archive, Harness, SourceRoot, search::ScreenQuery};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const TEXTS: &[(&str, &str)] = &[
    ("zh1", "我們說話吧"),
    ("zh2", "話說回來"),
    ("zh3", "他說可以，後來打了電話"),
    ("zh4", "只說"),
    ("zh5", "说话"),
    ("zh6", "說，話"),
    ("zh7", "Rust 說話"),
    ("zh8", "說話說話"),
    ("zh9", "說话"),
    ("zh10", "說\n話"),
    ("zh11", "哈哈哈"),
    ("zh12", "說話的聲音"),
    ("zh13", "軟體更新完成"),
    ("zh14", "软件更新完成"),
    ("zh16", "伺服器重啟"),
    ("zh17", "服务器重启"),
    ("zh18", "設定API的方法"),
    ("zh19", "API 的其他設定"),
    ("ja1", "失敗してログインできない"),
    ("ja2", "カギ"),
    ("ja3", "カキ"),
    ("ja4", "ﾛｸﾞｲﾝ"),
    ("ja5", "か\u{3099}んは\u{3099}る"),
    ("ja6", "人々の声"),
    ("ko1", "로그인 실패"),
    ("ko2", "인증 로그"),
    ("en1", "it made two backups today"),
    ("en2", "backup finished"),
    ("en3", "category list"),
    ("en4", "the cat sat"),
    ("en5", "we met at the café"),
    ("en6", "型號是ＡＢＣ１２３"),
    ("en7", "see git hub for details"),
    ("en8", "GitHub is down"),
    ("en9", "run the setup"),
    ("en10", "set up the disk"),
    ("id1", "call fetchUserData() here"),
    ("id2", "call fetch_user_data() here"),
    ("id3", "open src/search/tokenizer.rs please"),
    ("id4", "rs in search src"),
    ("id5", "use HTTPResponse"),
    ("id6", "sha256 of the file"),
    ("op1", "something about tauri today"),
    ("op2", "a plain day today"),
    ("op3", "rm -rf target"),
    ("op4", "git commit -m wip"),
    ("op5", "push --force again"),
];

pub struct Fixture {
    pub archive: Archive,
    pub dir: tempfile::TempDir,
}
impl Fixture {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
        Self { archive, dir }
    }
    pub fn table() -> Self {
        let f = Self::new();
        for (name, body) in TEXTS {
            f.write(name, &[body]);
        }
        f.save();
        f
    }
    pub fn write(&self, name: &str, messages: &[&str]) {
        let mut rows = vec![claude_title(name, name)];
        for (i, text) in messages.iter().enumerate() {
            let prev = i.checked_sub(1).map(|j| format!("{name}-{j}"));
            rows.push(claude_user(
                name,
                &format!("{name}-{i}"),
                prev.as_deref(),
                "/synthetic",
                text,
            ));
        }
        claude_main(&self.dir.path().join("claude"), name, &rows);
    }
    pub fn save(&self) {
        self.archive
            .backup(
                &[SourceRoot {
                    harness: Harness::ClaudeCode,
                    root: self.dir.path().join("claude"),
                }],
                &Default::default(),
            )
            .unwrap();
    }
    pub fn search(&self, q: &str) -> Answer {
        run(&self.archive, None, json!({"query":q}))
    }
}
#[derive(Default)]
pub struct Answer {
    pub started: Value,
    pub cards: BTreeMap<String, Value>,
    pub order: Vec<String>,
    pub matches: Vec<Value>,
    pub spellings: Value,
    pub end: Value,
}
pub fn run(a: &Archive, scope: Option<&str>, q: Value) -> Answer {
    let mut result = Answer::default();
    let request: ScreenQuery = serde_json::from_value(q).unwrap();
    a.stream_conversations(scope, &request, &Default::default(), |kind, p| {
        match kind {
            "started" => result.started = p,
            "spellings" => result.spellings = p,
            "groups" => {
                for c in p["items"].as_array().unwrap() {
                    let name = c["title"].as_str().unwrap().to_owned();
                    if result.cards.insert(name.clone(), c.clone()).is_none() {
                        result.order.push(name);
                    }
                }
            }
            "matches" => result.matches.extend(p["items"].as_array().unwrap().iter().cloned()),
            "progress" if p["pass"] == 1 => result.matches.clear(),
            "finished" => result.end = p,
            _ => {}
        }
        Ok(())
    })
    .unwrap();
    result
}

/// Check all queries even on the old engine, so the failure log describes every difference.
pub fn check(f: &Fixture, cases: &[(&str, &str)]) {
    let mut errors = vec![];
    for &(query, expected) in cases {
        let answer = f.search(query);
        let wanted = expected
            .split_whitespace()
            .map(|word| {
                let (name, count) = word.split_once(':').unwrap_or((word, "1"));
                (name.to_owned(), count.parse::<u64>().unwrap())
            })
            .collect::<BTreeMap<_, _>>();
        let got = answer
            .cards
            .iter()
            .map(|(name, c)| (name.clone(), c["hits"].as_u64().unwrap()))
            .collect::<BTreeMap<_, _>>();
        if got != wanted
            || answer.end["hits"] != wanted.values().sum::<u64>()
            || answer.end["conversations"] != wanted.len()
        {
            errors.push(format!("{query}: expected {wanted:?}, got {got:?}"));
            continue;
        }
        // Each of these conversations has one qualifying physical record.
        // The paged callers must reach exactly the same records.
        let page = f
            .archive
            .search(&agent_history::SearchQuery {
                text: query.into(),
                limit: 100,
                harness: None,
                project_path: None,
            })
            .unwrap();
        let mut ids = page.items.iter().map(|h| h.conversation_id.as_str()).collect::<Vec<_>>();
        let mut expected_ids =
            answer.cards.values().map(|c| c["id"].as_str().unwrap()).collect::<Vec<_>>();
        ids.sort_unstable();
        expected_ids.sort_unstable();
        assert_eq!(ids, expected_ids, "{query}");
        assert_eq!(page.total as usize, expected_ids.len(), "{query}");
        for (name, card) in &answer.cards {
            let found = run(&f.archive, card["id"].as_str(), json!({"query":query}));
            let preview = &card["snippets"][0];
            let i = preview["recordOccurrence"].as_u64().unwrap() as usize;
            assert_eq!(preview["range"], found.matches[i]["range"], "{query} {name}");
            assert_eq!(preview["highlight"], found.matches[i]["highlight"], "{query} {name}");
            assert_eq!(preview["text"], found.matches[i]["text"], "{query} {name}");
            if found.end["hits"] != card["hits"] {
                errors.push(format!(
                    "{query} {name}: Find {} vs Records {}",
                    found.end["hits"], card["hits"]
                ));
            }
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
