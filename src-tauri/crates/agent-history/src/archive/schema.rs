//! Responsibilities: define the unreleased evidence and rebuildable projection schemas.
//! Not responsible for: parsing sources, data publication or choosing archive paths.
use vault_store::{Db, Migration, MigrationRegistry};

pub(super) fn migrations() -> MigrationRegistry {
    let mut registry = MigrationRegistry::default();
    for db in [Db::AgentHistoryEvidence, Db::AgentHistoryReadModel] {
        registry.register(db, schema_steps(db));
    }
    registry
}

/// The migrations of one of this crate's two stores, for an owner that composes them with its
/// own: PathKeep's archive opens these stores in the same `Store` as the browsing ones.
///
/// # Panics
/// For a role this crate does not own; asking for one is a bug in the caller's composition.
pub fn schema_steps(db: Db) -> Vec<Migration> {
    match db {
        Db::AgentHistoryEvidence => {
            let mut steps = current_steps(
                &[EVIDENCE, crate::projects::schema::EVIDENCE, crate::insights::EVIDENCE].concat(),
                67,
                // Project choices and Insights preferences.
                &[(64, " ON CONFLICT(singleton) DO NOTHING"), (66, " ON CONFLICT(id) DO NOTHING")],
                super::move_import::SCHEMA,
            );
            steps.push(Migration::rust(73, |tx| {
                tx.execute("ALTER TABLE ah_revisions ADD COLUMN state_format TEXT", ())?;
                tx.execute(
                    "CREATE INDEX ah_retained_state_format ON ah_revisions(source_id,state_format)
                     WHERE state_format IS NOT NULL AND bytes_retained=1 AND state='complete'",
                    (),
                )?;
                Ok(())
            }));
            steps.push(Migration::rust(74, |tx| {
                tx.execute(
                    "CREATE TABLE ah_unversioned_format_notices(
                        run_id INTEGER NOT NULL REFERENCES ah_backup_runs(id), tool TEXT NOT NULL,
                        dismissed INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(run_id,tool))",
                    (),
                )?;
                tx.execute(
                    "CREATE INDEX ah_unversioned_pending ON ah_unversioned_format_notices(run_id)
                     WHERE dismissed=0",
                    (),
                )?;
                tx.execute(
                    "ALTER TABLE ah_capture_notes ADD COLUMN first_notice_run INTEGER REFERENCES ah_backup_runs(id)",
                    (),
                )?;
                tx.execute("DROP VIEW ah_pending_backup_attention", ())?;
                tx.execute(
                    &format!(
                        "{PENDING_BACKUP_ATTENTION}
                        UNION SELECT run_id FROM ah_unversioned_format_notices WHERE dismissed=0"
                    ),
                    (),
                )?;
                Ok(())
            }));
            steps.push(Migration::rust(75, |tx| {
                tx.execute("CREATE TABLE ah_identity_copies(from_id TEXT NOT NULL,to_id TEXT NOT NULL,
                    PRIMARY KEY(from_id,to_id))",())?;
                tx.execute("CREATE INDEX ah_identity_copies_to ON ah_identity_copies(to_id,from_id)",())?;
                tx.execute("CREATE TABLE ah_identity_changes(src TEXT PRIMARY KEY,old_id TEXT,new_id TEXT,
                    revision INTEGER NOT NULL,child INTEGER NOT NULL,changed INTEGER NOT NULL,
                    continuation INTEGER NOT NULL,known INTEGER NOT NULL DEFAULT 0,renamed INTEGER NOT NULL DEFAULT 0)",())?;
                tx.execute("CREATE INDEX ah_identity_old ON ah_identity_changes(old_id,src)",())?;
                tx.execute("CREATE INDEX ah_identity_new ON ah_identity_changes(new_id,old_id)",())?;
                // Latest-only retention keeps a state revision an attachment still points at.
                tx.execute("CREATE INDEX ah_reference_bindings_target ON ah_reference_bindings(target_revision)",())?;
                Ok(())
            }));
            steps.push(Migration::rust(76, |tx| {
                tx.execute("CREATE TABLE ah_file_facts(
                    source_id TEXT PRIMARY KEY REFERENCES ah_sources(id) ON DELETE CASCADE,
                    revision_id INTEGER NOT NULL, facts TEXT NOT NULL)", ())?;
                tx.execute("ALTER TABLE ah_root_state ADD COLUMN listed_at INTEGER", ())?;
                tx.execute("ALTER TABLE ah_sources ADD COLUMN audit_retired INTEGER", ())?;
                // An existing root clock predates sources just merged from another computer.
                tx.execute("ALTER TABLE ah_sources ADD COLUMN awaiting_local_sighting INTEGER NOT NULL DEFAULT 0", ())?;
                tx.execute("CREATE VIEW ah_observed_sources AS SELECT
                    s.rowid AS source_rowid,s.id,s.harness,s.root,s.relative_path,s.kind,s.retention,
                    CASE WHEN s.awaiting_local_sighting=0 AND s.missing_since IS NULL AND s.last_seen_at IS NOT NULL
                         THEN max(s.last_seen_at,coalesce(t.listed_at,s.last_seen_at))
                         ELSE s.last_seen_at END AS last_seen_at,
                    s.missing_since,s.latest_revision_id,s.observed_at,s.audit_retired
                    FROM ah_sources s LEFT JOIN ah_root_state t ON t.harness=s.harness AND t.root=s.root", ())?;
                Ok(())
            }));
            steps
        }
        Db::AgentHistoryReadModel => vec![reader_baseline(READER_BASELINE)],
        other => panic!("agent history does not own the {other:?} store"),
    }
}

