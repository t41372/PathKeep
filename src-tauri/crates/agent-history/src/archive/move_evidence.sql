INSERT OR IGNORE INTO main.ah_sources(id, harness, root, relative_path, kind, retention, last_seen_at, missing_since, latest_revision_id,
    observed_at,audit_retired,awaiting_local_sighting)
SELECT m.new,s.harness,s.root,s.relative_path,s.kind,s.retention,
CASE WHEN s.awaiting_local_sighting=0 AND s.missing_since IS NULL THEN max(s.last_seen_at,coalesce(t.listed_at,s.last_seen_at)) ELSE s.last_seen_at END,s.missing_since,r.new,s.observed_at,s.audit_retired,1
FROM incoming.ah_sources s LEFT JOIN incoming.ah_root_state t ON t.harness=s.harness AND t.root=s.root JOIN move_source m ON m.old=s.id LEFT JOIN move_revision r ON r.old=s.latest_revision_id;

INSERT OR IGNORE INTO main.ah_revisions(id, source_id, digest, byte_len, captured_at, state, capture_format, codec, bytes_retained,
    manifest_revision_id, next_ordinal, staged_byte_len, state_format)
SELECT m.new,src.new,r.digest,r.byte_len,r.captured_at,r.state,r.capture_format,r.codec,
       r.bytes_retained,body.new,r.next_ordinal,r.staged_byte_len,r.state_format
FROM incoming.ah_revisions r JOIN move_revision m ON m.old=r.id
JOIN move_source src ON src.old=r.source_id LEFT JOIN move_revision body ON body.old=r.manifest_revision_id;

UPDATE main.ah_sources AS h
SET latest_revision_id=v.new, observed_at=i.observed_at, missing_since=i.missing_since,last_seen_at=CASE WHEN i.awaiting_local_sighting=0 AND i.missing_since IS NULL THEN max(i.last_seen_at,coalesce(t.listed_at,i.last_seen_at)) ELSE i.last_seen_at END,audit_retired=i.audit_retired,awaiting_local_sighting=1
FROM incoming.ah_sources i LEFT JOIN incoming.ah_root_state t ON t.harness=i.harness AND t.root=i.root JOIN move_source m ON m.old=i.id JOIN move_revision v ON v.old=i.latest_revision_id
WHERE h.id=m.new AND i.observed_at>=h.observed_at;

INSERT OR IGNORE INTO main.ah_revision_chunks(revision_id, ordinal, chunk_hash, byte_len, byte_offset)
SELECT m.new,c.ordinal,c.chunk_hash,c.byte_len,c.byte_offset
FROM incoming.ah_revision_chunks c JOIN move_revision m ON m.old=c.revision_id;

INSERT OR IGNORE INTO main.ah_parse_reports(revision_id, parser_version, report_json)
SELECT m.new,r.parser_version,r.report_json FROM incoming.ah_parse_reports r JOIN move_revision m ON m.old=r.revision_id;

INSERT INTO main.ah_reference_bindings(parent_revision,reference_key,target_revision,observed_at)
SELECT p.new,b.reference_key,t.new,b.observed_at FROM incoming.ah_reference_bindings b
JOIN move_revision p ON p.old=b.parent_revision JOIN move_revision t ON t.old=b.target_revision
WHERE NOT EXISTS(SELECT 1 FROM main.ah_reference_bindings h
 WHERE h.parent_revision=p.new AND h.reference_key=b.reference_key AND h.target_revision=t.new AND h.observed_at=b.observed_at);

INSERT INTO main.ah_reference_observations(parent_revision,reference_key,reason,observed_at)
SELECT p.new,o.reference_key,o.reason,o.observed_at FROM incoming.ah_reference_observations o
JOIN move_revision p ON p.old=o.parent_revision WHERE NOT EXISTS(SELECT 1 FROM main.ah_reference_observations h
 WHERE h.parent_revision=p.new AND h.reference_key=o.reference_key AND h.observed_at=o.observed_at);

INSERT OR IGNORE INTO main.ah_identity_copies(from_id,to_id)
SELECT from_id,to_id FROM incoming.ah_identity_copies;
INSERT OR IGNORE INTO main.ah_user_state(conversation_id, starred, put_away, trashed_at, title)
SELECT i.conversation_id, i.starred, i.put_away, i.trashed_at, i.title
FROM incoming.ah_user_state i WHERE NOT EXISTS
(SELECT 1 FROM main.ah_source_conversations h WHERE h.conversation_id=i.conversation_id);
INSERT OR IGNORE INTO main.ah_conversation_digests(conversation_id, digest)
SELECT conversation_id, digest
FROM incoming.ah_conversation_digests;
INSERT OR REPLACE INTO main.ah_source_conversations(source_id, conversation_id, is_child, revision_id)
SELECT m.new,c.conversation_id,c.is_child,r.new FROM incoming.ah_source_conversations c
JOIN move_source m ON m.old=c.source_id JOIN move_revision r ON r.old=c.revision_id
JOIN incoming.ah_sources src ON src.id=c.source_id JOIN main.ah_sources h ON h.id=m.new
WHERE src.observed_at>=h.observed_at;

