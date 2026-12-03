//! Batches evidence identity and presence checks. No transcript bytes or live paths are read.
use super::membership::MEMBERS_PER_PAGE;
use super::*;
use crate::Archive;
use std::collections::HashMap;
use std::io::BufReader;
use vault_store::params;
/// Evidence observation included in the membership snapshot, even if the live path has since vanished.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceObservation {
    pub captured_at: i64,
    pub capture_format: String,
    pub kind: String,
    pub last_seen_at: Option<i64>,
    pub missing_since: Option<i64>,
}
pub(super) struct Facts {
    source: String,
    pub(super) digest: String,
    pub(super) bytes: u64,
    pub(super) retained: bool,
    pub observation: SourceObservation,
    pub launch_call: Option<String>,
    pub cowork: Option<Cowork>,
}
impl Facts {
    pub(super) fn verify_identity(&self, source: &str, digest: &str) -> Result<()> {
        if self.source != source || self.digest != digest {
            return Err(Error::StaleCursor);
        }
        Ok(())
    }
    pub fn check(&self, source: &str, digest: &str) -> Result<()> {
        self.verify_identity(source, digest)?;
        if !self.retained {
            return Err(Error::NotFound("revision bytes expired by retention".into()));
        }
        Ok(())
    }
}
impl Archive {
    pub(super) fn facts(&self, ids: Vec<i64>) -> Result<HashMap<i64, Facts>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids = serde_json::to_string(&ids)?;
        Ok(self.store.read(Db::AgentHistoryEvidence, move |tx| {
            let mut facts = HashMap::new();
            tx.for_each(
                "SELECT r.id,r.source_id,r.digest,r.byte_len,r.bytes_retained,r.captured_at,
                r.capture_format,s.kind,s.last_seen_at,s.missing_since FROM json_each(?1) wanted
                CROSS JOIN ah_revisions r ON r.id=wanted.value AND r.state='complete'
                CROSS JOIN ah_observed_sources s ON s.id=r.source_id",
                [ids],
                |r| {
                    facts.insert(
                        r.get(0)?,
                        Facts {
                            source: r.get(1)?,
                            digest: r.get(2)?,
                            bytes: r.get::<i64>(3)? as u64,
                            retained: r.get::<i64>(4)? != 0,
                            launch_call: None,
                            cowork: None,
                            observation: SourceObservation {
                                captured_at: r.get(5)?,
                                capture_format: r.get(6)?,
                                kind: r.get(7)?,
                                last_seen_at: r.get(8)?,
                                missing_since: r.get(9)?,
                            },
                        },
                    );
                    Ok(())
                },
            )?;
            Ok(facts)
        })?)
    }

    pub(super) fn batch_facts(&self, id: &str, after: &str) -> Result<HashMap<i64, Facts>> {
        let id = id.to_string();
        let after = after.to_string();
        let members = self.store.read(DB, move |tx| {
            tx.query(
                &format!("SELECT revision_id,harness,source_root,relative_path FROM ah_sessions INDEXED BY ah_sessions_conversation
                 WHERE conversation_id=?1 AND id>?2 ORDER BY id LIMIT {MEMBERS_PER_PAGE}"),
                params![id, after],
                |r| {
                    Ok((
                        r.get::<i64>(0)?,
                        r.get::<String>(1)?,
                        r.get::<String>(2)?,
                        r.get::<String>(3)?,
                    ))
                },
            )
        })?;
        self.member_facts(members)
    }

    pub(super) fn member_facts(
        &self,
        members: Vec<(i64, String, String, String)>,
    ) -> Result<HashMap<i64, Facts>> {
        let mut facts = self
            .facts(members.iter().map(|m| m.0).collect())
            .map_err(|e| self.recovery_error(Db::AgentHistoryEvidence, e))?;
        for (revision, harness, root, path) in members {
            if harness == "claude-code"
                && let Some(path) = cowork_metadata_path(&root, &path)
                && let Some(member) = facts.get_mut(&revision)
            {
                let key = format!("cowork/{root}/{path}");
                let selected = match self.saved_claude_metadata::<Selection>(root.clone(), path) {
                    Ok(Some(selection)) => selection,
                    Ok(None) | Err(Error::Json(_) | Error::NotFound(_)) => Selection::default(),
                    Err(error) => return Err(error),
                };
                member.cowork = Some(Cowork {
                    key,
                    folders: selected.user_selected_folders.unwrap_or_default(),
                    scheduled: selected.session_type.as_deref() == Some("scheduled"),
                });
            }
            if harness == "claude-code"
                && path.contains("/subagents/")
                && let Some(stem) = path.strip_suffix(".jsonl")
                && let Some(member) = facts.get_mut(&revision)
            {
                #[derive(Deserialize)]
                struct Launch {
                    #[serde(rename = "toolUseId")]
                    call: String,
                }
                member.launch_call = self
                    .saved_claude_metadata::<Launch>(root, format!("{stem}.meta.json"))?
                    .map(|m| m.call);
            }
        }
        Ok(facts)
    }

    fn saved_claude_metadata<T: serde::de::DeserializeOwned>(
        &self,
        root: String,
        path: String,
    ) -> Result<Option<T>> {
        use vault_store::OptionalRow;
        let revision = self.store.read(Db::AgentHistoryEvidence, move |tx| {
            tx.query_one(
                "SELECT r.id FROM ah_sources s JOIN ah_revisions r ON r.id=s.latest_revision_id
                 WHERE s.harness='claude-code' AND s.root=?1 AND s.relative_path=?2
                 AND r.bytes_retained=1",
                params![root, path],
                |r| Ok(r.get::<i64>(0)?),
            )
            .optional()
        })?;
        let Some(revision) = revision else { return Ok(None) };
        let reader = BufReader::new(self.raw_reader(revision)?);
        match serde_json::from_reader::<_, T>(reader) {
            Ok(meta) => Ok(Some(meta)),
            Err(error) if error.is_io() => Err(error.into()),
            Err(_) => Ok(None),
        }
    }
}

/// Session selection belongs to the sibling metadata file even when several transcripts share it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Cowork {
    pub key: String,
    pub folders: Vec<String>,
    pub scheduled: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Selection {
    user_selected_folders: Option<Vec<String>>,
    session_type: Option<String>,
}

fn cowork_metadata_path(root: &str, path: &str) -> Option<String> {
    let (prefix, relative) = if let Some(s) = path.strip_prefix("local-agent-mode-sessions/") {
        ("local-agent-mode-sessions/", s)
    } else if root.rsplit(['/', '\\']).next() == Some("local-agent-mode-sessions") {
        ("", path)
    } else {
        return None;
    };
    let mut parts = relative.splitn(4, '/');
    let (account, workspace, session) = (parts.next()?, parts.next()?, parts.next()?);
    parts.next()?;
    session.starts_with("local_").then(|| format!("{prefix}{account}/{workspace}/{session}.json"))
}