/// Fresh-only initializer for one development reader generation.
pub(super) fn reader_baseline(version: i64) -> Migration {
    Migration::rust(version, move |tx| {
        // The migration runner creates its ledger first. Refuse a missing
        // ledger on an existing application database just as a legacy one.
        if tx.schema_version()? != 0
            || tx.query_one(
                "SELECT count(*) FROM sqlite_schema WHERE name<>?1 AND sql IS NOT NULL",
                ["__pk_migrations"],
                |r| Ok(r.get::<i64>(0)?),
            )? != 0
        {
            return Err(vault_store::Error::Operation("reader-replacement-required".into()));
        }
        for sql in reader_statements() {
            tx.execute(sql, ())?;
        }
        if version >= 1002 {
            tx.execute(
                "ALTER TABLE ah_reader_version ADD COLUMN span_count INTEGER NOT NULL DEFAULT 0",
                (),
            )?;
        }
        if version>=1003 {
            tx.execute("ALTER TABLE ah_reader_version ADD COLUMN fact_count INTEGER NOT NULL DEFAULT 0",())?;
            tx.execute("ALTER TABLE ah_reader_version ADD COLUMN checkpoint_count INTEGER NOT NULL DEFAULT 0",())?;
            tx.execute("ALTER TABLE ah_chat_call ADD COLUMN description TEXT",())?;
            tx.execute("ALTER TABLE ah_chat_call ADD COLUMN agent_type TEXT",())?;
        }
        if version >= 1006 {
            // Insights' overview reads every summary in a range. With the events in the same
            // row, a row outgrew a database page and the summary lived on overflow pages, so the
            // overview read the whole table (73 MB at the everyday tier) to get 13 MB of it.
            tx.execute("ALTER TABLE ah_insight_page DROP COLUMN detail", ())?;
            tx.execute(crate::insights::DETAIL_TABLE, ())?;
            // Every open asks whether any published page came from an older renderer; on the
            // state index alone that reads one row per published source.
            tx.execute(
                "CREATE INDEX ah_reader_renderer ON ah_reader_version(state,renderer)",
                (),
            )?;
        }
        if version >= 1007 {
            // A grown conversation wrote every per-record row again under a new publication
            // and deleted the old ones: a day of use (30 kB appended) wrote 590 MB here.
            for sql in crate::read_model::publication::versioned::schema() {
                tx.execute(&sql, ())?;
            }
        }
        tx.execute(INSTANCE_TABLE, ())?;
        tx.execute(TRANSITIONS, ())?;
        tx.execute(
            "INSERT INTO ah_reader_instance(id,instance) VALUES(1,lower(hex(randomblob(32))))",
            (),
        )?;
        Ok(())
    })
    .with_preflight(move |s, authorized| {
        super::reader_probe::require_admitted(s, authorized, version)
    })
}

pub const READER_BASELINE: i64 = 1007;
pub(super) const INSTANCE_TABLE: &str = "CREATE TABLE ah_reader_instance(id INTEGER PRIMARY KEY CHECK(id=1),instance TEXT NOT NULL,input_evidence_version INTEGER,
    recover_attempts INTEGER NOT NULL DEFAULT 0 CHECK(recover_attempts IN (0,1)))";
// Retain the registered R1000 catalog. Older development writers used these
// anchors; new readers leave them empty and reconcile directly in E.
pub(super) const TRANSITIONS:&str="CREATE TABLE ah_reader_transition(
    src TEXT PRIMARY KEY,old_id TEXT,old_rev INTEGER,new_id TEXT,new_rev INTEGER,child INTEGER NOT NULL,digest TEXT NOT NULL)";

pub(super) fn reader_statements() -> Vec<&'static str> {
    [
        PROJECTION,
        crate::read_model::publication::schema::TABLES,
        &[vault_store::PAIR_SCHEMA],
        crate::chats::schema::TABLES,
        crate::projects::schema::MODEL,
        crate::insights::MODEL,
    ]
    .concat()
}

