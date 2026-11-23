//! Backup, reader and raw export share the physical evidence, including a
//! decoded suffix that cannot be framed and objects a newer producer added.
use agent_history::{Archive, Harness, SourceRoot, capture::BackupOptions, read_model::JobControl};
use std::fs;

fn setup(tool: Harness) -> (tempfile::TempDir, Archive, SourceRoot) {
    let tmp = tempfile::tempdir().unwrap();
    let a = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let root = tmp.path().join("native");
    fs::create_dir(&root).unwrap();
    (tmp, a, SourceRoot { harness: tool, root })
}

#[test]
fn newer_claude_records_increment_the_reader_header_and_leave_raw_bytes_exact() {
    let (_tmp, a, source) = setup(Harness::ClaudeCode);
    let file = source.root.join("projects/p/s.jsonl");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let known=b"{\"type\":\"user\",\"sessionId\":\"s\",\"uuid\":\"u\",\"message\":{\"role\":\"user\",\"content\":\"before\"}}\n";
    fs::write(&file, known).unwrap();
    let backup = || a.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
    backup();
    let id = a.list_sessions(&Default::default()).unwrap().items.remove(0).id;
    assert_eq!(a.chat_header(&id).unwrap()["unparsedRecords"], 0);
    let mut bytes = known.to_vec();
    bytes.extend_from_slice(b"{\"type\":\"future\"}\n");
    bytes.extend_from_slice(b"{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"future_a\"},{\"type\":\"future_b\"}]}}\n");
    bytes.extend_from_slice(b"{\"type\":\"assistant\",\"uuid\":\"a\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"after\"}]}}\n");
    fs::write(&file, &bytes).unwrap();
    let run = backup();
    assert_eq!(run.status, "complete");
    assert!(
        run.issues
            .iter()
            .any(|n| n.code == "record-unrecognized" && n.detail.as_deref() == Some("2"))
    );
    let header = a.chat_header(&id).unwrap();
    assert_eq!(header["unparsedRecords"], 2);
    assert_eq!(header["coverage"]["complete"], false);
    assert_eq!(header["coverage"]["reason"], "partial_source");
    assert_eq!(header["physicalRecords"], 4);
    let head = a.reader_header(&id).unwrap();
    let revision = a.reader_sources(&head, None, 1).unwrap()[0].revision;
    let mut raw = Vec::new();
    a.write_raw(revision, &mut raw).unwrap();
    assert_eq!(raw, bytes);
    assert_eq!(fs::read(file).unwrap(), bytes);
}

#[test]
fn compressed_budget_preserves_proven_records_and_the_unknown_suffix_boundary() {
    let (_tmp, a, source) = setup(Harness::Codex);
    let file = source.root.join("sessions/rollout-example.jsonl.zst");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let prefix=b"{\"type\":\"session_meta\",\"payload\":{\"id\":\"bounded\",\"cwd\":\"/project\"}}\n{\"type\":\"response_item\",\"payload\":{\"type\":\"future\"}}\n";
    let plain=[prefix.as_slice(),b"{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"later\"}]}}\n"].concat();
    let bytes = zstd::stream::encode_all(plain.as_slice(), 1).unwrap();
    fs::write(&file, &bytes).unwrap();
    let budget = prefix.len() as u64 + 3;
    let run = a
        .backup(&[source], &BackupOptions { max_decoded_bytes: budget, ..Default::default() })
        .unwrap();
    assert_eq!(run.status, "complete");
    let id = a.list_sessions(&Default::default()).unwrap().items.remove(0).id;
    let header = a.chat_header(&id).unwrap();
    assert_eq!(header["physicalRecords"], 2);
    assert_eq!(header["unparsedRecords"], 1);
    assert_eq!(header["coverage"]["reason"], "unknown_suffix");
    let head = a.reader_header(&id).unwrap();
    let revision = a.reader_sources(&head, None, 1).unwrap()[0].revision;
    let mut locators = vec![];
    let job = JobControl { max_decoded_bytes: budget, ..Default::default() };
    let summary = a
        .scan_interpreted_revision(revision, &Default::default(), &job, &mut |row| {
            locators.push(row.locator);
            Ok(())
        })
        .unwrap();
    assert_eq!((summary.physical_records, summary.unread_records), (2, 1));
    let suffix = summary.unknown_suffix.unwrap();
    assert_eq!((suffix.decoded_offset, suffix.next_ordinal), (prefix.len() as u64, 2));
    let rev = a.revision(revision).unwrap();
    assert!(locators[1].frame.is_some());
    assert_eq!(
        a.record_bytes(&rev, &locators[1], 0, 1024, &Default::default()).unwrap().bytes,
        &prefix[locators[1].start.0 as usize..]
    );
    let mut saved = vec![];
    a.write_raw(revision, &mut saved).unwrap();
    assert_eq!(saved, bytes);
}

