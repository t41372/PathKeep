//! A move installation uses the local conversation evidence as its base. Only the private
//! stage changes until the enclosing install publishes both browsing and conversations.
use crate::{AppConfig, ProjectPaths, Vault, maintenance};
use anyhow::{Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
use vault_crypto::DataKey;
use vault_store::{CancelToken, Db, Priority};

const E: Db = Db::AgentHistoryEvidence;
const R: Db = Db::AgentHistoryReadModel;

/// Keep the original move file's evidence available for the existing capture-grant check.
pub(super) struct Combined {
    pub batch_id: String,
    pub incoming: Option<tempfile::TempDir>,
}

pub(super) fn combine(
    paths: &ProjectPaths,
    current: Option<&Vault>,
    stage: &Path,
    config: &AppConfig,
    key: Option<&DataKey>,
    cancel: &CancelToken,
) -> Result<Combined> {
    let staged_paths = crate::project_paths_with_root(stage);
    let open = || Vault::open_staged(staged_paths.clone(), config.clone(), key);
    let incoming = open()?;
    super::ask::keep_local(paths, current, &incoming, cancel)?;
    let id = incoming.store().read(E, |s| {
        s.query_one("SELECT lower(hex(randomblob(16)))", (), |r| Ok(r.get::<String>(0)?))
    })?;
    let date = crate::utils::now_rfc3339();
    let detached;
    let scratch;
    let local = if let Some(v) =
        current.filter(|v| v.layout() == vault_layout::ArchiveLayout::AgentHistoryV2)
    {
        Some(v)
    } else if [E, R].iter().any(|db| paths.app_root.join(vault_layout::database_path(*db)).exists())
    {
        anyhow::ensure!(
            !paths.artifact_path(vault_layout::ArtifactId::Envelope).exists(),
            "agent-history-key-required: enter the current archive password before importing"
        );
        scratch = tempfile::tempdir_in(stage)?;
        for role in [E, R] {
            let path = vault_layout::database_path(role);
            for suffix in
                vault_layout::CompanionFamily::Native.suffixes(vault_layout::CompanionUse::Install)
            {
                let relative = format!("{path}{suffix}");
                let source = paths.app_root.join(&relative);
                if suffix.is_empty() || source.try_exists()? {
                    vault_store::copy_archive_file(
                        vault_store::ArchiveFileRole::for_member(Path::new(&relative)),
                        &source,
                        &scratch.path().join(relative),
                    )?;
                }
            }
        }
        let source = crate::project_paths_with_root(scratch.path());
        let cfg = AppConfig {
            initialized: true,
            archive_mode: crate::ArchiveMode::Plaintext,
            ..Default::default()
        };
        crate::config::write_staged_control(
            &source,
            &cfg,
            Some(&crate::admission::written_compatibility()),
        )?;
        detached = Vault::open_staged(source, cfg, None)?;
        Some(&detached)
    } else {
        None
    };
    let Some(local) = local else {
        let batch = id.clone();
        incoming.store().write(E, Priority::Batch, move |s| {
            agent_history::archive::move_import::record_new(s, &batch, &date, true)
        })?;
        if incoming.has_saved_transcripts()? {
            incoming
                .agent_history()?
                .synchronize_search_with_cancel(&|| cancel.check().is_err())?;
        }
        incoming.close()?;
        return Ok(Combined { batch_id: id, incoming: None });
    };

    let has_evidence = incoming.store().read(E, |s| {
        s.query_one(
            "SELECT EXISTS(SELECT 1 FROM ah_sources) OR EXISTS(SELECT 1 FROM ah_backup_runs)",
            (),
            |r| Ok(r.get::<i64>(0)? != 0),
        )
    })?;
    let origin = incoming.store().read(E, |s| {
        s.query_one("SELECT origin FROM ah_move_origin", (), |r| Ok(r.get::<String>(0)?))
    })?;
    incoming.close()?;
    let donor = tempfile::tempdir_in(stage)?;
    let input = donor.path().join(vault_layout::database_path(E));
    fs::create_dir_all(input.parent().context("incoming evidence needs a parent")?)?;
    fs::rename(stage.join(vault_layout::database_path(E)), &input)?;
    fs::remove_file(stage.join(vault_layout::database_path(R)))?;
    for db in [E, R] {
        for suffix in
            vault_layout::CompanionFamily::Native.suffixes(vault_layout::CompanionUse::Install)
        {
            if suffix.is_empty() {
                continue;
            }
            let file = stage.join(format!("{}{suffix}", vault_layout::database_path(db)));
            if file.try_exists()? {
                fs::remove_file(file)?;
            }
        }
    }
    let search = staged_paths.artifact_path(vault_layout::ArtifactId::AgentHistorySearch);
    if search.try_exists()? {
        fs::remove_dir_all(search)?;
    }
    {
        let pause = local.pause_store()?;
        let roles: &[Db] = if has_evidence { &[E] } else { &[E, R] };
        maintenance::copy_databases(&pause, stage, key, cancel, |_| {}, roles)?;
    }
    let combined = open()?;
    if has_evidence {
        let subkey = key.map(|key| *key.derive(vault_layout::database_spec(E).key).expose_bytes());
        let token = cancel.clone();
        let batch = id.clone();
        combined.store().pause()?.with_staged_input(E, input, subkey, move |s| {
            agent_history::archive::move_import::merge(s, &origin, &batch, &date, &token)
        })?;
        let options = agent_history::capture::BackupOptions {
            read_git: false,
            cancel: cancel.clone(),
            ..Default::default()
        };
        combined.agent_history()?.rebuild_from_retained_evidence(&options)?;
    } else if combined.has_saved_transcripts()? {
        combined.agent_history()?.synchronize_search_with_cancel(&|| cancel.check().is_err())?;
    }
    combined.close()?;
    Ok(Combined { batch_id: id, incoming: Some(donor) })
}

struct Families {
    added: usize,
    eligible: usize,
    members: Vec<String>,
}

/// An import's receipt, by conversation: whether it can still be undone, whether the
/// evidence holds a top-level source for it, and the evidence's sources of it.
struct ReceiptMember {
    eligible: bool,
    root: bool,
    sources: Vec<String>,
}

fn receipt(vault: &Vault, import: &str) -> Result<BTreeMap<String, ReceiptMember>> {
    let import = import.to_owned();
    Ok(vault.store().read(E, move |tx| {
        let rows = tx.query(
            "SELECT i.conversation_id, i.eligible, c.source_id, c.is_child IS 0
             FROM ah_import_conversations i
             LEFT JOIN ah_source_conversations c ON c.conversation_id = i.conversation_id
             WHERE i.import_id = ?1 ORDER BY i.conversation_id",
            [import],
            |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<bool>(1)?,
                    r.get::<Option<String>>(2)?,
                    r.get::<bool>(3)?,
                ))
            },
        )?;
        let mut receipt = BTreeMap::<String, ReceiptMember>::new();
        for (id, eligible, source, root) in rows {
            let member = receipt.entry(id).or_insert(ReceiptMember {
                eligible,
                root: false,
                sources: Vec::new(),
            });
            if let Some(source) = source {
                member.sources.push(source);
                member.root |= root;
            }
        }
        Ok(receipt)
    })?)
}