/// Historical initializer used to reproduce released development fixtures and
/// exercise the pre-baseline migration corrections. Never register it for live R.
pub fn legacy_reader_steps() -> Vec<Migration> {
    // Preserve historical ledger numbers in refusal and repair fixtures.
    // Versions 20 and 21 created the retired content projection and its index.
    let mut legacy = reader_statements();
    legacy.splice(19..19, ["", ""]);
    current_steps(
            &legacy,
            189,
            &[
                (154, " ON CONFLICT(id) DO NOTHING"),  // chat publication clock
                (166, " ON CONFLICT(id) DO NOTHING"),  // initial search work list
                (167, " ON CONFLICT(key) DO NOTHING"), // search epoch
                (175, " ON CONFLICT(key) DO NOTHING"), // project epoch
                // A SELECT with FROM needs WHERE before SQLite can disambiguate ON.
                (177, " WHERE true ON CONFLICT(path) DO NOTHING"), // initial project work list
            ],
            &[
                // Re-read subagents published before the reader linked a child to its parent.
                "INSERT OR IGNORE INTO ah_reader_dirty
                 SELECT conversation,lower(hex(randomblob(16))) FROM ah_reader_head WHERE parent IS NOT NULL",
                // Re-read Claude Code subagents whose type only their launching call names.
                "INSERT OR IGNORE INTO ah_reader_dirty
                 SELECT id,lower(hex(randomblob(16))) FROM ah_chat_summary
                 WHERE live=1 AND root=0 AND harness='claude-code'
                   AND json_extract(detail,'$.launchCallId') IS NOT NULL
                   AND nullif(trim(json_extract(detail,'$.agentType')),'') IS NULL",
            ],
        )
}

/// Keep the original ledgers, including the pair-seal version. Some sealed copies have a
/// populated default row ahead of their ledger and lack the seal table itself. Never issue a
/// ticket on their behalf. An empty seal table lets the owner rebuild from verified evidence.
/// `later` holds the migrations added after this correction, numbered from `version + 1`.
fn current_steps(
    statements: &[&str],
    version: i64,
    pending_seeds: &[(usize, &str)],
    later: &[&str],
) -> Vec<Migration> {
    // Append future migrations after this correction. Moving it would reuse a stored version.
    assert_eq!(statements.len() as i64 + 1, version);
    let mut migrations = steps(statements);
    let mut correction = Migration::rust(version, |tx| {
        let exists = tx.query_one(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='ah_pair_seal')",
            (),
            |r| Ok(r.get::<i64>(0)? != 0),
        )?;
        if !exists {
            tx.execute(vault_store::PAIR_SCHEMA, ())?;
        }
        Ok(())
    });
    // The screen migrations seed singleton preferences, epochs, or keyed work lists.
    // Ignore only the named key conflict. A bad value or a different constraint still fails.
    for &(seed_version, conflict_clause) in pending_seeds {
        let original = statements[seed_version - 1];
        assert!(original.starts_with("INSERT INTO "));
        correction = correction
            .with_pending_seed(seed_version as i64, format!("{original}{conflict_clause}"));
    }
    migrations.push(correction);
    migrations.extend(
        later
            .iter()
            .enumerate()
            .map(|(index, sql)| Migration::sql(version + 1 + index as i64, *sql)),
    );
    migrations
}

fn steps(statements: &[&str]) -> Vec<Migration> {
    statements
        .iter()
        .enumerate()
        .map(|(index, sql)| {
            let version = index as i64 + 1;
            if sql.is_empty() {
                Migration::rust(version, |_| Ok(()))
            } else {
                Migration::sql(version, *sql)
            }
        })
        .collect()
}

const PENDING_BACKUP_ATTENTION: &str = "CREATE VIEW ah_pending_backup_attention AS
        SELECT d.run_id FROM ah_desktop_backups d JOIN ah_backup_runs r ON r.id=d.run_id
        WHERE r.status IN ('failed','partial') AND d.acknowledged=0
        UNION SELECT run_id FROM ah_format_notices WHERE dismissed=0";

