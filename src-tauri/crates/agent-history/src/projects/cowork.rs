//! Apply host folder selections to published Cowork conversations. Git evidence and
//! manual rules come from the ordinary folder directory; the session cwd is machine-local.
use super::{Choices, D, Directory, grouping::key};
use crate::{Archive, Result, query::operation};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use vault_store::{Priority, params};

#[derive(Deserialize)]
pub(super) struct Selection {
    session: String,
    pub folders: Vec<String>,
    cwd: Option<String>,
}

pub(super) struct Conversation {
    publication: String,
    folder: Option<String>,
    root: bool,
    pub selection: Selection,
}

pub(super) fn conversations(a: &Archive) -> Result<Vec<Conversation>> {
    Ok(a.store.read(D, |s| {
        s.query(
            "SELECT publication,folder,root,json_extract(detail,'$.cowork') FROM ah_chat_summary
         WHERE live=1 AND harness='claude-code' AND json_extract(detail,'$.cowork') IS NOT NULL",
            (),
            |r| {
                Ok(Conversation {
                    publication: r.get(0)?,
                    folder: r.get(1)?,
                    root: r.get::<i64>(2)? != 0,
                    selection: serde_json::from_str(&r.get::<String>(3)?).map_err(operation)?,
                })
            },
        )
    })?)
}

fn primary<'a>(s: &'a Selection, dir: &Directory, choices: &Choices) -> &'a str {
    if let Some(cwd) = &s.cwd
        && let Some(f) = dir.folders.get(cwd)
        && (choices.rules.contains_key(&key(cwd)) || choices.names.contains_key(&f.own))
    {
        return cwd;
    }
    let mut repos = s.folders.iter().filter(|p| dir.kinds[&dir.folders[*p].natural] == "repo");
    if let Some(repo) = repos.next()
        && repos.next().is_none()
    {
        return repo;
    }
    s.folders.first().map_or("", String::as_str)
}

pub(super) fn assign(
    a: &Archive,
    dir: &mut Directory,
    rows: Vec<Conversation>,
    choices: &Choices,
) -> Result<()> {
    let mut pairs = BTreeMap::<_, BTreeSet<_>>::new();
    let mut moves = Vec::new();
    for row in rows {
        let path = primary(&row.selection, dir, choices);
        let target = &dir.folders[path].project;
        if row.root && row.selection.folders.len() > 1 && dir.kinds[target] != "scratch" {
            for selected in &row.selection.folders {
                let from = &dir.folders[selected].project;
                if from != target
                    && dir.kinds[from] != "scratch"
                    && !choices.rules.contains_key(&key(selected))
                {
                    pairs
                        .entry((from.clone(), target.clone()))
                        .or_default()
                        .insert(row.selection.session.clone());
                }
            }
        }
        if row.folder.as_deref() != Some(path) {
            moves.push((row.publication, row.folder, path.to_owned(), target.clone()));
        }
    }
    while let Some(((from, into), mut sessions)) = pairs.pop_first() {
        if let Some(reverse) = pairs.remove(&(into.clone(), from.clone())) {
            sessions.extend(reverse);
        }
        dir.cowork_pairs.insert((from, into), sessions.len());
    }
    if moves.is_empty() {
        return Ok(());
    }
    a.store.write(D, Priority::Batch, move |s| {
        for (publication, old, path, project) in moves {
            s.execute(
                "UPDATE ah_chat_summary SET folder=?2,project_id=?3 WHERE publication=?1",
                params![publication, path.as_str(), project],
            )?;
            for dirty in old.iter().chain(std::iter::once(&path)) {
                s.execute("INSERT OR IGNORE INTO ah_project_dirty VALUES(?1)", [dirty.as_str()])?;
            }
        }
        s.execute("UPDATE ah_chat_clock SET publication=publication+1 WHERE id=1", ())?;
        s.execute(
            "UPDATE ah_meta SET value=CAST(value AS INTEGER)+1 WHERE key='project_epoch'",
            (),
        )?;
        Ok(())
    })?;
    Ok(())
}
