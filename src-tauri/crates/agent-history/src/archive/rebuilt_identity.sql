-- The incoming evidence belongs to the private parser workspace. Publish only
-- its reconciled facts in the verified canonical stage. Keep raw heads, grants,
-- parse reports and historical backup receipts from the original evidence.
DELETE FROM main.ah_source_conversations AS c WHERE NOT EXISTS (
    SELECT 1 FROM incoming.ah_source_conversations i WHERE i.source_id=c.source_id);
INSERT INTO main.ah_source_conversations(source_id,conversation_id,is_child,revision_id)
SELECT source_id,conversation_id,is_child,revision_id FROM incoming.ah_source_conversations WHERE true
ON CONFLICT(source_id) DO UPDATE SET conversation_id=excluded.conversation_id,
    is_child=excluded.is_child,revision_id=excluded.revision_id
WHERE conversation_id<>excluded.conversation_id OR is_child<>excluded.is_child OR revision_id<>excluded.revision_id;
INSERT OR IGNORE INTO main.ah_conversation_digests(conversation_id,digest)
SELECT conversation_id,digest FROM incoming.ah_conversation_digests;
DELETE FROM main.ah_import_conversations AS c WHERE NOT EXISTS (
    SELECT 1 FROM incoming.ah_import_conversations i WHERE i.import_id=c.import_id AND i.conversation_id=c.conversation_id);
INSERT INTO main.ah_import_conversations(import_id,conversation_id,eligible)
SELECT import_id,conversation_id,eligible FROM incoming.ah_import_conversations WHERE true
ON CONFLICT(import_id,conversation_id) DO UPDATE SET eligible=excluded.eligible WHERE eligible<>excluded.eligible;
INSERT OR IGNORE INTO main.ah_user_state(conversation_id,starred,put_away,trashed_at,title)
SELECT u.conversation_id,u.starred,u.put_away,u.trashed_at,u.title FROM incoming.ah_user_state u
JOIN incoming.ah_identity_copies c ON c.to_id=u.conversation_id;
INSERT OR IGNORE INTO main.ah_identity_copies(from_id,to_id)
SELECT from_id,to_id FROM incoming.ah_identity_copies;
INSERT OR IGNORE INTO main.ah_imported_mark_fields(conversation_id,import_id,fields)
SELECT conversation_id,import_id,fields FROM incoming.ah_imported_mark_fields;
UPDATE main.ah_state_generation SET generation=(SELECT generation FROM incoming.ah_state_generation WHERE id=1)
WHERE id=1;