const EVIDENCE: &[&str] = &[
    "CREATE TABLE ah_sources (
        id TEXT PRIMARY KEY,
        harness TEXT NOT NULL,
        root TEXT NOT NULL,
        relative_path TEXT NOT NULL,
        kind TEXT NOT NULL,
        retention TEXT NOT NULL,
        last_seen_at INTEGER,
        missing_since INTEGER,
        latest_revision_id INTEGER,
        observed_at INTEGER NOT NULL
    )",
    "CREATE TABLE ah_revisions (
        id INTEGER PRIMARY KEY,
        source_id TEXT NOT NULL REFERENCES ah_sources(id),
        digest TEXT NOT NULL DEFAULT '',
        byte_len INTEGER NOT NULL DEFAULT 0,
        captured_at INTEGER NOT NULL,
        state TEXT NOT NULL,
        capture_format TEXT NOT NULL DEFAULT 'native',
        codec TEXT NOT NULL,
        bytes_retained INTEGER NOT NULL DEFAULT 1,
        manifest_revision_id INTEGER,
        next_ordinal INTEGER NOT NULL DEFAULT 0,
        staged_byte_len INTEGER NOT NULL DEFAULT 0
    )",
    "CREATE INDEX ah_revisions_source_state ON ah_revisions(source_id, state, id)",
    "CREATE INDEX ah_revisions_digest ON ah_revisions(source_id, digest, state)",
    "CREATE INDEX ah_revisions_state ON ah_revisions(state, id)",
    "CREATE INDEX ah_sources_location ON ah_sources(harness, root, relative_path)",
    "CREATE INDEX ah_sources_head ON ah_sources(latest_revision_id)",
    "CREATE TABLE ah_chunks (
        hash TEXT PRIMARY KEY,
        data BLOB NOT NULL,
        codec TEXT NOT NULL
    )",
    "CREATE TABLE ah_chunk_garbage (
        hash TEXT PRIMARY KEY
    )",
    "CREATE TABLE ah_revision_chunks (
        revision_id INTEGER NOT NULL REFERENCES ah_revisions(id),
        ordinal INTEGER NOT NULL,
        chunk_hash TEXT NOT NULL REFERENCES ah_chunks(hash),
        byte_len INTEGER NOT NULL,
        byte_offset INTEGER NOT NULL,
        PRIMARY KEY(revision_id, ordinal)
    )",
    "CREATE UNIQUE INDEX ah_revision_chunks_offset ON ah_revision_chunks(revision_id,
        byte_offset)",
    "CREATE INDEX ah_revision_chunks_hash ON ah_revision_chunks(chunk_hash)",
    "CREATE INDEX ah_revisions_manifest ON ah_revisions(manifest_revision_id)",
    USER_STATE,
    "CREATE TABLE ah_user_state_pending (
        conversation_id TEXT PRIMARY KEY,
        generation INTEGER NOT NULL
    )",
    "CREATE TABLE ah_state_generation (
        id INTEGER PRIMARY KEY,
        generation INTEGER NOT NULL
    )",
    "INSERT INTO ah_state_generation VALUES(1, 0)",
    "CREATE TABLE ah_source_observations (
        run_id INTEGER NOT NULL,
        source_id TEXT NOT NULL,
        seen INTEGER NOT NULL,
        observed_at INTEGER NOT NULL,
        PRIMARY KEY(run_id, source_id)
    )",
    "CREATE INDEX ah_source_observations_source ON ah_source_observations(source_id, run_id)",
    "CREATE TABLE ah_folder_observations (
        id INTEGER PRIMARY KEY,
        path TEXT NOT NULL,
        exists_on_disk INTEGER NOT NULL,
        observed_at INTEGER NOT NULL,
        git_json TEXT
    )",
    "CREATE INDEX ah_folder_observations_path ON ah_folder_observations(path, id DESC)",
    "CREATE TABLE ah_parse_reports (
        revision_id INTEGER NOT NULL,
        parser_version TEXT NOT NULL,
        report_json TEXT NOT NULL,
        PRIMARY KEY(revision_id, parser_version)
    )",
    "CREATE TABLE ah_reference_observations (
        id INTEGER PRIMARY KEY,parent_revision INTEGER NOT NULL,reference_key TEXT NOT NULL,
        reason TEXT,observed_at INTEGER NOT NULL
    )",
    "CREATE INDEX ah_reference_observations_lookup
        ON ah_reference_observations(parent_revision,reference_key,id DESC)",
    "CREATE TABLE ah_backup_runs (
        id INTEGER PRIMARY KEY,
        status TEXT NOT NULL,
        started_at INTEGER NOT NULL,
        finished_at INTEGER,
        report_json TEXT
    )",
    "CREATE INDEX ah_backup_runs_status ON ah_backup_runs(status, id)",
    "CREATE TABLE ah_reference_bindings (
        id INTEGER PRIMARY KEY,
        parent_revision INTEGER NOT NULL REFERENCES ah_revisions(id),
        reference_key TEXT NOT NULL,
        target_revision INTEGER NOT NULL REFERENCES ah_revisions(id),
        observed_at INTEGER NOT NULL
    )",
    "CREATE INDEX ah_reference_bindings_lookup ON ah_reference_bindings(parent_revision,
        reference_key, id DESC)",
    "CREATE INDEX ah_sources_harness_id ON ah_sources(harness, id)",
    "CREATE INDEX ah_sources_kind_id ON ah_sources(kind, id)",
    "CREATE INDEX ah_sources_harness_kind_id ON ah_sources(harness, kind, id)",
    "ALTER TABLE ah_backup_runs ADD COLUMN public_id TEXT",
    "UPDATE ah_backup_runs SET public_id=lower(hex(randomblob(16)))",
    "CREATE UNIQUE INDEX ah_backup_runs_public ON ah_backup_runs(public_id)",
    "CREATE TABLE ah_run_totals(run_id INTEGER NOT NULL,harness TEXT NOT NULL,root TEXT NOT NULL,
        metric TEXT NOT NULL,quantity INTEGER NOT NULL,PRIMARY KEY(run_id,harness,root,metric))",
    "CREATE TABLE ah_run_file_problems(run_id INTEGER NOT NULL,source_id TEXT NOT NULL,metric TEXT NOT NULL,
        PRIMARY KEY(run_id,source_id,metric))",
    "CREATE TABLE ah_run_files(run_id INTEGER NOT NULL, source_id TEXT NOT NULL,
        revision_id INTEGER, bytes INTEGER NOT NULL,outcome TEXT NOT NULL,classified INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY(run_id,source_id))",
    "CREATE TABLE ah_conversation_digests(conversation_id TEXT NOT NULL,digest TEXT NOT NULL,PRIMARY KEY(conversation_id,digest))",
    "CREATE TABLE ah_source_conversations(source_id TEXT PRIMARY KEY,conversation_id TEXT NOT NULL,
        is_child INTEGER NOT NULL,revision_id INTEGER NOT NULL)",
    "CREATE INDEX ah_source_conversations_id ON ah_source_conversations(conversation_id)",
    "CREATE TABLE ah_run_conversations(run_id INTEGER NOT NULL,conversation_id TEXT NOT NULL,
        source_id TEXT NOT NULL,outcome TEXT NOT NULL,PRIMARY KEY(run_id,conversation_id))",
    "CREATE TABLE ah_root_state(harness TEXT NOT NULL,root TEXT NOT NULL,state TEXT NOT NULL,run_id INTEGER NOT NULL,
        PRIMARY KEY(harness,root))",
    "CREATE TABLE ah_run_roots(run_id INTEGER NOT NULL,root_id TEXT NOT NULL,tool TEXT NOT NULL,
        state TEXT NOT NULL,PRIMARY KEY(run_id,root_id))",
    "CREATE INDEX ah_run_roots_recent ON ah_run_roots(root_id,run_id DESC)",
    "CREATE TABLE ah_capture_selections (id TEXT PRIMARY KEY, descriptor_json TEXT NOT NULL, enable_hash TEXT)",
    "CREATE TABLE ah_desktop_backups (
        run_id INTEGER PRIMARY KEY REFERENCES ah_backup_runs(id),
        task_id TEXT NOT NULL UNIQUE, request_id TEXT NOT NULL UNIQUE,
        request_hash TEXT NOT NULL, selection_id TEXT NOT NULL REFERENCES ah_capture_selections(id),
        scope_json TEXT NOT NULL, trigger TEXT NOT NULL, retry_of TEXT,
        stop_reason TEXT, acknowledged INTEGER NOT NULL DEFAULT 0
    )",
    "CREATE TABLE ah_backup_deliveries(request_id TEXT PRIMARY KEY,request_hash TEXT NOT NULL,
        task_id TEXT NOT NULL REFERENCES ah_desktop_backups(task_id),decision TEXT NOT NULL)",
    "CREATE INDEX ah_desktop_backups_retry ON ah_desktop_backups(retry_of)",
    "CREATE INDEX ah_sources_root_id ON ah_sources(harness,root,id)",
    "CREATE INDEX ah_backup_runs_time ON ah_backup_runs(started_at DESC,id DESC)",
    "CREATE TABLE ah_capture_notes(id INTEGER PRIMARY KEY,root_id TEXT NOT NULL,tool TEXT NOT NULL,subject TEXT NOT NULL,code TEXT NOT NULL,
        qualifier TEXT NOT NULL,first_run INTEGER NOT NULL,UNIQUE(root_id,subject,code,qualifier))",
    "CREATE TABLE ah_run_notes(run_id INTEGER NOT NULL,note_id INTEGER NOT NULL REFERENCES ah_capture_notes(id),
        path TEXT,ordinal TEXT,detail TEXT,PRIMARY KEY(run_id,note_id))",
    "CREATE TABLE ah_run_note_counts(run_id INTEGER NOT NULL,root_id TEXT NOT NULL,tool TEXT NOT NULL,code TEXT NOT NULL,
        version TEXT NOT NULL,seen INTEGER NOT NULL,fresh INTEGER NOT NULL,PRIMARY KEY(run_id,root_id,code,version))",
    "CREATE TABLE ah_format_notices(tool TEXT NOT NULL,version TEXT NOT NULL,run_id INTEGER NOT NULL,
        dismissed INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(tool,version))",
    "CREATE INDEX ah_format_notices_run ON ah_format_notices(run_id,dismissed)",
    PENDING_BACKUP_ATTENTION,
    "ALTER TABLE ah_capture_selections ADD COLUMN first_task_id TEXT",
    "WITH timeline AS MATERIALIZED (
        SELECT s.id,MAX(CASE WHEN d.trigger='enable' THEN s.rowid END) OVER (ORDER BY s.rowid) origin
        FROM ah_capture_selections s LEFT JOIN ah_desktop_backups d ON d.task_id=s.id)
     UPDATE ah_capture_selections SET first_task_id=CASE WHEN enable_hash IS NOT NULL THEN id ELSE (
        SELECT origin.id FROM timeline t JOIN ah_capture_selections origin ON origin.rowid=t.origin
        WHERE t.id=ah_capture_selections.id) END",
    "CREATE TABLE ah_retiring_memberships(source_id TEXT PRIMARY KEY)",
    "INSERT INTO ah_retiring_memberships SELECT c.source_id
     FROM ah_sources s JOIN ah_source_conversations c ON c.source_id=s.id
     WHERE s.harness='claude-code' AND (s.relative_path='audit.jsonl' OR s.relative_path LIKE '%/audit.jsonl')",
    vault_store::PAIR_SCHEMA,
];

