//! Merges project edits in the private move stage using the folder identity recorded by each archive.
//! The move installer owns publication. The project editor owns subsequent edits and Undo.
use super::{
    edit::{Choices, Rule},
    suggestions::pair_id,
};
use crate::query::operation;
use std::collections::{BTreeMap, BTreeSet};
use vault_store::{Result, Session};

/// Apply incoming edits under this archive's project IDs while preserving local choices.
pub(crate) fn merge_choices(s: &Session<'_>) -> Result<()> {
    s.execute(
        "INSERT OR IGNORE INTO main.ah_project_identity(path,id)
         SELECT path,id FROM incoming.ah_project_identity",
        (),
    )?;
    let ids = s
        .query(
            "SELECT i.id, h.id FROM incoming.ah_project_identity i
         JOIN main.ah_project_identity h ON h.path=i.path WHERE h.id<>i.id",
            (),
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?)),
        )?
        .into_iter()
        .collect();
    let (mut here, incoming) = s.query_one(
        "SELECT h.choices, i.choices FROM main.ah_project_choices h, incoming.ah_project_choices i
         WHERE h.singleton=1 AND i.singleton=1",
        (),
        |r| {
            let choices = |column| {
                serde_json::from_str::<Choices>(&r.get::<String>(column)?).map_err(operation)
            };
            Ok((choices(0)?, choices(1)?))
        },
    )?;
    here.merge(incoming, &ids);
    s.execute(
        "UPDATE main.ah_project_choices SET choices=?1, version=version+1, previous=NULL WHERE singleton=1",
        [serde_json::to_string(&here).map_err(operation)?],
    )?;
    Ok(())
}

type ProjectIds = BTreeMap<String, String>;

fn remap(id: &mut String, ids: &ProjectIds) {
    if let Some(local) = ids.get(id) {
        id.clone_from(local);
    }
}

impl Rule {
    fn remap(&mut self, ids: &ProjectIds) {
        remap(&mut self.project, ids);
        if let Some(from) = &mut self.added_from {
            remap(from, ids);
        }
    }
}

impl Choices {
    fn merge(&mut self, incoming: Choices, ids: &ProjectIds) {
        for (mut project, name) in incoming.names {
            remap(&mut project, ids);
            self.names.entry(project).or_insert(name);
        }
        for (id, mut answer) in incoming.answers {
            let p = &mut answer.proposal;
            for field in ["fromProjectId", "intoProjectId"] {
                if let Some(local) = p[field].as_str().and_then(|old| ids.get(old)) {
                    p[field] = local.clone().into();
                }
            }
            let id = match (p["fromProjectId"].as_str(), p["intoProjectId"].as_str()) {
                (Some(from), Some(into)) => pair_id(from, into),
                _ => id,
            };
            p["id"] = id.clone().into();
            // Reopening this answer may restore only rules that came with it.
            answer.prior.retain(|path, _| !self.rules.contains_key(path));
            for rule in answer.prior.values_mut().flatten() {
                rule.remap(ids);
            }
            self.answers.entry(id).or_insert(answer);
        }
        for (path, mut rule) in incoming.rules {
            rule.remap(ids);
            self.rules.entry(path).or_insert(rule);
        }
        let local_nodes: BTreeSet<_> = self.nodes.iter().map(|n| n.id.clone()).collect();
        self.nodes.extend(incoming.nodes.into_iter().filter_map(|mut node| {
            remap(&mut node.id, ids);
            (!local_nodes.contains(&node.id)).then_some(node)
        }));
    }
}