#[test]
fn missing_native_identity_preserves_the_previous_readable_revision() {
    let (_tmp, a, source) = setup(Harness::Codex);
    let file = source.root.join("sessions/rollout-example.jsonl");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let unknown = b"{\"type\":\"future\",\"payload\":{\"id\":\"invented\"}}\n";
    fs::write(&file, unknown).unwrap();
    let backup = || a.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
    backup();
    assert!(a.list_sessions(&Default::default()).unwrap().items.is_empty());
    fs::write(&file, b"{\"type\":\"session_meta\",\"payload\":{\"id\":\"proven\"}}\n").unwrap();
    backup();
    let id = a.list_sessions(&Default::default()).unwrap().items.remove(0).id;
    let old = a.reader_header(&id).unwrap();
    let revision = a.reader_sources(&old, None, 1).unwrap()[0].revision;
    fs::write(&file, unknown).unwrap();
    let run = backup();
    assert_eq!(run.status, "complete");
    let now = a.reader_header(&id).unwrap();
    assert_eq!(a.reader_sources(&now, None, 1).unwrap()[0].revision, revision);
    assert!(!now.complete);
    assert_ne!(a.latest_revision(&now.current_source).unwrap().unwrap().id, revision);
}

#[test]
fn every_unrecognized_object_counts_after_the_gap_batch_and_after_reopen() {
    let (_tmp, a, source) = setup(Harness::Codex);
    let root = a.root().to_owned();
    let file = source.root.join("sessions/rollout-example.jsonl");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let header = b"{\"type\":\"session_meta\",\"payload\":{\"id\":\"many\"}}\n";
    let reply=b"{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"after\"}]}}\n";
    fs::write(&file, [header.as_slice(), reply.as_slice()].concat()).unwrap();
    let backup = || a.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
    backup();
    let id = a.list_sessions(&Default::default()).unwrap().items.remove(0).id;
    assert_eq!(a.chat_header(&id).unwrap()["unparsedRecords"], 0);
    let unknown =
        b"{\"type\":\"response_item\",\"payload\":{\"type\":\"web_fetch_call\"}}\n".repeat(321);
    let bytes = [header.as_slice(), reply, &unknown, reply].concat();
    fs::write(&file, &bytes).unwrap();
    let run = backup();
    assert_eq!(run.status, "complete");
    assert!(
        run.issues
            .iter()
            .any(|d| d.code == "record-unrecognized" && d.detail.as_deref() == Some("321"))
    );
    drop(a);
    let a = Archive::open(&root, b"").unwrap();
    let header = a.chat_header(&id).unwrap();
    assert_eq!(header["unparsedRecords"], 321);
    assert_eq!(header["physicalRecords"], 324);
    let src = a.list_sources(&Default::default()).unwrap().items.remove(0);
    let mut exported = Vec::new();
    a.write_raw(src.latest_revision_id.unwrap(), &mut exported).unwrap();
    assert_eq!(exported, bytes);
}

#[test]
fn damaged_native_frame_and_callback_failure_have_different_results() {
    let (_tmp, a, source) = setup(Harness::Codex);
    let file = source.root.join("sessions/rollout-example.jsonl.zst");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let prefix = b"{\"type\":\"session_meta\",\"payload\":{\"id\":\"partial\"}}\n";
    let mut raw = zstd::stream::encode_all(prefix.as_slice(), 1).unwrap();
    raw.extend(b"not another native frame");
    fs::write(&file, &raw).unwrap();
    let run = a.backup(&[source], &Default::default()).unwrap();
    assert_eq!(run.status, "complete");
    let id = a.list_sessions(&Default::default()).unwrap().items.remove(0).id;
    let head = a.reader_header(&id).unwrap();
    assert_eq!(head.coverage_reason.as_deref(), Some("unknown_suffix"));
    let rev = a.reader_sources(&head, None, 1).unwrap()[0].revision;
    let summary = a
        .scan_interpreted_revision(rev, &Default::default(), &Default::default(), &mut |_| Ok(()))
        .unwrap();
    assert_eq!(summary.unread_records, 0);
    let suffix = summary.unknown_suffix.unwrap();
    assert_eq!(
        (suffix.decoded_offset, suffix.next_ordinal, suffix.resource_limited),
        (prefix.len() as u64, 1, false)
    );
    let error = a
        .scan_interpreted_revision(rev, &Default::default(), &Default::default(), &mut |_| {
            Err(agent_history::Error::Integrity("consumer failed".into()))
        })
        .unwrap_err();
    assert_eq!(error.code(), "integrity_error");
}