const USER_STATE: &str = "CREATE TABLE ah_user_state (
        conversation_id TEXT PRIMARY KEY,
        starred INTEGER NOT NULL DEFAULT 0,
        put_away INTEGER NOT NULL DEFAULT 0,
        trashed_at INTEGER,
        title TEXT
    )";

const PROJECTION: &[&str] = &[
    USER_STATE,
    "CREATE TABLE ah_state_generation (
        id INTEGER PRIMARY KEY,
        generation INTEGER NOT NULL,
        visibility INTEGER NOT NULL DEFAULT 0
    )",
    "INSERT INTO ah_state_generation(id,generation) VALUES(1,-1)",
    "CREATE TABLE ah_sessions (
        id TEXT PRIMARY KEY,
        source_id TEXT NOT NULL,
        native_id TEXT NOT NULL,
        harness TEXT NOT NULL,
        project_path TEXT,
        title TEXT,
        created_at INTEGER,
        updated_at INTEGER,
        origin TEXT NOT NULL,
        harness_version TEXT,
        parent_session_id TEXT,
        model TEXT,
        revision_id INTEGER NOT NULL,
        complete INTEGER NOT NULL,
        raw_head_current INTEGER NOT NULL DEFAULT 1,
        attachment_generation INTEGER NOT NULL DEFAULT 0,
        attachments_not_kept INTEGER NOT NULL DEFAULT 0,
        projection_id INTEGER NOT NULL,
        parser_version TEXT NOT NULL,
        conversation_id TEXT NOT NULL,
        origin_mark TEXT NOT NULL,
        first_record_digest TEXT NOT NULL,
        source_root TEXT NOT NULL,
        relative_path TEXT NOT NULL,
        relation_json TEXT NOT NULL,
        title_source TEXT NOT NULL,
        parent_path TEXT,
        generation INTEGER NOT NULL DEFAULT 0,
        current_only INTEGER NOT NULL DEFAULT 0,
        source_time TEXT,
        generation_group TEXT,
        forked_from_native_id TEXT,
        fork_path TEXT,
        rollout_native_id TEXT,
        lineage_base_native_id TEXT,
        copy_of_source_id TEXT,
        conversation_current INTEGER NOT NULL DEFAULT 0
    )",
    "CREATE INDEX ah_sessions_copy ON ah_sessions(copy_of_source_id)",
    "CREATE INDEX ah_sessions_order ON ah_sessions( conversation_id, generation DESC,
        updated_at DESC, source_time DESC, id DESC )",
    "CREATE INDEX ah_sessions_group ON ah_sessions(harness, source_root, generation_group)",
    "CREATE INDEX ah_sessions_conversation ON ah_sessions(conversation_id)",
    "CREATE INDEX ah_sessions_rollout ON ah_sessions(harness, rollout_native_id, source_root)",
    "CREATE INDEX ah_sessions_lineage ON ah_sessions(harness, lineage_base_native_id)",
    "CREATE INDEX ah_sessions_parent ON ah_sessions(harness, parent_session_id)",
    "CREATE TABLE ah_lineage_validation (
        revision_id INTEGER NOT NULL,
        end_ordinal INTEGER NOT NULL,
        byte_len INTEGER NOT NULL,
        valid INTEGER NOT NULL,
        prefix_digest TEXT,
        own_ordinal INTEGER,
        PRIMARY KEY(revision_id,end_ordinal,byte_len)
    )",
    "CREATE INDEX ah_sessions_native ON ah_sessions(harness, native_id, source_root,
        relative_path)",
    "CREATE TABLE ah_event_references (
        projection_id INTEGER NOT NULL,ordinal INTEGER NOT NULL,reference_key TEXT NOT NULL,
        occurrences INTEGER NOT NULL,PRIMARY KEY(projection_id,ordinal,reference_key)
    )",
    "CREATE TABLE ah_reference_outcomes (
        parent_revision INTEGER NOT NULL,reference_key TEXT NOT NULL,reason TEXT,
        PRIMARY KEY(parent_revision,reference_key)
    )",
    "CREATE TABLE ah_attachment_generations (
        id INTEGER PRIMARY KEY,state TEXT NOT NULL
    )",
    "CREATE TABLE ah_attachment_counts (
        generation INTEGER NOT NULL,ordinal INTEGER NOT NULL,count INTEGER NOT NULL,
        PRIMARY KEY(generation,ordinal)
    )",
    "CREATE TABLE ah_projection_gaps (
        projection_id INTEGER NOT NULL,ordinal INTEGER,code TEXT NOT NULL
    )",
    "CREATE INDEX ah_projection_gaps_lookup ON ah_projection_gaps(projection_id,ordinal)",
    "CREATE TABLE ah_meta (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    )",
    "INSERT INTO ah_meta(key, value) VALUES('generation', '0' )",
    "INSERT INTO ah_meta(key, value) VALUES('next_projection_id', '0' )",
    "CREATE TABLE ah_coverage (
        source_id TEXT PRIMARY KEY,
        complete INTEGER NOT NULL,affects_conversations INTEGER NOT NULL DEFAULT 1
    )",
    "CREATE INDEX ah_coverage_complete ON ah_coverage(complete)",
    "CREATE TABLE ah_outbox (
        seq INTEGER PRIMARY KEY,
        session_id TEXT NOT NULL,
        revision_id INTEGER NOT NULL,
        projection_id INTEGER NOT NULL
    )",
    "CREATE INDEX ah_outbox_session ON ah_outbox(session_id, seq)",
    "CREATE TABLE ah_projection_work (
        session_id TEXT PRIMARY KEY,
        revision_id INTEGER NOT NULL,
        projection_id INTEGER NOT NULL,
        parser_version TEXT NOT NULL
    )",
    "CREATE TABLE ah_projection_retired (
        session_id TEXT NOT NULL,
        projection_id INTEGER NOT NULL,
        PRIMARY KEY(session_id, projection_id)
    )",
    "CREATE INDEX ah_sessions_updated ON ah_sessions(conversation_current, updated_at DESC,
        conversation_id DESC)",
    "CREATE INDEX ah_sessions_created ON ah_sessions(conversation_current, created_at DESC,
        conversation_id DESC)",
    "CREATE INDEX ah_sessions_harness_updated ON ah_sessions(conversation_current, harness,
        updated_at DESC, conversation_id DESC)",
    "CREATE INDEX ah_sessions_harness_created ON ah_sessions(conversation_current, harness,
        created_at DESC, conversation_id DESC)",
    "CREATE INDEX ah_sessions_project_updated ON ah_sessions(conversation_current,
        project_path, updated_at DESC, conversation_id DESC)",
    "CREATE INDEX ah_sessions_project_created ON ah_sessions(conversation_current,
        project_path, created_at DESC, conversation_id DESC)",
    "CREATE INDEX ah_sessions_root_project ON ah_sessions(harness, source_root, project_path)",
];

