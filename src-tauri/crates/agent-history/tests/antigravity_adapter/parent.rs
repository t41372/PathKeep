//! Responsibilities: prove a native subagent-fork parent survives empty trajectory metadata, and
//! that a subagent's assignment is not searched as the person's words.
//! Not responsible for: running a native agent or reading personal conversations.

use super::*;
use agent_history::SearchQuery;
#[test]
fn a_subagent_fork_parent_survives_later_empty_metadata() {
    let tmp = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Antigravity, root: tmp.path().join("tool") };
    body(&root.root, MAIN, include_str!("../fixtures/antigravity/coordinator.sql"))
        .execute("DELETE FROM steps WHERE step_type=127", [])
        .unwrap();
    let db = body(&root.root, CHILD, include_str!("../fixtures/antigravity/worker.sql"));
    let mut reference = vec![0x28, 6, 0x32, 36]; // reference_type=SUBAGENT_FORK, conversation_id
    reference.extend_from_slice(MAIN.as_bytes());
    db.execute("INSERT INTO parent_references VALUES (0,?1)", [reference]).unwrap();
    db.execute("UPDATE trajectory_metadata_blob SET data=x''", []).unwrap();
    drop(db);
    let a = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    a.backup(&[root], &Default::default()).unwrap();
    let chats = a.list_sessions(&SessionQuery::default()).unwrap().items;
    let child = chats.iter().find(|s| s.native_id == CHILD).unwrap();
    let parent = chats.iter().find(|s| s.native_id == MAIN).unwrap();
    assert_eq!(child.parent_id.as_ref(), Some(&parent.id));
}

/// An Antigravity worker's assignment is an ordinary input step in its own body, so it was
/// classified as the person's words. Its coordinator sent it: like a Claude subagent's
/// assignment, it is not what the person said and not searchable text. Every reader of the
/// spans has to agree: the search index, Records' counts, the ranked search Ask and the MCP tool
/// use, and the passages the semantic index embeds. When the index held the assignment and the
/// check after it did not, the ranked search failed for the whole page and a Records card counted
/// a hit it could not show. The title may still come from it, so only record text is checked.
#[test]
fn a_subagent_s_assignment_is_not_searched_as_the_person_s_words() {
    let tmp = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Antigravity, root: tmp.path().join("tool") };
    body(&root.root, MAIN, include_str!("../fixtures/antigravity/coordinator.sql"));
    body(&root.root, CHILD, include_str!("../fixtures/antigravity/worker.sql"));
    let a = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    a.backup(&[root], &BackupOptions { read_git: false, ..Default::default() }).unwrap();
    let chats = a.list_sessions(&SessionQuery::default()).unwrap().items;
    let child = chats.iter().find(|s| s.native_id == CHILD).unwrap();
    assert!(child.parent_id.is_some(), "the worker is a subagent");
    let cards = |query: &str| {
        let mut cards = Vec::new();
        a.stream_conversations(
            None,
            &serde_json::from_value(serde_json::json!({"query":query,"roles":["user"]})).unwrap(),
            &vault_store::CancelToken::new(),
            |ty, payload| {
                if ty == "groups" {
                    cards.extend(payload["items"].as_array().into_iter().flatten().cloned());
                }
                Ok(())
            },
        )
        .unwrap();
        cards
    };
    // The person's own prompt is found by the same search.
    assert!(cards("orchard").iter().any(|c| c["snippets"].to_string().contains("orchard")));
    // The worker's title can come from its assignment, so its card can still show and count
    // that title. It shows no record. The ranked search below reads the same index, so a total
    // of zero there means Records has no unchecked occurrence to count either.
    let records = cards("assignment");

    let ranked = |text: &str| {
        a.search(&SearchQuery { text: text.into(), harness: None, project_path: None, limit: 8 })
    };
    assert!(ranked("orchard").unwrap().items.iter().any(|h| h.text.contains("orchard")));
    let page = ranked("assignment");

    let mut cursor = Default::default();
    let mut passages = Vec::new();
    loop {
        let rows = a.embedding_rows(&mut cursor).unwrap();
        if rows.is_empty() {
            break;
        }
        passages.extend(rows.into_iter().flat_map(|r| r.chunks).map(|c| c.text));
    }
    assert!(passages.iter().any(|t| t.contains("orchard")), "{passages:?}");
    let embedded: Vec<_> = passages.iter().filter(|t| t.contains("assignment")).collect();
    let records_ok = records.iter().all(|c| {
        c["snippets"] == serde_json::json!([]) && c["hits"] == u64::from(c["titleHit"] == true)
    });
    let ranked_ok = page.as_ref().is_ok_and(|p| p.items.is_empty() && p.total == 0);
    assert!(
        records_ok && ranked_ok && embedded.is_empty(),
        "the assignment is not what the person said:\nRecords {records:?}\nranked {:?}\nembedded \
         {embedded:?}",
        page.map(|p| (p.total, p.items.len()))
    );
}
