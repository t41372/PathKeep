//! Resolve both directions of a Codex base link in source-switch order.
//! Validate immutable bytes outside the model writer and install the proofs with the switches.
use super::*;
use std::collections::{BTreeMap, HashMap, HashSet};

pub(crate) struct RolloutBoundary {
    pub source: String,
    pub revision: i64,
    pub path: String,
    pub rollout: Option<String>,
    pub relation: SourceRelation,
}

#[derive(Default)]
struct Links<'a> {
    bases: HashMap<&'a str, HashMap<&'a str, &'a RolloutBoundary>>,
    children: HashMap<&'a str, HashMap<&'a str, &'a RolloutBoundary>>,
    sources: HashMap<&'a str, &'a RolloutBoundary>,
}

impl<'a> Links<'a> {
    fn insert(&mut self, r: &'a RolloutBoundary) {
        if let Some(prior) = self.sources.insert(&r.source, r) {
            if let Some(group) = prior.rollout.as_deref().and_then(|n| self.bases.get_mut(n)) {
                group.remove(prior.source.as_str());
            }
            if let Some(group) =
                prior.relation.base_native_id.as_deref().and_then(|n| self.children.get_mut(n))
            {
                group.remove(prior.source.as_str());
            }
        }
        if let Some(name) = r.rollout.as_deref() {
            self.bases.entry(name).or_default().insert(&r.source, r);
        }
        if let Some(base) = r.relation.base_native_id.as_deref() {
            self.children.entry(base).or_default().insert(&r.source, r);
        }
    }
}

impl Archive {
    fn group_needs_lineage(&self, incoming: &[RolloutBoundary]) -> Result<bool> {
        if incoming.is_empty() {
            return Ok(false);
        }
        if self.run_files.lock().expect("run files").codex_bases.is_none() {
            let known = self.store.read(Db::AgentHistoryReadModel, |tx| tx.query(
                "SELECT DISTINCT lineage_base_native_id FROM ah_sessions WHERE harness='codex' AND lineage_base_native_id IS NOT NULL",
                (), |r| Ok(r.get::<String>(0)?)))?;
            self.run_files.lock().expect("run files").codex_bases =
                Some(known.into_iter().collect());
        }
        let mut files = self.run_files.lock().expect("run files");
        let bases = files.codex_bases.as_mut().expect("loaded Codex dependencies");
        let mut needed = false;
        for r in incoming {
            if let Some(base) = &r.relation.base_native_id {
                bases.insert(base.clone());
                needed = true;
            }
            needed |= r.rollout.as_ref().is_some_and(|name| bases.contains(name));
        }
        Ok(needed)
    }

    pub(crate) fn prepare_group_lineage(
        &self,
        incoming: Vec<RolloutBoundary>,
    ) -> Result<Option<Vec<BoundaryProof>>> {
        if !self.group_needs_lineage(&incoming)? {
            return Ok(None);
        }
        let names: HashSet<_> = incoming
            .iter()
            .flat_map(|r| r.rollout.iter().chain(r.relation.base_native_id.iter()))
            .collect();
        let names = serde_json::to_string(&names)?;
        let existing = self.store.read(Db::AgentHistoryReadModel, move |tx| tx.query(
            "WITH names AS (SELECT CAST(value AS TEXT) AS name FROM json_each(?1))
             SELECT id,revision_id,relative_path,rollout_native_id,relation_json FROM ah_sessions
                WHERE harness='codex' AND rollout_native_id IN (SELECT name FROM names)
             UNION SELECT id,revision_id,relative_path,rollout_native_id,relation_json FROM ah_sessions
                WHERE harness='codex' AND lineage_base_native_id IN (SELECT name FROM names)",
            [names], |r| Ok(RolloutBoundary { source:r.get(0)?,revision:r.get(1)?,path:r.get(2)?,rollout:r.get(3)?,
                relation:serde_json::from_str(&r.get::<String>(4)?).map_err(crate::query::operation)? })))?;
        let mut links = Links::default();
        for r in &existing {
            links.insert(r);
        }
        let mut cuts = BTreeMap::new();
        for r in &incoming {
            let mut add = |base: &RolloutBoundary, child: &SourceRelation| {
                if let Some(cut) = Cut::new(
                    base.revision,
                    &base.path,
                    child,
                    base.relation.base_end_ordinal.unwrap_or(0),
                ) {
                    cuts.entry(cut.key).or_insert(cut);
                }
            };
            if let Some(bases) =
                r.relation.base_native_id.as_deref().and_then(|n| links.bases.get(n))
            {
                for base in bases.values() {
                    add(base, &r.relation);
                }
            }
            if let Some(children) = r.rollout.as_deref().and_then(|n| links.children.get(n)) {
                for child in children.values() {
                    add(r, &child.relation);
                }
            }
            links.insert(r);
        }
        if cuts.is_empty() {
            return Ok(Some(vec![]));
        }
        let keys = serde_json::to_string(&cuts.keys().collect::<Vec<_>>())?;
        let checked = self.store.read(Db::AgentHistoryReadModel, move |tx| tx.query(
            "SELECT v.revision_id,v.end_ordinal,v.byte_len FROM json_each(?1) j CROSS JOIN ah_lineage_validation v
             WHERE v.revision_id=json_extract(j.value,'$[0]') AND v.end_ordinal=json_extract(j.value,'$[1]') AND v.byte_len=json_extract(j.value,'$[2]')",
            [keys], |r| Ok([r.get::<i64>(0)?,r.get(1)?,r.get(2)?])))?;
        for key in checked {
            cuts.remove(&key);
        }
        cuts.into_values().map(|cut| cut.verify(self)).collect::<Result<Vec<_>>>().map(Some)
    }
}