#[cfg(test)]
mod compatibility {
    use super::*;
    use crate::archive::{AgentHistoryResources, Archive};
    use std::sync::Arc;
    use vault_store::{Config, Priority, Store};
    #[test]
    fn opening_an_older_copy_fills_missing_defaults_and_preserves_existing_epochs() {
        let temp = tempfile::tempdir().unwrap();
        let evidence = Db::AgentHistoryEvidence;
        let model = Db::AgentHistoryReadModel;
        let mut old = Config::new(temp.path());
        old.databases = vec![evidence, model, Db::Scratch];
        // A real prefix of each registry. The evidence preference table exists but has no
        // default yet. The read model already has a project epoch supplied by its producer.
        for (role, version) in [(evidence, 65), (model, 174)] {
            let mut prefix = if role == model { legacy_reader_steps() } else { schema_steps(role) };
            prefix.truncate(version);
            old.migrations.register(role, prefix);
        }
        let source_store = Store::open(old).unwrap();
        source_store
            .write(model, Priority::Interactive, |tx| {
                tx.execute("INSERT INTO ah_meta(key,value) VALUES('project_epoch','41')", ())?;
                Ok(())
            })
            .unwrap();
        let dest = tempfile::tempdir().unwrap();
        let mut copy = Config::new(dest.path());
        copy.databases = vec![evidence, model, Db::Scratch];
        copy.migrations = migrations();
        copy.migrations.register(model, legacy_reader_steps());
        {
            let paused = source_store.pause().unwrap();
            for role in [evidence, model] {
                let path = copy.paths.get(role).to_owned();
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                paused.copy_database(role, path, None, Default::default(), |_| {}).unwrap();
            }
        }
        source_store.close().unwrap();
        let migrated = Store::open(copy).unwrap();
        assert_eq!(
            migrated
                .read(evidence, |s| s.query_one(
                    "SELECT value FROM ah_insight_preferences WHERE id=1",
                    (),
                    |r| Ok(r.get::<String>(0)?)
                ))
                .unwrap(),
            "{}"
        );
        assert_eq!(
            migrated
                .read(model, |s| s.query_one(
                    "SELECT value FROM ah_meta WHERE key='project_epoch'",
                    (),
                    |r| Ok(r.get::<String>(0)?)
                ))
                .unwrap(),
            "41"
        );
    }

