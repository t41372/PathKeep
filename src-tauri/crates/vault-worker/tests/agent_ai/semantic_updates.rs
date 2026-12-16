//! The Agent semantic index after updates, merged or not, answers as one built from nothing,
//! and an update sends the embedding service only texts the index does not hold.
//!
//! Ways an update could go wrong, each checked here:
//! - a conversation's new text is not found: the update did not read its new version;
//! - its old version is found next to the new one: a replaced version is still read;
//! - a conversation put in the trash is still found, or not found again once put back;
//! - an edited passage is found with the vector of its old text;
//! - a merge points a passage at another text's vector, or drops a passage still read;
//! - an update sends texts the index already holds to the embedding service;
//! - an update rewrites a piece it does not change;
//! - a conversation put in the trash or taken out of it in the app waits for the next backup
//!   to be found again, or to stop being found;
//! - a manifest that cannot be decoded stops the status and every update instead of being
//!   built again, or one that cannot be read is taken for damage and the index thrown away;
//! - the window hears of a publication only when the job ends, so Settings names an index
//!   searches no longer read;
//! - a merge publishes under a new name, so results from before it say a newer index is
//!   ready, and their next page is refused;
//! - a search asked again after an update that changed only the clocks says the index is
//!   behind, while Settings says it is current;
//! - an edit in the app starts a first build when no index serves searches (one that was
//!   cancelled, failed or cannot be read), sending every text to a paid service again.
use super::*;
use agent_history::archive::ConversationMark;
use std::collections::BTreeMap;
use std::sync::Mutex;
use vault_core::ai::conversation_vectors;

