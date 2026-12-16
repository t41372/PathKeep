//! Walk published parent links for family totals and invalidation in the current transaction.
//! Source election and visibility filtering belong to the callers.
use std::collections::BTreeSet;
use vault_store::{Result, Session};

/// Bind a bounded list to json_each so each member can drive an indexed lookup.
pub(crate) fn pages(ids: &[String]) -> impl Iterator<Item = Result<String>> + '_ {
    ids.chunks(128).map(|page| serde_json::to_string(page).map_err(crate::query::operation))
}

/// Include each starting ID and its live descendants once, even when roots overlap.
pub(crate) fn members(tx: &Session<'_>, roots: Vec<String>) -> Result<Vec<String>> {
    let mut members: BTreeSet<_> = roots.iter().cloned().collect();
    let mut parents = roots;
    while !parents.is_empty() {
        let mut next = Vec::new();
        for page in pages(&parents) {
            tx.for_each("SELECT c.id,EXISTS(SELECT 1 FROM ah_chat_summary g WHERE g.parent=c.id AND g.live=1)
                FROM json_each(?1) p CROSS JOIN ah_chat_summary c INDEXED BY ah_chat_parent ON c.parent=CAST(p.value AS TEXT) AND c.live=1",
                [page?], |row| {
                    let id: String = row.get(0)?;
                    if members.insert(id.clone()) && row.get::<i64>(1)? != 0 {
                        next.push(id);
                    }
                    Ok(())
                })?;
        }
        parents = next;
    }
    Ok(members.into_iter().collect())
}
