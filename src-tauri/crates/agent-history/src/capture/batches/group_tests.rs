//! Exercise the two writers at deterministic group boundaries with real grants,
//! lane output and databases. The consumer closes its sender after the last window.
use super::*;
use crate::capture::{publication, publication_timer::Publisher};
use std::{fs, sync::Arc};

fn append_to_peers(root: &SourceRoot, message: &str) {
    use std::io::Write;
    let dir = root.root.join("projects/test");
    fs::create_dir_all(&dir).unwrap();
    for n in 0..6 {
        let id = format!("peer-{n}");
        let row = serde_json::json!({"type":"user","sessionId":id,"uuid":format!("{id}-{message}"),"message":{"role":"user","content":message}});
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(format!("{id}.jsonl")))
            .unwrap();
        writeln!(file, "{row}").unwrap();
    }
}

fn save_groups(
    archive: &Archive,
    root: &SourceRoot,
    options: &BackupOptions,
    groups: Vec<std::ops::Range<usize>>,
) -> Result<()> {
    // As the backup entry does: macOS's temporary folder is reached through a link, and a
    // root left unresolved finds none of the sources the first backup saved.
    let normalized = crate::capture::roots::normalize_sources(archive, std::slice::from_ref(root))?;
    let root = &normalized[0];
    let roots = std::slice::from_ref(root);
    let run = archive.start_backup_run()?;
    let mut inventory = publication::inventory(root, options)?;
    let pending =
        publication::Pending::plan(archive, roots, std::slice::from_mut(&mut inventory), options)?;
    archive.begin_identity_batch()?;
    let dest = Destination { archive, root, run, root_id: &inventory.root_id };
    let files = &inventory.files;
    assert_eq!(Some(files.len()), groups.last().map(|range| range.end));
    Publisher::run(archive, options, pending, |publisher| {
        let (result, cleanup) = crate::capture::preparation::with_lanes(
            archive,
            root,
            roots,
            files,
            options,
            |lanes| {
                let mut queue = VecDeque::new();
                let mut credits = Vec::new();
                for index in 0..files.len() {
                    let output = lanes.take_charged(index)?;
                    queue.push_back(output.item);
                    credits.extend(output.credit);
                }
                let window = Window { first: 0, queue, groups, _credits: credits };
                let (send, work) = crossbeam_channel::bounded(1);
                let (reply, _receipts) = crossbeam_channel::unbounded();
                send.send(window).unwrap();
                drop(send);
                pipeline::run(dest, options, files, publisher, None, work, reply)
            },
        );
        result.and(cleanup)
    })
}

#[test]
fn stop_preserves_coverage_of_groups_that_never_saved() {
    let temp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let root = SourceRoot { harness: crate::Harness::ClaudeCode, root: temp.path().join("claude") };
    append_to_peers(&root, "original");
    archive.backup(std::slice::from_ref(&root), &Default::default()).unwrap();
    append_to_peers(&root, "edited");
    let cancel = vault_store::CancelToken::new();
    let stop = cancel.clone();
    let options = BackupOptions {
        cancel,
        after_group_save: Some(Arc::new(move |files| {
            assert_eq!(files, 2);
            stop.cancel();
        })),
        ..Default::default()
    };
    let stopped = save_groups(&archive, &root, &options, vec![0..2, 2..6]);
    assert!(matches!(stopped, Err(Error::Cancelled)), "{stopped:?}");
    let untouched = archive
        .store
        .read(Db::AgentHistoryEvidence, |tx| {
            tx.query(
                "SELECT source_id FROM ah_revisions GROUP BY source_id HAVING count(*)=1",
                (),
                |r| Ok(r.get::<String>(0)?),
            )
        })
        .unwrap();
    assert_eq!(untouched.len(), 4);
    let bits: Vec<_> = archive
        .store
        .read(Db::AgentHistoryReadModel, move |tx| {
            let mut state = tx.prepare(
                "SELECT c.complete,s.raw_head_current FROM ah_coverage c
             JOIN ah_sessions s ON s.id=c.source_id WHERE s.id=?1",
            )?;
            untouched
                .iter()
                .map(|id| {
                    state.query_one([id.as_str()], |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)))
                })
                .collect()
        })
        .unwrap();
    assert_eq!(bits, [(1, 1); 4]);
    drop(archive);
    let reopened = Archive::open(&temp.path().join("archive"), b"").unwrap();
    let resumed = reopened.backup(&[root], &Default::default()).unwrap();
    assert_eq!((resumed.captured, resumed.unchanged), (4, 2));
}

