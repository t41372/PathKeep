//! Resolve the child title and type from the elected parent publication at the head switch.
//! Capture owns the saved metadata that identifies the launching tool call.
use vault_store::{Result, Session, params};

pub(super) fn apply_launch_details(tx: &Session<'_>) -> Result<()> {
    // The staged child supplies both keys for the launch lookup. Keep these inner
    // joins in dependency order so Turso cannot start with every live parent's calls.
    // The second half names the live children of a staged parent. A backup can read the
    // parent before Claude writes the launching call and the child's file after it starts;
    // the next backup saves the call, but the child, whose files did not change, keeps its
    // publication and is not staged.
    let mut launches = tx.prepare(
        "SELECT child.publication,child.id,c.description,c.agent_type FROM ah_reader_build b
         CROSS JOIN ah_chat_summary child ON child.publication=b.publication
         CROSS JOIN ah_chat_summary parent ON parent.id=child.parent AND parent.live=1
         CROSS JOIN ah_reader_pub at ON at.publication=parent.publication
         CROSS JOIN ah_chat_call c INDEXED BY ah_chat_launch ON c.chain=at.chain AND c.born<=at.version
           AND (c.died IS NULL OR c.died>at.version)
           AND c.call_id=json_extract(child.detail,'$.launchCallId')
         WHERE c.name IN ('Task','Agent') AND (child.title_source<>'tool'
            OR nullif(trim(json_extract(child.detail,'$.agentType')),'') IS NULL)
         UNION ALL
         SELECT child.publication,child.id,c.description,c.agent_type FROM ah_reader_build b
         CROSS JOIN ah_chat_summary parent ON parent.publication=b.publication AND parent.live=1
         CROSS JOIN ah_chat_summary child INDEXED BY ah_chat_parent ON child.parent=parent.id
           AND child.live=1
         CROSS JOIN ah_reader_pub at ON at.publication=parent.publication
         CROSS JOIN ah_chat_call c INDEXED BY ah_chat_launch ON c.chain=at.chain AND c.born<=at.version
           AND (c.died IS NULL OR c.died>at.version)
           AND c.call_id=json_extract(child.detail,'$.launchCallId')
         WHERE c.name IN ('Task','Agent') AND (child.title_source<>'tool'
            OR nullif(trim(json_extract(child.detail,'$.agentType')),'') IS NULL)",
    )?;
    let mut rows = launches.query(())?;
    while let Some(row) = rows.next()? {
        let publication: String = row.get(0)?;
        let id: String = row.get(1)?;
        if let Some(title) = row.get::<Option<String>>(2)? {
            tx.execute(
                "UPDATE ah_chat_summary SET title=?2,title_source='tool'
                 WHERE publication=?1 AND title_source<>'tool'",
                params![publication.as_str(), title],
            )?;
            // A kept child is not in the build the search titles are refreshed from.
            tx.execute("INSERT OR IGNORE INTO ah_search_dirty VALUES(?1)", [id])?;
        }
        if let Some(agent_type) = row.get::<Option<String>>(3)? {
            tx.execute(
                "UPDATE ah_chat_summary SET detail=json_set(detail,'$.agentType',?2)
                 WHERE publication=?1 AND nullif(trim(json_extract(detail,'$.agentType')),'') IS NULL",
                params![publication.as_str(), agent_type],
            )?;
        }
    }
    Ok(())
}

impl crate::Archive {
    /// A local worker is a branch of its owner's conversation. Its agent-ID
    /// cursor is independent of both physical source pages and child conversations.
    pub(super) fn in_session_cards(
        &self,
        h: &crate::read_model::ReaderPublication,
        source: &str,
        after: Option<&str>,
        count: usize,
        job: &crate::read_model::JobControl,
    ) -> crate::Result<(Vec<serde_json::Value>, Option<String>)> {
        use std::collections::BTreeMap;
        use std::ops::Bound::{Excluded, Unbounded};
        use vault_store::OptionalRow;
        let (publication, member) = (h.publication.0.clone(), source.to_owned());
        let heads=self.store.read(vault_store::Db::AgentHistoryReadModel,move|tx|
            tx.query_one("SELECT json_extract(descriptor,'$.relation.subagent_heads') FROM ah_reader_member
                WHERE publication=?1 AND source=?2",params![publication,member],|r|Ok(r.get::<Option<String>>(0)?)).optional()
        )?.flatten();
        let Some(heads) = heads else { return Ok((vec![], None)) };
        let heads: BTreeMap<String, String> = serde_json::from_str(&heads)?;
        let mut cards = Vec::new();
        let mut last = None;
        for (agent, head) in heads.range::<str, _>((after.map_or(Unbounded, Excluded), Unbounded)) {
            let ordinals = self.reader_lookup(h, source, head, None, 2, job)?;
            if let [ordinal] = ordinals.as_slice() {
                if cards.len() == count {
                    return Ok((cards, last));
                }
                cards.push(serde_json::json!({"agentId":agent,"target":{"id":h.conversation_id,"branch":source,"leaf":ordinal}}));
                last = Some(agent.clone());
            }
        }
        Ok((cards, None))
    }
}

#[cfg(test)]
mod tests {
    use super::apply_launch_details;
    use vault_store::{Db, Priority};

    #[test]
    fn launch_details_seek_from_the_build_to_the_matching_call() {
        let dir = tempfile::tempdir().unwrap();
        let archive = crate::Archive::create_unencrypted(dir.path()).unwrap();
        let db = Db::AgentHistoryReadModel;
        archive.store.capture_query_plans(db, true).unwrap();
        archive.store.write(db, Priority::Batch, apply_launch_details).unwrap();
        let plans = archive.store.take_query_plans(db).unwrap();
        let plan = plans.iter().find(|plan| plan.sql.contains("ah_chat_call")).unwrap();
        let steps = &plan.steps;
        // Two halves: the staged children, then the live children of a staged parent.
        let seeks = |at: usize, first: &str, first_key: &str, second: &str, second_key: &str| {
            steps[at].contains("SCAN ah_reader_build")
                && steps[at + 1].contains(first)
                && steps[at + 1].contains(first_key)
                && steps[at + 2].contains(second)
                && steps[at + 2].contains(second_key)
                && steps[at + 3].contains("SEARCH at ")
                && steps[at + 3].contains("(publication=?)")
                && steps[at + 4].contains("SEARCH c ")
                && steps[at + 4].contains("(chain=? AND call_id=?)")
        };
        assert!(
            steps.len() == 13
                && steps[0] == "COMPOUND QUERY"
                && seeks(
                    2,
                    "SEARCH child",
                    "(publication=?)",
                    "SEARCH parent",
                    "(id=? AND live=?)"
                )
                && steps[7] == "UNION ALL"
                && seeks(
                    8,
                    "SEARCH parent",
                    "(publication=?)",
                    "SEARCH child",
                    "(parent=? AND live=?)"
                ),
            "launch details must seek from each staged conversation to its launching call: {steps:#?}"
        );
    }
}