/// The receipt's conversations on which the reader and the evidence disagree. A backup
/// stopped (or a crash) between a source's publication and the end of its membership batch
/// leaves the reader at the new ID; the next open settles a rename, and the next capture a
/// split or merge. Until then neither ID may be undone: undoing the reader's family could
/// move another import's or this computer's conversation into Trash along with this one.
/// Both directions are looked up, because an earlier import may hold only a historical
/// receipt for the new ID, with no evidence source of its own.
fn unsettled(vault: &Vault, receipt: &BTreeMap<String, ReceiptMember>) -> Result<BTreeSet<String>> {
    let owners: BTreeMap<&str, &str> = receipt
        .iter()
        .flat_map(|(id, member)| member.sources.iter().map(move |s| (s.as_str(), id.as_str())))
        .collect();
    let mut unsettled = BTreeSet::new();
    let entries: Vec<_> = receipt.iter().collect();
    for page in entries.chunks(128) {
        let ids = serde_json::to_string(&page.iter().map(|(id, _)| id).collect::<Vec<_>>())?;
        let sources =
            serde_json::to_string(&page.iter().flat_map(|(_, m)| &m.sources).collect::<Vec<_>>())?;
        let heads = vault.store().read(R, move |tx| {
            tx.query(
                // Typed and ordered from the page outward: an untyped json_each value
                // reaches no index, and each ID read every member or head.
                "SELECT m.source, h.conversation FROM json_each(?1) src
                 CROSS JOIN ah_reader_member m INDEXED BY ah_reader_member_source
                      ON m.source = CAST(src.value AS TEXT)
                 CROSS JOIN ah_reader_head h INDEXED BY sqlite_autoindex_ah_reader_head_2
                      ON h.publication = m.publication
                 UNION
                 SELECT m.source, h.conversation FROM json_each(?2) id
                 CROSS JOIN ah_reader_head h INDEXED BY sqlite_autoindex_ah_reader_head_1
                      ON h.conversation = CAST(id.value AS TEXT)
                 CROSS JOIN ah_reader_member m INDEXED BY sqlite_autoindex_ah_reader_member_1
                      ON m.publication = h.publication",
                vault_store::params![sources, ids],
                |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?)),
            )
        })?;
        for (source, published) in heads {
            let former = owners.get(source.as_str()).copied();
            if former != Some(published.as_str()) {
                unsettled.extend(former.map(str::to_owned));
                unsettled.insert(published);
            }
        }
    }
    Ok(unsettled)
}

