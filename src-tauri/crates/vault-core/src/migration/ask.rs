//! Merge this computer's Ask transcripts and their run journals into the move file's stage.
//! The enclosing install owns the before-import copy and publication.

use crate::{ProjectPaths, Vault};
use std::sync::mpsc::{SyncSender, sync_channel};
use vault_store::{CancelToken, Db, Error, Priority, Session, Store, Value};

// Parent rows precede children. The journal can also hold runs started without a saved chat.
// Columns are read from this computer's store, so a column a later migration adds travels too.
const TABLES: &[(&str, &str)] = &[
    ("conversations", ""),
    ("messages", ""),
    ("agent_runs", "WHERE conversation_id IS NOT NULL"),
    ("agent_steps", ATTACHED_RUN),
    ("agent_citations", ATTACHED_RUN),
];
const ATTACHED_RUN: &str =
    "WHERE EXISTS (SELECT 1 FROM agent_runs WHERE id=run_id AND conversation_id IS NOT NULL)";

enum Item {
    /// A table's columns as this computer's store has them; its rows follow.
    Table(&'static str, Vec<String>),
    Row(Vec<Value>),
    Finished(vault_store::Result<()>),
}

#[derive(Debug, thiserror::Error)]
#[error("could not read local Ask chats: {0}")]
struct LocalRead(Error);

/// Read a single local snapshot and roll back the stage write if that snapshot is unreadable.
pub(super) fn keep_local(
    paths: &ProjectPaths,
    current: Option<&Vault>,
    staged: &Vault,
    cancel: &CancelToken,
) -> anyhow::Result<()> {
    if !paths.artifact_path(vault_layout::ArtifactId::Assistant).is_file() {
        return Ok(());
    }
    // Each store owns its connection thread. Keep at most one pending row between them.
    let (sender, rows) = sync_channel(1);
    let result = std::thread::scope(|scope| {
        scope.spawn(move || {
            let result = read_local(paths, current, sender.clone(), cancel.clone());
            let _ = sender.send(Item::Finished(result));
        });
        staged.store().write(Db::Agent, Priority::Batch, move |s| {
            let mut insert = String::new();
            // Where a chat's id is among a `conversations` row's values; none for other tables.
            let mut chat_id = None;
            loop {
                match rows.recv().map_err(|_| Error::Closed)? {
                    Item::Table(table, columns) => {
                        let params = vec!["?"; columns.len()].join(",");
                        insert = format!(
                            "INSERT INTO {table} ({}) VALUES ({params})",
                            columns.join(",")
                        );
                        chat_id = (table == "conversations")
                            .then(|| columns.iter().position(|c| c == "id"))
                            .flatten();
                    }
                    Item::Row(values) => {
                        if let Some(id) = chat_id {
                            s.execute(
                                "DELETE FROM conversations WHERE id=?1",
                                [values[id].clone()],
                            )?;
                        }
                        s.execute(&insert, values)?;
                    }
                    Item::Finished(result) => {
                        return result.map_err(|e| Error::Operation(Box::new(LocalRead(e))));
                    }
                }
            }
        })
    });
    cancel.check()?;
    match result {
        Err(Error::Operation(error)) if error.is::<LocalRead>() => Ok(()),
        result => Ok(result?),
    }
}

fn read_local(
    paths: &ProjectPaths,
    current: Option<&Vault>,
    sender: SyncSender<Item>,
    cancel: CancelToken,
) -> vault_store::Result<()> {
    let read = move |s: &Session<'_>| stream(s, &sender, &cancel);
    if let Some(local) = current {
        return local.store().read(Db::Agent, read);
    }
    // Recovery can import without an open owner. Inspect only Ask, without creating a store
    // or migrating the files that will go into the before-import copy.
    let disk =
        crate::vault::storage_config(paths, vault_layout::ArchiveLayout::BrowsingV1, None, None)?;
    Store::inspect_existing(&disk, Db::Agent, read)
}

fn stream(
    s: &Session<'_>,
    sender: &SyncSender<Item>,
    cancel: &CancelToken,
) -> vault_store::Result<()> {
    for &(table, filter) in TABLES {
        let columns = s.table_columns(table)?;
        let select = format!("SELECT {} FROM {table} {filter}", columns.join(","));
        sender.send(Item::Table(table, columns)).map_err(|_| Error::Closed)?;
        s.for_each(&select, (), |row| {
            cancel.check()?;
            let values =
                (0..row.column_count()).map(|i| row.get_value(i)).collect::<Result<_, _>>()?;
            sender.send(Item::Row(values)).map_err(|_| Error::Closed)
        })?;
    }
    Ok(())
}