    #[test]
    fn upgrading_an_edited_grant_recovers_its_enable_and_retires_a_legacy_audit_membership() {
        let temp = tempfile::tempdir().unwrap();
        let config = || {
            let mut c = Config::new(temp.path());
            c.databases = vec![Db::AgentHistoryEvidence, Db::AgentHistoryReadModel, Db::Scratch];
            c.migrations = migrations();
            c
        };
        let mut old = config();
        let end = EVIDENCE
            .iter()
            .position(|s| {
                s.starts_with("ALTER TABLE ah_capture_selections ADD COLUMN first_task_id")
            })
            .unwrap();
        old.migrations = MigrationRegistry::default();
        old.migrations.register(Db::AgentHistoryEvidence, steps(&EVIDENCE[..end]));
        old.migrations.register(Db::AgentHistoryReadModel, schema_steps(Db::AgentHistoryReadModel));
        let store = Store::open(old).unwrap();
        store.write(Db::AgentHistoryEvidence,Priority::Interactive,|tx|{
            tx.execute("INSERT INTO ah_capture_selections VALUES('enable','[]','original'),('edit','[]',NULL),('other','[]','other')",())?;
            tx.execute("INSERT INTO ah_backup_runs(id,status,started_at,public_id) VALUES(1,'complete',1,'enable'),(2,'partial',2,'other')",())?;
            tx.execute("INSERT INTO ah_desktop_backups(run_id,task_id,request_id,request_hash,selection_id,scope_json,trigger)
                VALUES(1,'enable','request','original','enable','{}','enable'),(2,'other','request2','other','other','{}','enable')",())?;
            tx.execute("INSERT INTO ah_sources(id,harness,root,relative_path,kind,retention,observed_at) VALUES(
                'audit','claude-code','/fixture','local-agent-mode-sessions/a/b/local_test/audit.jsonl','transcript','appended',1)",())?;
            tx.execute("INSERT INTO ah_source_conversations VALUES('audit','retired',0,1)",())?;
            Ok(())
        }).unwrap();
        drop(store);
        let store = Arc::new(Store::open(config()).unwrap());
        let _archive = Archive::from_store(
            store.clone(),
            AgentHistoryResources { search_path: temp.path().join("search"), search_key: None },
        )
        .unwrap();
        let (first,members)=store.read(Db::AgentHistoryEvidence,|tx|tx.query_one(
            "SELECT first_task_id,(SELECT COUNT(*) FROM ah_source_conversations) FROM ah_capture_selections WHERE id='edit'",(),
            |r|Ok((r.get::<String>(0)?,r.get::<i64>(1)?)))).unwrap();
        assert_eq!(first, "enable");
        assert_eq!(members, 0);
    }
}

#[cfg(test)]
mod fresh_reader_tests {
    use super::*;
    use vault_store::{Config, Store};