/// Check current parent links against the receipt. Forks have their own root.
fn families(vault: &Vault, import: &str) -> Result<Families> {
    let receipt = receipt(vault, import)?;
    let unsettled = unsettled(vault, &receipt)?;
    let mut roots = Vec::new();
    let mut allowed = BTreeSet::new();
    let mut selection = Families { added: 0, eligible: 0, members: Vec::new() };
    for (id, member) in receipt {
        // A receipt with no evidence source left lends nothing to whatever the reader
        // shows under that ID now.
        let eligible = member.eligible && !member.sources.is_empty() && !unsettled.contains(&id);
        if member.root {
            selection.added += 1;
            if eligible {
                roots.push(id.clone());
            }
        }
        if eligible {
            allowed.insert(id);
        }
    }
    for page in roots.chunks(128) {
        let ids = serde_json::to_string(page)?;
        let rows=vault.store().read(R,move|s|s.query(
            "WITH RECURSIVE family(root,member) AS (
               SELECT h.conversation,h.conversation FROM json_each(?1) i
                  CROSS JOIN ah_reader_head h INDEXED BY sqlite_autoindex_ah_reader_head_1
                  ON h.conversation=CAST(i.value AS TEXT) WHERE h.parent IS NULL
               UNION SELECT f.root,h.conversation FROM family f JOIN ah_reader_head h ON h.parent=f.member
             ) SELECT root,member FROM family",[ids],|r|Ok((r.get::<String>(0)?,r.get::<String>(1)?))))?;
        let mut families = BTreeMap::<String, Vec<String>>::new();
        for (root, member) in rows {
            families.entry(root).or_default().push(member);
        }
        for members in families.into_values() {
            if members.iter().all(|id| allowed.contains(id)) {
                selection.eligible += 1;
                selection.members.extend(members);
            }
        }
    }
    Ok(selection)
}

/// Lists the count of imported roots and how many whole families can still be undone.
pub fn imports(vault: &Vault) -> Result<Vec<serde_json::Value>> {
    vault.recheck_root()?;
    let batches =
        vault.store().read(E, |s| {
            s.query(
        "SELECT id, imported_at, previous_copy FROM ah_move_imports ORDER BY imported_at DESC",(),
        |r|Ok((r.get::<String>(0)?,r.get::<String>(1)?,r.get::<Option<String>>(2)?)))
        })?;
    let mut result = Vec::new();
    for (id, at, previous) in batches {
        let family = families(vault, &id)?;
        if family.added > 0 {
            result.push(serde_json::json!({"id":id,"importedAt":at,"previousCopy":previous,
                "added":family.added,"eligible":family.eligible}));
        }
    }
    Ok(result)
}

/// Keep a safety copy before moving the still-eligible conversations into Trash. A single
/// evidence transaction publishes all marks and their replay tickets.
pub fn undo(vault: &Vault, id: String) -> Result<serde_json::Value> {
    vault.recheck_root()?;
    let _operation = crate::archive::ArchiveOpGate::acquire(vault.paths());
    let archive = vault.agent_history()?;
    let _producers = vault.pause_conversations();
    let selection = families(vault, &id)?;
    let count = selection.eligible;
    if count == 0 {
        return Ok(serde_json::json!({"moved":0,"copyPath":null}));
    }
    let members = serde_json::to_string(&selection.members)?;
    let copy = super::undo_copy::publish(vault, &selection.members)?;
    vault.store().write(E, Priority::Interactive, move |s| {
        s.execute("UPDATE ah_state_generation SET generation=generation+1 WHERE id=1", ())?;
        s.execute("INSERT INTO ah_user_state(conversation_id,trashed_at) SELECT value,?2 FROM json_each(?1) WHERE true ON CONFLICT(conversation_id) DO UPDATE SET trashed_at=coalesce(ah_user_state.trashed_at,excluded.trashed_at)",vault_store::params![members.as_str(),chrono::Utc::now().timestamp_millis()])?;
        s.execute("INSERT OR REPLACE INTO ah_user_state_pending SELECT value,(SELECT generation FROM ah_state_generation WHERE id=1) FROM json_each(?1)", [members.as_str()])?;
        s.execute("UPDATE ah_import_conversations SET eligible=0 WHERE import_id=?1 AND conversation_id IN (SELECT value FROM json_each(?2))",vault_store::params![id,members])?;
        Ok(())
    })?;
    archive.refresh_import_marks()?;
    Ok(serde_json::json!({"moved":count,"copyPath":copy}))
}

pub(super) fn bind_previous(vault: &Vault, id: String, path: &Path) -> Result<()> {
    let path = path.file_name().and_then(|s| s.to_str()).context("previous copy name")?.to_owned();
    vault.store().write(E, Priority::Batch, move |s| {
        s.execute(
            "UPDATE ah_move_imports SET previous_copy=?2 WHERE id=?1",
            vault_store::params![id, path],
        )?;
        Ok(())
    })?;
    Ok(())
}
