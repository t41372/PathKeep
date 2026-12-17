//! How shared rows are kept and given up. Ways it fails:
//! - collecting a version reads the same rows every batch and never finishes, when an older
//!   listed version still reads the first rows it looks at;
//! - a version that never served (a build that was dropped, or one with nothing to show after
//!   its conversation went away) keeps rows alive that only the collected version read;
//! - a new version, allocated while the conversation has no head, undoes a version that served
//!   and that a reader still holds;
//! - a conversation that comes back after it had no head writes every row again next to the
//!   ones still current, so readers see each twice.
use super::*;
use crate::Archive;
use vault_store::{Db, Priority, Session, Value, params};

const CONVERSATION: &str = "conversation";

fn listed(tx: &Session<'_>, publication: &str, version: i64, served: bool) {
    tx.execute(
        "INSERT INTO ah_reader_pub(publication,chain,version,served) VALUES(?1,1,?2,?3)",
        params![publication, version, served as i64],
    )
    .unwrap();
}

/// `n` mirror rows of chain 1 from ordinal `first`, valid from `born` until `died`.
fn rows(tx: &Session<'_>, first: i64, n: i64, born: i64, died: Option<i64>) {
    for ordinal in first..first + n {
        tx.execute(
            "INSERT INTO ah_chat_mirror(chain,source,ordinal,born,died,original) VALUES(1,'s',?1,?2,?3,?1)",
            params![ordinal, born, died],
        )
        .unwrap();
    }
}

fn count(tx: &Session<'_>, born: i64, died: Option<i64>) -> i64 {
    tx.query_one(
        "SELECT count(*) FROM ah_chat_mirror WHERE chain=1 AND born=?1 AND died IS ?2",
        params![born, died],
        |r| Ok(r.get::<i64>(0)?),
    )
    .unwrap()
}

fn seen_at(tx: &Session<'_>, version: i64) -> (i64, i64) {
    tx.query_one(
        &format!(
            "SELECT count(*),count(DISTINCT ordinal) FROM ah_chat_mirror t WHERE {}",
            visible("t", 1, 2)
        ),
        params![1, version],
        |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
    )
    .unwrap()
}

fn collect_all(tx: &Session<'_>, publication: &str) {
    for _ in 0..50 {
        if !collect(tx, publication, 256).unwrap() {
            return;
        }
    }
    panic!("collecting {publication} made no progress in 50 batches");
}

fn archive() -> (tempfile::TempDir, Archive) {
    let dir = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    archive
        .store
        .write(Db::AgentHistoryReadModel, Priority::Batch, |tx| {
            tx.execute(
                "INSERT INTO ah_reader_chain(conversation,id,next) VALUES(?1,1,4)",
                [CONVERSATION],
            )
        })
        .unwrap();
    (dir, archive)
}

