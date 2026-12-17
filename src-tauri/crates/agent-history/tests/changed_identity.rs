//! A development parser may have grouped the same evidence differently. Seed
//! its membership and marks in a closed archive, then use the public operations.
use agent_history::{Archive, Harness, SourceRoot, archive::ConversationMark};
use rusqlite::{Connection, params};
use std::{fs, io::Write, path::PathBuf};
use vault_layout::{ArtifactId, path};

struct Fixture {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    source: SourceRoot,
    empty_model: Vec<u8>,
}

impl Fixture {
    fn new(threads: &[&str]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("archive");
        drop(Archive::create_unencrypted(&root).unwrap());
        let empty_model = fs::read(path(&root, ArtifactId::AgentHistoryReadModel)).unwrap();
        let source = SourceRoot { harness: Harness::Codex, root: tmp.path().join("codex") };
        fs::create_dir_all(source.root.join("sessions")).unwrap();
        let f = Self { _tmp: tmp, root, source, empty_model };
        for (i, thread) in threads.iter().enumerate() {
            f.write(i, thread);
        }
        f.backup();
        f
    }
    fn file(&self, i: usize) -> PathBuf {
        self.source.root.join(format!("sessions/rollout-{i}.jsonl"))
    }
    fn write(&self, i: usize, thread: &str) {
        fs::write(self.file(i), format!("{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{thread}\",\"cwd\":\"/synthetic\"}}}}\n{{\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{{\"type\":\"output_text\",\"text\":\"part {i}\"}}]}}}}\n")).unwrap();
    }
    fn open(&self) -> Archive {
        Archive::open(&self.root, b"").unwrap()
    }
    fn backup(&self) -> i64 {
        self.open().backup(std::slice::from_ref(&self.source), &Default::default()).unwrap().run_id
    }
    fn evidence(&self) -> Connection {
        Connection::open(path(&self.root, ArtifactId::AgentHistoryEvidence)).unwrap()
    }
    fn members(&self) -> Vec<(String, String, i64)> {
        self.evidence().prepare("SELECT s.id,c.conversation_id,c.revision_id FROM ah_source_conversations c JOIN ah_sources s ON s.id=c.source_id ORDER BY s.relative_path").unwrap()
            .query_map([], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap().collect::<Result<_,_>>().unwrap()
    }
    fn legacy(&self, slots: &[usize]) {
        let db = self.evidence();
        let model = Connection::open(path(&self.root, ArtifactId::AgentHistoryReadModel)).unwrap();
        let members = self.members();
        for &slot in slots {
            let (src, _, rev) = &members[slot];
            db.execute(
                "UPDATE ah_source_conversations SET conversation_id='legacy' WHERE source_id=?1",
                [src],
            )
            .unwrap();
            db.execute("UPDATE OR REPLACE ah_run_conversations SET conversation_id='legacy' WHERE source_id=?1",[src]).unwrap();
            db.execute("INSERT OR IGNORE INTO ah_conversation_digests SELECT 'legacy',digest FROM ah_revisions WHERE id=?1",[rev]).unwrap();
            model
                .execute("UPDATE ah_sessions SET conversation_id='legacy' WHERE id=?1", [src])
                .unwrap();
        }
        db.execute("DELETE FROM ah_conversation_digests WHERE conversation_id<>'legacy' AND conversation_id NOT IN (SELECT conversation_id FROM ah_source_conversations)",[]).unwrap();
        db.execute("INSERT INTO ah_user_state VALUES('legacy',1,1,123,'Personal title')", [])
            .unwrap();
        // Force a real parse even when the bytes did not change.
        db.execute("DELETE FROM ah_parse_reports", []).unwrap();
    }
    fn rebuild(&self) {
        fs::write(path(&self.root, ArtifactId::AgentHistoryReadModel), &self.empty_model).unwrap();
        self.open().rebuild_from_retained_evidence(&Default::default()).unwrap();
    }
    fn marks(&self, id: &str) -> i64 {
        self.evidence().query_row("SELECT COUNT(*) FROM ah_user_state WHERE conversation_id=? AND starred=1 AND put_away=1 AND trashed_at=123 AND title='Personal title'",[id],|r|r.get(0)).unwrap()
    }
    fn receipt(&self, run: i64) -> (String, String, i64, i64, String) {
        self.evidence().query_row("SELECT public_id,status,started_at,finished_at,report_json FROM ah_backup_runs WHERE id=?1",
            [run],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap()
    }
    fn outcome(&self, run: i64) -> Vec<String> {
        self.evidence()
            .prepare("SELECT outcome FROM ah_run_conversations WHERE run_id=? ORDER BY outcome")
            .unwrap()
            .query_map([run], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }
}

fn appended(threads: &[&str]) {
    let f = Fixture::new(threads);
    let original = f.members();
    f.legacy(&(0..threads.len()).collect::<Vec<_>>());
    let old = f.outcome(1);
    let receipt = f.receipt(1);
    let bytes = fs::read(f.file(0)).unwrap();
    fs::OpenOptions::new()
        .append(true)
        .open(f.file(0))
        .unwrap()
        .write_all(b"{\"type\":\"turn_context\",\"payload\":{}}\n")
        .unwrap();
    let run = f.backup();
    assert_eq!(f.outcome(run), ["updated-root"]);
    assert_eq!(f.outcome(1), old);
    assert_eq!(f.receipt(1), receipt);
    assert_eq!(f.marks("legacy"), 1);
    assert_eq!(f.marks(&original[0].1), 1);
    let mut retained = Vec::new();
    f.open().write_raw(original[0].2, &mut retained).unwrap();
    assert_eq!(retained, bytes);
}
#[test]
fn append_and_parser_change_count_one_updated_root() {
    appended(&["thread"]);
}
#[test]
fn two_rollouts_moving_together_count_one_updated_root() {
    appended(&["thread", "thread"]);
}

#[test]
fn rebuilt_membership_is_canonical_before_the_next_backup() {
    let f = Fixture::new(&["thread"]);
    let y = f.members();
    f.legacy(&[0]);
    f.rebuild();
    assert_eq!(f.members(), y);
    assert_eq!(f.marks(&y[0].1), 1);
    assert!(f.outcome(f.backup()).is_empty());
}
#[test]
fn clearing_the_copied_star_survives_two_rebuilds() {
    let f = Fixture::new(&["thread"]);
    let (src, y, _) = f.members().remove(0);
    f.legacy(&[0]);
    let a = f.open();
    a.reparse_source(&src, &Default::default()).unwrap();
    assert_eq!(f.marks(&y), 1);
    a.mark_conversation(&y, &ConversationMark { starred: Some(false), ..Default::default() }, true)
        .unwrap();
    drop(a);
    for _ in 0..2 {
        f.rebuild();
        assert!(!f.open().session(&y).unwrap().starred);
    }
    assert_eq!(f.marks("legacy"), 1);
}
#[test]
fn replacement_bytes_do_not_inherit_trash() {
    let f = Fixture::new(&["first"]);
    let (src, _, _) = f.members().remove(0);
    f.legacy(&[0]);
    f.write(0, "unrelated");
    let run = f.backup();
    assert_eq!(f.outcome(run), ["new-root"]);
    let y = f.members()[0].1.clone();
    assert_eq!(f.marks(&y), 0);
    assert_eq!(f.marks("legacy"), 1);
    assert_eq!(
        f.evidence()
            .query_row("SELECT COUNT(*) FROM ah_identity_copies WHERE to_id=?", [y], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(f.members()[0].0, src);

    // Even a matching native thread ID and a second, byte-identical rollout
    // cannot establish continuity for a replaced member of the old set.
    let group = Fixture::new(&["thread", "thread"]);
    let y = group.members()[0].1.clone();
    group.legacy(&[0, 1]);
    let file = group.file(1);
    let text = fs::read_to_string(&file).unwrap().replace("part 1", "replacement content");
    fs::write(file, text).unwrap();
    let run = group.backup();
    assert_eq!(group.outcome(run), ["new-root"]);
    assert_eq!(group.marks(&y), 0);
    assert_eq!(group.marks("legacy"), 1);
}
#[test]
fn split_membership_does_not_copy_marks() {
    let f = Fixture::new(&["one", "two"]);
    let members = f.members();
    f.legacy(&[0, 1]);
    f.rebuild();
    assert_eq!(f.members(), members);
    for (_, id, _) in members {
        assert_eq!(f.marks(&id), 0);
    }
    assert_eq!(f.marks("legacy"), 1);
}
#[test]
fn an_existing_destination_does_not_inherit_merged_marks() {
    let f = Fixture::new(&["thread", "thread"]);
    let members = f.members();
    f.legacy(&[0]);
    f.rebuild();
    assert_eq!(f.members(), members);
    assert_eq!(f.marks(&members[0].1), 0);
    assert_eq!(f.marks("legacy"), 1);
}
#[test]
fn an_unidentified_revision_survives_rebuild_as_raw_evidence() {
    let f = Fixture::new(&[]);
    let bytes = b"{\"kind\":\"future.thread\"}\n";
    fs::write(f.file(0), bytes).unwrap();
    f.backup();
    let db = f.evidence();
    let (src, rev): (String, i64) = db
        .query_row("SELECT id,latest_revision_id FROM ah_sources", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    db.execute("INSERT INTO ah_source_conversations VALUES(?,'legacy',0,?)", params![src, rev])
        .unwrap();
    db.execute("INSERT INTO ah_user_state VALUES('legacy',1,1,123,'Personal title')", []).unwrap();
    drop(db);
    f.rebuild();
    assert!(f.members().is_empty());
    assert_eq!(f.marks("legacy"), 1);
    let mut raw = vec![];
    f.open().write_raw(rev, &mut raw).unwrap();
    assert_eq!(raw, bytes);
}

#[test]
fn a_cleared_destination_row_takes_precedence_over_old_marks() {
    let f = Fixture::new(&["thread"]);
    let (_, y, _) = f.members().remove(0);
    f.legacy(&[0]);
    f.evidence().execute("INSERT INTO ah_user_state(conversation_id) VALUES(?1)", [&y]).unwrap();
    f.rebuild();
    let s = f.open().session(&y).unwrap();
    assert!(!s.starred && !s.put_away && !s.trashed);
    assert_ne!(s.title.as_deref(), Some("Personal title"));
    assert_eq!(f.marks("legacy"), 1);
}