#[test]
fn install_failure_flushes_the_preceding_groups_memberships() {
    let temp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let root = SourceRoot { harness: crate::Harness::ClaudeCode, root: temp.path().join("claude") };
    append_to_peers(&root, "first save");
    let (send, saved) = crossbeam_channel::bounded(2);
    let options = BackupOptions {
        after_private_seal: Some(Arc::new(move |_, _| {
            send.send(()).unwrap();
            Ok(())
        })),
        before_model_group: Some(Arc::new(move |revision| {
            if revision == 1 {
                // The second private seal overlaps the first group's publication.
                for _ in 0..2 {
                    saved.recv_timeout(Duration::from_secs(10)).unwrap();
                }
                Ok(())
            } else {
                Err(vault_store::Error::IntegrityCheck {
                    detail: "injected install failure".into(),
                })
            }
        })),
        ..Default::default()
    };
    let error = save_groups(&archive, &root, &options, vec![0..3, 3..6]).unwrap_err();
    assert!(error.to_string().contains("injected install failure"), "{error}");
    let members = archive
        .store
        .read(Db::AgentHistoryEvidence, |s| {
            s.query(
                "SELECT revision_id FROM ah_source_conversations ORDER BY revision_id",
                (),
                |r| Ok(r.get::<i64>(0)?),
            )
        })
        .unwrap();
    assert_eq!(members, [1, 2, 3]);
}

#[test]
fn stop_declines_a_fence_waiting_behind_a_model_write() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    use std::time::Instant;
    let temp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let root = SourceRoot { harness: crate::Harness::ClaudeCode, root: temp.path().join("claude") };
    append_to_peers(&root, "original");
    archive.backup(std::slice::from_ref(&root), &Default::default()).unwrap();
    append_to_peers(&root, "edited");
    let (inspected, all_inspected) = mpsc::channel();
    let count = AtomicUsize::new(0);
    let options = BackupOptions {
        after_inspection: Some(Arc::new(move |_| {
            if count.fetch_add(1, Ordering::Relaxed) == 5 {
                inspected.send(()).unwrap();
            }
        })),
        ..Default::default()
    };
    let role = Db::AgentHistoryReadModel;
    std::thread::scope(|scope| {
        let (ready, held) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let store = &archive.store;
        scope.spawn(move || {
            store
                .write(role, vault_store::Priority::Interactive, move |_| {
                    ready.send(()).unwrap();
                    wait.recv_timeout(Duration::from_secs(15)).unwrap();
                    Ok(())
                })
                .unwrap()
        });
        held.recv().unwrap();
        let pending = store.metrics(role).batch_pending;
        let capture = scope.spawn(|| save_groups(&archive, &root, &options, vec![0..2, 2..6]));
        all_inspected.recv_timeout(Duration::from_secs(10)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while store.metrics(role).batch_pending <= pending && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        let queued = store.metrics(role).batch_pending > pending;
        options.cancel.cancel();
        release.send(()).unwrap();
        assert!(queued, "the fence must be waiting when Stop arrives");
        assert!(matches!(
            capture.join().unwrap(),
            Err(Error::Cancelled | Error::Store(vault_store::Error::Cancelled { .. }))
        ));
    });
    let revisions = archive
        .store
        .read(Db::AgentHistoryEvidence, |tx| {
            tx.query_one("SELECT count(*) FROM ah_revisions", (), |r| Ok(r.get::<i64>(0)?))
        })
        .unwrap();
    let stale = archive
        .store
        .read(role, |tx| {
            tx.query_one(
                "SELECT count(*) FROM ah_sessions s JOIN ah_coverage c ON c.source_id=s.id
         WHERE s.raw_head_current=0 OR c.complete=0",
                (),
                |r| Ok(r.get::<i64>(0)?),
            )
        })
        .unwrap();
    assert_eq!((revisions, stale), (6, 0));
}

#[test]
fn corrupted_stored_chunk_preserves_the_old_head_and_publishes_healthy_siblings() {
    stored_fault(false);
}

#[test]
fn valid_chunk_at_the_wrong_ordinal_fails_the_whole_digest_only_for_its_revision() {
    stored_fault(true);
}