#[test]
fn only_a_wholly_unread_identityless_file_moves_out_of_unclassified() {
    use vault_store::{Config, Db, Store};
    let (_tmp, archive, source) = setup(Harness::Codex);
    let folder = source.root.join("sessions");
    fs::create_dir_all(&folder).unwrap();
    let unknown = b"{\"kind\":\"thread.opened\",\"body\":{\"schema\":\"fixture/2\"}}\n";
    fs::write(folder.join("rollout-new.jsonl"), unknown).unwrap();
    // Both files lack identity. The first has a recognized record, the second a known blank.
    for (name, prefix) in [
        ("recognized", b"{\"type\":\"turn_context\",\"payload\":{}}\n".as_slice()),
        ("blank", b"\n"),
    ] {
        fs::write(folder.join(format!("rollout-{name}.jsonl")), [prefix, unknown].concat())
            .unwrap();
    }
    let root = archive.root().to_owned();
    let backup = || archive.backup(std::slice::from_ref(&source), &Default::default()).unwrap();
    let first = backup();
    let src = archive
        .list_sources(&Default::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| s.relative_path == "sessions/rollout-new.jsonl")
        .unwrap();
    // Reopen a report from a parser that stored the unread count but did
    // not record how many physical rows it examined.
    let revision = src.latest_revision_id.unwrap();
    let version = Store::inspect_existing(&Config::new(&root), Db::AgentHistoryEvidence, |s| {
        s.query_one(
            "SELECT parser_version FROM ah_parse_reports WHERE revision_id=?1",
            [revision],
            |r| Ok(r.get::<String>(0)?),
        )
    })
    .unwrap();
    let mut old = archive.load_versioned_parse_report(revision, &version).unwrap().unwrap();
    old.physical_records = None;
    archive.save_versioned_parse_report(revision, &version, &old).unwrap();
    let upgraded = backup();
    assert_eq!(
        archive.load_versioned_parse_report(revision, &version).unwrap().unwrap().physical_records,
        Some(1)
    );
    let second = backup();
    for report in [&first, &upgraded, &second] {
        assert_eq!(report.status, "complete");
        let notes =
            report.issues.iter().filter(|n| n.code == "unsupported-format").collect::<Vec<_>>();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].path.as_deref(), Some("sessions/rollout-new.jsonl"));
        assert!(notes[0].detail.is_none());
    }
    assert!(archive.list_sessions(&Default::default()).unwrap().items.is_empty());
    let mut raw = Vec::new();
    archive.write_raw(src.latest_revision_id.unwrap(), &mut raw).unwrap();
    assert_eq!(raw, unknown);
    drop(archive);
    for (run, fresh) in [(first.run_id, 1), (upgraded.run_id, 0), (second.run_id, 0)] {
        Store::inspect_existing(&Config::new(&root), Db::AgentHistoryEvidence, |s| {
            let count = |metric: &str| {
                s.query_one(
                    "SELECT coalesce(sum(quantity),0) FROM ah_run_totals
                 WHERE run_id=?1 AND metric=?2",
                    vault_store::params![run, metric],
                    |r| Ok(r.get::<i64>(0)?),
                )
            };
            assert_eq!(count("unclassified")?, 2);
            assert_eq!(count("unknownFormat")?, 1);
            let note = s.query_one(
                "SELECT seen,fresh FROM ah_run_note_counts
                 WHERE run_id=?1 AND code='unsupported-format'",
                [run],
                |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
            )?;
            assert_eq!(note, (1, fresh));
            Ok(())
        })
        .unwrap();
    }
}
