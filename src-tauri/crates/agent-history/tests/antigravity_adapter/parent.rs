//! Responsibilities: prove a native subagent-fork parent survives empty trajectory metadata.
//! Not responsible for: running a native agent or reading personal conversations.

use super::*;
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