    fn config(root: &std::path::Path) -> Config {
        let mut cfg = Config::new(root);
        cfg.databases = vec![Db::Scratch, Db::AgentHistoryReadModel];
        cfg.migrations = migrations();
        cfg
    }

    #[test]
    fn an_authorized_empty_reader_starts_at_the_fresh_baseline() {
        let root = tempfile::tempdir().unwrap();
        let s = Store::open(config(root.path())).unwrap();
        let event_tables=s.read(Db::AgentHistoryReadModel,|db|db.query(
            "SELECT name FROM sqlite_schema WHERE type='table' AND name GLOB 'ah_event*' ORDER BY name",(),|r|Ok(r.get::<String>(0)?))).unwrap();
        assert_eq!(event_tables, ["ah_event_references"]);
        assert_eq!(
            s.read(Db::AgentHistoryReadModel, |db| db.schema_version()).unwrap(),
            READER_BASELINE
        );
    }

    #[test]
    fn the_reader_initializer_refuses_an_unrelated_nonempty_database() {
        let root = tempfile::tempdir().unwrap();
        let cfg = config(root.path());
        let path = cfg.paths.get(Db::AgentHistoryReadModel).to_owned();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute("CREATE TABLE unrelated(value TEXT)", []).unwrap();
        db.execute("INSERT INTO unrelated VALUES('synthetic')", []).unwrap();
        drop(db);
        let before = std::fs::read(&path).unwrap();
        assert!(Store::open(cfg).is_err(), "the unrelated database was admitted as a reader");
        assert!(std::fs::read(path).unwrap() == before, "refusal changed the foreign file");
    }
}