INSERT OR IGNORE INTO main.ah_backup_runs(id, status, started_at, finished_at, report_json, public_id)
SELECT m.new,r.status,r.started_at,r.finished_at,r.report_json,r.public_id
FROM incoming.ah_backup_runs r JOIN move_run m ON m.old=r.id;
INSERT OR IGNORE INTO main.ah_capture_selections(id, descriptor_json, enable_hash, first_task_id)
SELECT id, descriptor_json, enable_hash, first_task_id
FROM incoming.ah_capture_selections;
INSERT OR IGNORE INTO main.ah_desktop_backups(run_id, task_id, request_id, request_hash, selection_id, scope_json, trigger, retry_of, stop_reason,
    acknowledged)
SELECT m.new,d.task_id,d.request_id,d.request_hash,d.selection_id,
 d.scope_json,d.trigger,d.retry_of,d.stop_reason,d.acknowledged
FROM incoming.ah_desktop_backups d JOIN move_run m ON m.old=d.run_id;
INSERT OR IGNORE INTO main.ah_backup_deliveries(request_id, request_hash, task_id, decision)
SELECT request_id, request_hash, task_id, decision
FROM incoming.ah_backup_deliveries;
INSERT OR IGNORE INTO main.ah_run_totals(run_id, harness, root, metric, quantity)
SELECT m.new,t.harness,t.root,t.metric,t.quantity FROM incoming.ah_run_totals t JOIN move_run m ON m.old=t.run_id;
INSERT OR IGNORE INTO main.ah_run_roots(run_id, root_id, tool, state)
SELECT m.new,t.root_id,t.tool,t.state FROM incoming.ah_run_roots t JOIN move_run m ON m.old=t.run_id;
INSERT OR IGNORE INTO main.ah_run_file_problems(run_id, source_id, metric)
SELECT r.new,coalesce(s.new,t.source_id),t.metric
FROM incoming.ah_run_file_problems t JOIN move_run r ON r.old=t.run_id LEFT JOIN move_source s ON s.old=t.source_id;
INSERT OR IGNORE INTO main.ah_run_files(run_id, source_id, revision_id, bytes, outcome, classified)
SELECT r.new,coalesce(s.new,t.source_id),v.new,t.bytes,t.outcome,t.classified
FROM incoming.ah_run_files t JOIN move_run r ON r.old=t.run_id LEFT JOIN move_source s ON s.old=t.source_id LEFT JOIN move_revision v ON v.old=t.revision_id;
INSERT OR IGNORE INTO main.ah_run_conversations(run_id, conversation_id, source_id, outcome)
SELECT r.new,t.conversation_id,s.new,t.outcome FROM incoming.ah_run_conversations t
JOIN move_run r ON r.old=t.run_id JOIN move_source s ON s.old=t.source_id;
INSERT OR IGNORE INTO main.ah_source_observations(run_id, source_id, seen, observed_at)
SELECT r.new,s.new,t.seen,t.observed_at FROM incoming.ah_source_observations t
JOIN move_run r ON r.old=t.run_id JOIN move_source s ON s.old=t.source_id;
INSERT OR IGNORE INTO main.ah_root_state(harness, root, state, run_id)
SELECT t.harness,t.root,t.state,r.new FROM incoming.ah_root_state t JOIN move_run r ON r.old=t.run_id;
INSERT INTO main.ah_capture_notes(id, root_id, tool, subject, code, qualifier, first_run, first_notice_run)
SELECT n.new,t.root_id,t.tool,t.subject,t.code,t.qualifier,r.new,f.new FROM incoming.ah_capture_notes t
JOIN move_note n ON n.old=t.id JOIN move_run r ON r.old=t.first_run
LEFT JOIN move_run f ON f.old=t.first_notice_run WHERE true
ON CONFLICT(id) DO UPDATE SET first_notice_run=excluded.first_notice_run
WHERE first_notice_run IS NULL AND excluded.first_notice_run IS NOT NULL;
INSERT OR IGNORE INTO main.ah_run_notes(run_id, note_id, path, ordinal, detail)
SELECT r.new,n.new,t.path,t.ordinal,t.detail FROM incoming.ah_run_notes t JOIN move_run r ON r.old=t.run_id JOIN move_note n ON n.old=t.note_id;
INSERT OR IGNORE INTO main.ah_run_note_counts(run_id, root_id, tool, code, version, seen, fresh)
SELECT r.new,t.root_id,t.tool,t.code,t.version,t.seen,t.fresh
FROM incoming.ah_run_note_counts t JOIN move_run r ON r.old=t.run_id;
INSERT OR IGNORE INTO main.ah_format_notices(tool, version, run_id, dismissed)
SELECT t.tool,t.version,r.new,t.dismissed FROM incoming.ah_format_notices t JOIN move_run r ON r.old=t.run_id;
INSERT OR IGNORE INTO main.ah_unversioned_format_notices(run_id,tool,dismissed)
SELECT r.new,t.tool,t.dismissed FROM incoming.ah_unversioned_format_notices t JOIN move_run r ON r.old=t.run_id;
INSERT INTO main.ah_folder_observations(path,exists_on_disk,observed_at,git_json)
SELECT t.path,t.exists_on_disk,t.observed_at,t.git_json FROM incoming.ah_folder_observations t
WHERE NOT EXISTS(SELECT 1 FROM main.ah_folder_observations h WHERE h.path=t.path AND h.observed_at=t.observed_at);

DROP TABLE move_note;
DROP TABLE move_run;
DROP TABLE move_revision;
DROP TABLE move_source;