fn stored_fault(wrong_mapping: bool) {
    let temp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let root = SourceRoot { harness: crate::Harness::ClaudeCode, root: temp.path().join("claude") };
    append_to_peers(&root, "original");
    archive.backup(std::slice::from_ref(&root), &Default::default()).unwrap();
    append_to_peers(&root, "append");
    let damaged = Arc::new(std::sync::OnceLock::new());
    let observed = damaged.clone();
    let options = BackupOptions {
        after_private_seal: Some(Arc::new(move |a, seals| {
            assert_eq!(seals.len(), 6);
            let target = &seals[2];
            observed.set((target.id, target.source_id.clone())).unwrap();
            let (revision, other) = (target.id, seals[1].id);
            a.store.write(Db::AgentHistoryEvidence, vault_store::Priority::Batch, move |tx| {
                let count = if wrong_mapping {
                    tx.execute("UPDATE ah_revision_chunks SET chunk_hash=(SELECT chunk_hash FROM ah_revision_chunks WHERE revision_id=?2 AND ordinal=0) WHERE revision_id=?1 AND ordinal=0", vault_store::params![revision,other])?
                } else {
                    tx.execute("UPDATE ah_chunks SET data=zeroblob(length(data)) WHERE hash=(SELECT chunk_hash FROM ah_revision_chunks WHERE revision_id=?1 AND ordinal=0)",[revision])?
                };
                assert_eq!(count,1);
                Ok(())
            })?;
            Ok(())
        })),
        ..Default::default()
    };
    let result = save_groups(&archive, &root, &options, std::iter::once(0..6).collect());
    let (bad, source) = damaged.get().unwrap().clone();
    let before = archive.latest_revision(&source).unwrap().unwrap();
    assert!(before.id <= 6, "stored fault replaced the old head: {before:?}");
    result.expect("healthy siblings publish and the rejected ordinal returns to the consumer");
    assert!(matches!(archive.revision(bad), Err(Error::NotFound(_))));
    let mut raw = String::new();
    std::io::Read::read_to_string(&mut archive.raw_reader(before.id).unwrap(), &mut raw).unwrap();
    assert!(raw.contains("original") && !raw.contains("append"));
    let members=archive.store.read(Db::AgentHistoryEvidence, move |tx| {
        tx.query("SELECT latest_revision_id,c.revision_id FROM ah_sources s JOIN ah_source_conversations c ON c.source_id=s.id ORDER BY latest_revision_id",(),|r|Ok((r.get::<i64>(0)?,r.get::<i64>(1)?)))
    }).unwrap();
    assert_eq!(members.len(), 6);
    assert_eq!(members.iter().filter(|(r, m)| r == m && *r > 6 && *r != bad).count(), 5);
    let sessions = archive
        .store
        .read(Db::AgentHistoryReadModel, |tx| {
            tx.query(
                "SELECT revision_id,raw_head_current FROM ah_sessions ORDER BY revision_id",
                (),
                |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
            )
        })
        .unwrap();
    assert_eq!(sessions, members.iter().map(|(r, _)| (*r, 1)).collect::<Vec<_>>());
}

#[test]
fn stop_during_stored_readback_abandons_a_large_manifest_and_retry_saves_it() {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    let temp = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&temp.path().join("archive")).unwrap();
    let root = SourceRoot { harness: crate::Harness::Codex, root: temp.path().join("codex") };
    let dir = root.root.join("sessions");
    fs::create_dir_all(&dir).unwrap();
    let id = "12345678-1234-4000-8000-000000000001";
    let file = dir.join(format!("rollout-2026-11-01T00-00-00-{id}.jsonl.zst"));
    let header = serde_json::json!({"type":"session_meta","payload":{"id":id,"cwd":"/test"}});
    fs::write(&file, zstd::encode_all(format!("{header}\n").as_bytes(), 1).unwrap()).unwrap();
    a.backup(std::slice::from_ref(&root), &Default::default()).unwrap();
    let original = a.list_sources(&Default::default()).unwrap().items.remove(0);
    let size = 50u32 << 20;
    {
        let mut out = fs::OpenOptions::new().append(true).open(&file).unwrap();
        out.write_all(&0x184D2A50_u32.to_le_bytes()).unwrap();
        out.write_all(&size.to_le_bytes()).unwrap();
        std::io::copy(&mut std::io::Read::take(std::io::repeat(0), u64::from(size)), &mut out)
            .unwrap();
    }
    let cancel = vault_store::CancelToken::new();
    let stop = cancel.clone();
    let read = Arc::new(AtomicU64::new(0));
    let observed = read.clone();
    let options = BackupOptions {
        cancel,
        readback_progress: Some(Arc::new(move |_, n| {
            observed.store(n, Ordering::Relaxed);
            stop.cancel();
        })),
        ..Default::default()
    };
    let result = a.backup(std::slice::from_ref(&root), &options);
    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
    assert!((1..u64::from(size)).contains(&read.load(Ordering::Relaxed)));
    assert_eq!(a.source(&original.id).unwrap().latest_revision_id, original.latest_revision_id);
    let next = a.backup(&[root], &Default::default()).unwrap();
    assert_eq!(next.captured, 1);
    let revision = a.latest_revision(&original.id).unwrap().unwrap();
    let mut input = a.raw_reader(revision.id).unwrap();
    assert_eq!(
        std::io::copy(&mut input, &mut std::io::sink()).unwrap(),
        fs::metadata(&file).unwrap().len()
    );
}

mod storage_contracts;

mod completion_order_tests;
mod readback_repair;