#[test]
fn collecting_a_version_gets_past_rows_an_older_version_still_reads() {
    let (_dir, archive) = archive();
    archive
        .store
        .write(Db::AgentHistoryReadModel, Priority::Batch, |tx| {
            for (publication, version) in [("p1", 1), ("p2", 2), ("p3", 3)] {
                listed(tx, publication, version, true);
            }
            // More rows that only version 1 reads than one batch holds, ahead of the rest.
            rows(tx, 0, 600, 1, Some(2));
            rows(tx, 1000, 300, 2, Some(3));
            rows(tx, 2000, 100, 1, None);
            rows(tx, 3000, 30, 1, Some(3));
            rows(tx, 4000, 20, 2, None);
            rows(tx, 5000, 50, 3, None);
            collect_all(tx, "p2");
            assert_eq!(count(tx, 1, Some(2)), 600, "version 1 still reads these");
            assert_eq!(count(tx, 2, Some(3)), 0, "only version 2 read these");
            assert_eq!(count(tx, 1, None), 100);
            assert_eq!(count(tx, 1, Some(3)), 30, "version 1 still reads these");
            assert_eq!(count(tx, 2, None), 20, "version 3 still reads these");
            assert_eq!(count(tx, 3, None), 50);
            assert_eq!(Pin::of(tx, "p2")?, None);
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_version_that_never_served_keeps_no_row_alive() {
    let (_dir, archive) = archive();
    archive
        .store
        .write(Db::AgentHistoryReadModel, Priority::Batch, |tx| {
            listed(tx, "p1", 1, true);
            listed(tx, "p2", 2, true);
            // The build after the conversation went away: it ended version 2's rows, and no
            // reader ever read it.
            listed(tx, "p3", 3, false);
            rows(tx, 0, 40, 2, None);
            rows(tx, 100, 10, 2, Some(3));
            rows(tx, 200, 25, 1, None);
            rows(tx, 300, 15, 1, Some(2));
            collect_all(tx, "p2");
            assert_eq!(count(tx, 2, None), 0, "only version 2 read these");
            assert_eq!(count(tx, 2, Some(3)), 0, "only version 2 read these");
            assert_eq!(count(tx, 1, None), 25, "version 1 still reads these");
            assert_eq!(count(tx, 1, Some(2)), 15, "version 1 still reads these");
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_new_version_without_a_head_leaves_versions_that_served_alone() {
    let (_dir, archive) = archive();
    archive
        .store
        .write(Db::AgentHistoryReadModel, Priority::Batch, |tx| {
            // Version 1 served and is still held (a reader's pin); the conversation has no
            // head now.
            listed(tx, "p1", 1, true);
            rows(tx, 0, 10, 1, None);
            let pin = allocate(tx, "p4", CONVERSATION)?;
            assert_eq!(pin, Pin { chain: 1, version: 4 });
            assert_eq!(count(tx, 1, None), 10, "version 1's rows stay");
            assert_eq!(Pin::of(tx, "p1")?, Some(Pin { chain: 1, version: 1 }));
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_conversation_that_comes_back_reads_each_row_once() {
    let (_dir, archive) = archive();
    archive
        .store
        .write(Db::AgentHistoryReadModel, Priority::Batch, |tx| {
            listed(tx, "p1", 1, true);
            rows(tx, 0, 5, 1, None);
            let pin = allocate(tx, "p2", CONVERSATION)?;
            let mut writer = Writer::new("p2", &[&MIRROR]);
            let same = (0..5)
                .map(|o| {
                    (vec![Value::Text("s".into()), Value::Integer(o)], vec![Value::Integer(o)])
                })
                .collect();
            writer.write(tx, &MIRROR, same)?;
            writer.finish(tx)?;
            assert_eq!(seen_at(tx, pin.version), (5, 5), "each row once at the new version");
            assert_eq!(seen_at(tx, 1), (5, 5), "the held version reads what it did");
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_version_compared_against_a_held_one_writes_what_a_collected_version_ended() {
    let (_dir, archive) = archive();
    archive
        .store
        .write(Db::AgentHistoryReadModel, Priority::Batch, |tx| {
            // Version 1 is held; version 2 changed every row, then the conversation lost its
            // head and version 2 was collected first.
            listed(tx, "p1", 1, true);
            listed(tx, "p2", 2, true);
            rows(tx, 0, 5, 1, Some(2));
            for ordinal in 0..5 {
                tx.execute(
                    "INSERT INTO ah_chat_mirror(chain,source,ordinal,born,died,original) VALUES(1,'s',?1,2,NULL,?1+100)",
                    params![ordinal],
                )?;
            }
            collect_all(tx, "p2");
            assert_eq!(seen_at(tx, 1), (5, 5), "the held version reads what it did");
            // It comes back with version 1's content.
            let pin = allocate(tx, "p3", CONVERSATION)?;
            let mut writer = Writer::new("p3", &[&MIRROR]);
            let same = (0..5)
                .map(|o| (vec![Value::Text("s".into()), Value::Integer(o)], vec![Value::Integer(o)]))
                .collect();
            writer.write(tx, &MIRROR, same)?;
            writer.finish(tx)?;
            assert_eq!(seen_at(tx, pin.version), (5, 5), "every row at the new version");
            assert_eq!(seen_at(tx, 1), (5, 5), "the held version still reads what it did");
            Ok(())
        })
        .unwrap();
}

#[test]
fn undoing_a_version_brings_back_every_row_it_ended() {
    let (_dir, archive) = archive();
    archive
        .store
        .write(Db::AgentHistoryReadModel, Priority::Batch, |tx| {
            listed(tx, "p1", 1, true);
            // A build that never served ended 300 rows of version 1 and wrote 50 of its own.
            listed(tx, "p2", 2, false);
            rows(tx, 0, 300, 1, Some(2));
            rows(tx, 1000, 20, 1, None);
            rows(tx, 2000, 50, 2, None);
            collect_all(tx, "p2");
            assert_eq!(count(tx, 1, None), 320, "every row it ended is current again");
            assert_eq!(count(tx, 1, Some(2)), 0);
            assert_eq!(count(tx, 2, None), 0, "its own rows are gone");
            assert_eq!(Pin::of(tx, "p2")?, None);
            Ok(())
        })
        .unwrap();
}