fn text(name: &str, n: usize) -> String {
    format!("SPREAD {name} passage {n}")
}
fn session(root: &Path, name: &str, texts: &[String]) {
    let mut rows =
        vec![json!({"type":"session","version":3,"id":name,"timestamp":"2026-11-10T12:00:00Z"})];
    for (n, text) in texts.iter().enumerate() {
        let role = if n % 2 == 0 { "user" } else { "assistant" };
        let parent = n.checked_sub(1).map(|i| format!("{name}-{i}"));
        rows.push(fixtures::pi_message(&format!("{name}-{n}"), parent.as_deref(), role, text));
    }
    write(&root.join(format!("sessions/{name}.jsonl")), &fixtures::jsonl(&rows));
}
/// Texts sent to the embedding service so far, in order.
fn embedded(p: &provider::Provider) -> Vec<String> {
    p.requests
        .lock()
        .unwrap()
        .iter()
        .filter(|(path, _)| path.ends_with("/embeddings"))
        .flat_map(|(_, q)| {
            q["input"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        })
        .collect()
}
/// Every hit of a semantic search: address, chunk, score and text, page by page.
fn hits(f: &support::Fixture, query: &str) -> Vec<Value> {
    let mut cursor = Value::Null;
    let mut out = vec![];
    loop {
        let stream = kinds::chats::search(
            &f.session,
            from_value(json!({"query":query,"mode":"semantic","cursor":cursor})).unwrap(),
        )
        .unwrap();
        let result = paging::frames(stream);
        let last = result.last().unwrap();
        assert_eq!(last["type"], "finished", "{last}");
        for frame in result.iter().filter(|frame| frame["type"] == "passages") {
            for item in frame["payload"]["items"].as_array().unwrap() {
                out.push(json!([item["address"], item["chunk"], item["score"], item["text"]]));
            }
        }
        cursor = last["payload"]["nextCursor"].clone();
        if cursor.is_null() {
            return out;
        }
    }
}
/// The last frame of a semantic search's first page.
fn finished(f: &support::Fixture, query: &str) -> Value {
    let stream = kinds::chats::search(
        &f.session,
        from_value(json!({"query":query,"mode":"semantic","cursor":null})).unwrap(),
    )
    .unwrap();
    let last = paging::frames(stream).pop().unwrap();
    assert_eq!(last["type"], "finished", "{last}");
    last["payload"].clone()
}
fn texts(hits: &[Value]) -> Vec<String> {
    hits.iter().map(|hit| hit[3].as_str().unwrap().to_owned()).collect()
}
/// Each piece directory and the bytes of its files.
fn pieces(root: &Path) -> BTreeMap<String, BTreeMap<String, Vec<u8>>> {
    let Ok(entries) = std::fs::read_dir(root) else { return BTreeMap::new() };
    entries
        .map(|e| e.unwrap())
        .filter(|e| {
            e.file_name().to_string_lossy().starts_with("generation-")
                && e.file_type().unwrap().is_dir()
        })
        .map(|e| {
            let files = std::fs::read_dir(e.path())
                .unwrap()
                .map(|f| {
                    let f = f.unwrap();
                    (f.file_name().into_string().unwrap(), std::fs::read(f.path()).unwrap())
                })
                .collect();
            (e.file_name().into_string().unwrap(), files)
        })
        .collect()
}
fn wait_ready(f: &support::Fixture, job: &Value) {
    let now = Instant::now();
    loop {
        let s = semantic::status(&f.session, from_value(json!({})).unwrap()).unwrap();
        if (job.is_null() || s["job"]["jobId"] == job["jobId"]) && s["job"]["state"] == "ready" {
            return;
        }
        assert_ne!(s["job"]["state"], "failed", "{s}");
        assert!(now.elapsed() < Duration::from_secs(60), "{s}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Wait until the index serves the archive as it is, without asking for a build.
fn wait_caught_up(f: &support::Fixture) {
    let now = Instant::now();
    loop {
        let s = semantic::status(&f.session, from_value(json!({})).unwrap()).unwrap();
        if s["stale"] == false && s["job"]["state"] == "ready" {
            return;
        }
        assert_ne!(s["job"]["state"], "failed", "{s}");
        assert!(now.elapsed() < Duration::from_secs(30), "the index did not catch up: {s}");
        std::thread::sleep(Duration::from_millis(25));
    }
}
fn status(f: &support::Fixture) -> anyhow::Result<Value> {
    semantic::status(&f.session, from_value(json!({})).unwrap())
}
fn edit(f: &support::Fixture, q: Value) {
    kinds::chats::edit(&f.session, from_value(q).unwrap(), events()).unwrap();
}

struct Updates<'a> {
    f: &'a support::Fixture,
    p: &'a provider::Provider,
    root: std::path::PathBuf,
    index: std::path::PathBuf,
    counts: Vec<usize>,
    /// Each conversation's id by name; one in the trash is not in the list.
    ids: BTreeMap<String, String>,
}
impl Updates<'_> {
    fn backup(&self) {
        let source = SourceRoot { harness: Harness::Pi, root: self.root.clone() };
        self.f.vault().agent_history().unwrap().backup(&[source], &Default::default()).unwrap();
    }
    /// Bring the index up to date; returns the texts sent to the embedding service. A piece
    /// still there afterwards is the same, byte for byte.
    fn update(&mut self) -> Vec<String> {
        let before = (embedded(self.p).len(), pieces(&self.index));
        let job = semantic::control(
            &self.f.session,
            from_value(json!({"action":"build"})).unwrap(),
            events(),
        )
        .unwrap();
        wait_ready(self.f, &job);
        let after = pieces(&self.index);
        for (name, files) in &before.1 {
            if let Some(now) = after.get(name) {
                assert_eq!(now, files, "piece {name} changed after it was written");
            }
        }
        self.counts.push(after.len());
        embedded(self.p)[before.0..].to_vec()
    }
    fn find_ids(&mut self) {
        let list = self.f.vault().agent_history().unwrap().chat_list(&Default::default()).unwrap();
        for item in list["items"].as_array().unwrap() {
            let title = item["title"].as_str().unwrap();
            if let Some(name) =
                title.strip_prefix("SPREAD ").and_then(|t| t.strip_suffix(" passage 0"))
            {
                self.ids.insert(name.to_owned(), item["id"].as_str().unwrap().to_owned());
            }
        }
    }
    fn mark(&self, name: &str, trash: bool) {
        let mark = ConversationMark { trash: Some(trash), ..Default::default() };
        let a = self.f.vault().agent_history().unwrap();
        a.mark_conversation(&self.ids[name], &mark, true).unwrap();
    }
}

#[test]
fn updates_and_merges_answer_as_a_build_from_nothing() {
    let f = support::Fixture::encrypted();
    let p = provider::Provider::new();
    configure(&f, &p);
    let root = f.temp.path().join("pi");
    let index =
        f.paths().artifact_path(vault_layout::ArtifactId::AgentHistorySearch).join("semantic");
    let mut conversations: BTreeMap<String, Vec<String>> = (0..6)
        .map(|c| {
            let name = format!("c{c}");
            let texts = (0..6).map(|n| text(&name, n)).collect();
            (name, texts)
        })
        .collect();
    // One text in two conversations: an index keeps one vector for it.
    let shared = "SPREAD shared passage".to_owned();
    conversations.get_mut("c0").unwrap()[5] = shared.clone();
    conversations.get_mut("c5").unwrap()[5] = shared.clone();
    let write_all = |conversations: &BTreeMap<String, Vec<String>>| {
        for (name, texts) in conversations {
            session(&root, name, texts);
        }
    };
    write_all(&conversations);
    let mut u = Updates {
        f: &f,
        p: &p,
        root: root.clone(),
        index: index.clone(),
        counts: vec![],
        ids: BTreeMap::new(),
    };
    u.backup();
    u.find_ids();
    assert_eq!(u.ids.len(), 6, "{:?}", u.ids);
    prefs(&f, json!({"buildSemanticIndex":true}));
    wait_ready(&f, &Value::Null);
    let first = embedded(&p);
    assert_eq!(first.iter().filter(|t| **t == shared).count(), 1, "{first:?}");
    assert_eq!(u.update(), Vec::<String>::new(), "nothing changed");

    // Text added to a conversation: only the new text is sent, and its old version is gone.
    let added = vec![text("c1", 6), text("c1", 7)];
    conversations.get_mut("c1").unwrap().extend(added.clone());
    write_all(&conversations);
    u.backup();
    assert_eq!(u.update(), added);
    let found = texts(&hits(&f, "kitten"));
    for t in &conversations["c1"] {
        assert_eq!(found.iter().filter(|x| *x == t).count(), 1, "{t} in {found:?}");
    }

    // Into the trash and back: nothing is sent either way.
    u.mark("c2", true);
    assert_eq!(u.update(), Vec::<String>::new());
    let found = texts(&hits(&f, "kitten"));
    assert!(conversations["c2"].iter().all(|t| !found.contains(t)), "{found:?}");
    u.mark("c2", false);
    assert_eq!(u.update(), Vec::<String>::new());
    let found = texts(&hits(&f, "kitten"));
    assert!(conversations["c2"].iter().all(|t| found.contains(t)), "{found:?}");

    // An edited passage: only its new text is sent, and its old text is gone.
    let edited = format!("{} edited", text("c3", 2));
    conversations.get_mut("c3").unwrap()[2] = edited.clone();
    write_all(&conversations);
    u.backup();
    assert_eq!(u.update(), vec![edited.clone()]);
    let found = texts(&hits(&f, "kitten"));
    assert!(found.contains(&edited) && !found.contains(&text("c3", 2)), "{found:?}");

    // A conversation that keeps going, one update at a time: the pieces after the base
    // are merged along the way.
    for n in 6..18 {
        let next = text("c4", n);
        conversations.get_mut("c4").unwrap().push(next.clone());
        write_all(&conversations);
        u.backup();
        assert_eq!(u.update(), vec![next]);
    }
    // Most conversations put in the trash: the next update merges every piece.
    for name in ["c0", "c1", "c2", "c3"] {
        u.mark(name, true);
    }
    assert_eq!(u.update(), Vec::<String>::new());
    // Both kinds of merge ran: some of the pieces after the base, then every piece.
    let counts = &u.counts;
    assert!(counts.windows(2).any(|w| 1 < w[1] && w[1] < w[0]), "{counts:?}");
    assert_eq!(counts.last(), Some(&1), "{counts:?}");

    let queries = ["kitten", "plain words"];
    let updated = queries.map(|q| hits(&f, q));
    // The same archive, indexed from nothing.
    prefs(&f, json!({"buildSemanticIndex":false}));
    let preview = semantic::preview_free(&f.session, from_value(json!({})).unwrap()).unwrap();
    semantic::free(
        &f.session,
        from_value(json!({"previewId":preview["previewId"],"confirm":true})).unwrap(),
    )
    .unwrap();
    assert!(pieces(&index).is_empty());
    prefs(&f, json!({"buildSemanticIndex":true}));
    wait_ready(&f, &Value::Null);
    assert_eq!(pieces(&index).len(), 1);
    for (query, updated) in queries.iter().zip(&updated) {
        let fresh = hits(&f, query);
        assert!(!fresh.is_empty());
        assert_eq!(updated, &fresh, "{query}");
    }
}

/// Conversations `c0`..`c{n-1}` of four texts each, backed up and indexed.
fn indexed<'a>(f: &'a support::Fixture, p: &'a provider::Provider, n: usize) -> Updates<'a> {
    configure(f, p);
    let root = f.temp.path().join("pi");
    for c in 0..n {
        let name = format!("c{c}");
        session(&root, &name, &(0..4).map(|i| text(&name, i)).collect::<Vec<_>>());
    }
    let index =
        f.paths().artifact_path(vault_layout::ArtifactId::AgentHistorySearch).join("semantic");
    let mut u = Updates { f, p, root, index, counts: vec![], ids: BTreeMap::new() };
    u.backup();
    u.find_ids();
    prefs(f, json!({"buildSemanticIndex":true}));
    wait_ready(f, &Value::Null);
    u
}

#[test]
fn trash_and_restore_in_the_app_bring_the_index_up_to_date() {
    let f = support::Fixture::encrypted();
    let p = provider::Provider::new();
    // Enough conversations that one in the trash leaves no merge to do.
    let u = indexed(&f, &p, 6);
    let sent = embedded(&p).len();
    for (action, found) in [("trash", false), ("restore", true)] {
        edit(&f, json!({"action":action,"id":u.ids["c1"]}));
        wait_caught_up(&f);
        let hits = texts(&hits(&f, "kitten"));
        for t in (0..4).map(|i| text("c1", i)) {
            assert_eq!(hits.contains(&t), found, "after {action}: {t} in {hits:?}");
        }
    }
    // Only the searches' query was sent.
    let sent = &embedded(&p)[sent..];
    assert!(sent.iter().all(|t| t == "kitten"), "a mark sent {sent:?}");
}

#[test]
fn a_damaged_manifest_is_built_again_and_an_unreadable_one_is_kept() {
    let f = support::Fixture::encrypted();
    let p = provider::Provider::new();
    let u = indexed(&f, &p, 2);
    let current = u.index.join("current");
    let serving = status(&f).unwrap()["serving"]["generation"].clone();
    let kept = pieces(&u.index);

    // Permissions decide nothing for a process that may read every file.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |m| std::fs::set_permissions(&current, std::fs::Permissions::from_mode(m));
        mode(0o000).unwrap();
        if std::fs::read(&current).is_err() {
            assert!(status(&f).is_err(), "a manifest that cannot be read is not missing");
            let (tx, rx) = mpsc::channel();
            let job = semantic::control(
                &f.session,
                from_value(json!({"action":"build"})).unwrap(),
                Arc::new(move |_, row| drop(tx.send(row))),
            )
            .unwrap();
            let end = loop {
                let row = rx.recv_timeout(Duration::from_secs(60)).unwrap();
                if row["jobId"] == job["jobId"] && row["state"] != "running" {
                    break row;
                }
            };
            assert_eq!(end["state"], "failed", "{end}");
            mode(0o600).unwrap();
            assert_eq!(pieces(&u.index), kept, "the index was rewritten");
            assert_eq!(status(&f).unwrap()["serving"]["generation"], serving);
        } else {
            mode(0o600).unwrap();
        }
    }

    std::fs::write(&current, b"not a manifest").unwrap();
    let s = status(&f).unwrap();
    assert!(s["serving"].is_null() && s["stale"] == true, "{s}");
    // An edit brings an index that serves up to date; with none, it starts nothing.
    let sent = embedded(&p).len();
    edit(&f, json!({"action":"star","id":u.ids["c0"],"on":true}));
    assert_eq!(status(&f).unwrap()["job"]["jobId"], s["job"]["jobId"], "a star started a build");
    assert_eq!(embedded(&p).len(), sent);
    // The next update, here the one turning the index on again starts, builds it again.
    prefs(&f, json!({"buildSemanticIndex":false}));
    prefs(&f, json!({"buildSemanticIndex":true}));
    wait_caught_up(&f);
    let found = texts(&hits(&f, "kitten"));
    for t in ["c0", "c1"].iter().flat_map(|c| (0..4).map(|i| text(c, i))) {
        assert!(found.contains(&t), "{t} in {found:?}");
    }
    assert!(pieces(&u.index).keys().all(|k| !kept.contains_key(k)), "old pieces were left");
}

#[test]
fn a_search_asked_again_after_a_star_says_the_index_is_current() {
    let f = support::Fixture::encrypted();
    let p = provider::Provider::new();
    let u = indexed(&f, &p, 2);
    let first = finished(&f, "kitten");
    assert_eq!(first["stale"], false, "{first}");
    // A star changes the clocks the index records and nothing it holds: the update keeps the
    // name, and the ranking kept from the first search answers again.
    edit(&f, json!({"action":"star","id":u.ids["c0"],"on":true}));
    wait_caught_up(&f);
    let again = finished(&f, "kitten");
    assert_eq!(again["generation"], first["generation"], "the update renamed the index");
    assert_eq!(again["stale"], false, "{again}");
}

#[test]
fn publications_are_announced_and_a_merge_keeps_its_name() {
    let f = support::Fixture::encrypted();
    let p = provider::Provider::new();
    let u = indexed(&f, &p, 6);
    let archive = f.vault().agent_history().unwrap();
    let mut texts: Vec<String> = (0..4).map(|i| text("c4", i)).collect();
    for n in 4..40 {
        texts.push(text("c4", n));
        session(&u.root, "c4", &texts);
        u.backup();
        // Each event, with what searches read when it was sent.
        let rows = Arc::new(Mutex::new(Vec::<Value>::new()));
        let job = {
            let (rows, archive) = (rows.clone(), archive.clone());
            semantic::control(
                &f.session,
                from_value(json!({"action":"build"})).unwrap(),
                Arc::new(move |_, mut row| {
                    let g = conversation_vectors::current(&archive).unwrap().unwrap();
                    row["read"] = json!([g.generation, g.built_at, g.passages]);
                    rows.lock().unwrap().push(row);
                }),
            )
            .unwrap()
        };
        wait_ready(&f, &job);
        let rows = rows.lock().unwrap();
        let ended = |r: &&Value| r["state"] != "running";
        let end = rows.iter().find(ended).unwrap();
        if end["published"] != 2 {
            assert_eq!(end["published"], 1, "{end}");
            continue;
        }
        // An update, then its merge: each is announced while the job runs, and the merge
        // keeps the name, time and passages searches read.
        let at = |count: u64| {
            rows.iter().find(|r| r["state"] == "running" && r["published"] == count).unwrap()
        };
        assert_eq!(at(1)["read"], at(2)["read"], "{rows:?}");
        assert_eq!(end["read"], at(2)["read"]);
        return;
    }
    panic!("no update merged");
}
