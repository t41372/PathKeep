//! Resolve the child title and type from the elected parent publication at the head switch.
//! Capture owns the saved metadata that identifies the launching tool call.
use vault_store::{Result, Session, params};

pub(super) fn apply_launch_details(tx: &Session<'_>) -> Result<()> {
    // The staged child supplies both keys for the launch lookup. Keep these inner
    // joins in dependency order so Turso cannot start with every live parent's calls.
    let mut launches = tx.prepare(
        "SELECT child.publication,c.description,c.agent_type FROM ah_reader_build b
         CROSS JOIN ah_chat_summary child ON child.publication=b.publication
         CROSS JOIN ah_chat_summary parent ON parent.id=child.parent AND parent.live=1
         CROSS JOIN ah_chat_call c ON c.publication=parent.publication
           AND c.call_id=json_extract(child.detail,'$.launchCallId')
         WHERE c.name IN ('Task','Agent') AND (child.title_source<>'tool'
            OR nullif(trim(json_extract(child.detail,'$.agentType')),'') IS NULL)",
    )?;
    let mut rows = launches.query(())?;
    while let Some(row) = rows.next()? {
        let publication: String = row.get(0)?;
        if let Some(title) = row.get::<Option<String>>(1)? {
            tx.execute(
                "UPDATE ah_chat_summary SET title=?2,title_source='tool'
                 WHERE publication=?1 AND title_source<>'tool'",
                params![publication.as_str(), title],
            )?;
        }
        if let Some(agent_type) = row.get::<Option<String>>(2)? {
            tx.execute(
                "UPDATE ah_chat_summary SET detail=json_set(detail,'$.agentType',?2)
                 WHERE publication=?1 AND nullif(trim(json_extract(detail,'$.agentType')),'') IS NULL",
                params![publication.as_str(), agent_type],
            )?;
        }
    }
    Ok(())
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
        assert!(
            steps.len() == 4
                && steps[0].contains("SCAN ah_reader_build")
                && steps[1].contains("SEARCH child")
                && steps[1].contains("(publication=?)")
                && steps[2].contains("SEARCH parent")
                && steps[2].contains("(id=? AND live=?)")
                && steps[3].contains("SEARCH c ")
                && steps[3].contains("(publication=? AND call_id=?)"),
            "launch details must seek from each staged child to its launching call: {steps:#?}"
        );
    }
}
