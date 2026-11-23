INSERT INTO incoming.ah_revision_chunks(revision_id, ordinal, chunk_hash, byte_len, byte_offset)
SELECT c.revision_id, c.ordinal, c.chunk_hash, c.byte_len, c.byte_offset
FROM main.ah_revision_chunks c JOIN incoming.copy_revisions w ON w.id=c.revision_id;
INSERT INTO incoming.ah_parse_reports(revision_id, parser_version, report_json)
SELECT p.revision_id, p.parser_version, p.report_json
FROM main.ah_parse_reports p JOIN incoming.copy_revisions w ON w.id=p.revision_id;
INSERT INTO incoming.ah_reference_bindings(id, parent_revision, reference_key, target_revision, observed_at)
SELECT b.id, b.parent_revision, b.reference_key, b.target_revision, b.observed_at
FROM main.ah_reference_bindings b JOIN incoming.copy_revisions w ON w.id=b.parent_revision;
INSERT INTO incoming.ah_reference_observations(id, parent_revision, reference_key, reason, observed_at)
SELECT o.id, o.parent_revision, o.reference_key, o.reason, o.observed_at
FROM main.ah_reference_observations o JOIN incoming.copy_revisions w ON w.id=o.parent_revision;

INSERT INTO incoming.ah_source_conversations(source_id, conversation_id, is_child, revision_id)
SELECT c.source_id, c.conversation_id, c.is_child, c.revision_id
FROM main.ah_source_conversations c
JOIN main.ah_import_conversations i ON i.conversation_id=c.conversation_id WHERE i.import_id=?1 AND i.eligible=1;
CREATE TABLE incoming.copy_mark_ids(id TEXT PRIMARY KEY);
INSERT INTO incoming.copy_mark_ids(id)
WITH RECURSIVE ancestors(id) AS (
    SELECT conversation_id FROM main.ah_import_conversations WHERE import_id=?1 AND eligible=1
    UNION
    SELECT c.from_id FROM main.ah_identity_copies c JOIN ancestors a ON c.to_id=a.id
) SELECT id FROM ancestors;
INSERT INTO incoming.ah_user_state(conversation_id,starred,put_away,trashed_at,title)
SELECT u.conversation_id,u.starred,u.put_away,u.trashed_at,u.title FROM main.ah_user_state u
JOIN incoming.copy_mark_ids a ON a.id=u.conversation_id;
INSERT INTO incoming.ah_identity_copies(from_id,to_id)
SELECT c.from_id,c.to_id FROM main.ah_identity_copies c JOIN incoming.copy_mark_ids a ON a.id=c.to_id;
INSERT INTO incoming.ah_imported_mark_fields(conversation_id,import_id,fields)
SELECT f.conversation_id,f.import_id,f.fields FROM main.ah_imported_mark_fields f JOIN incoming.copy_mark_ids a ON a.id=f.conversation_id;
DROP TABLE incoming.copy_mark_ids;
INSERT INTO incoming.ah_conversation_digests(conversation_id, digest)
SELECT d.conversation_id, d.digest
FROM main.ah_conversation_digests d
JOIN main.ah_import_conversations i ON i.conversation_id=d.conversation_id WHERE i.import_id=?1 AND i.eligible=1;

DROP TABLE incoming.copy_chunks;
DROP TABLE incoming.copy_revisions;
