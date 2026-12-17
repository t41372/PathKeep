//! Batches evidence identity and presence checks. No transcript bytes or live paths are read.
use super::membership::MEMBERS_PER_PAGE;
use super::*;
use crate::Archive;
use std::collections::HashMap;
use std::io::BufReader;
use vault_store::params;
// Start at the source key and seek its root clock. Deferred family heads
// need these two point lookups for every expected member.
// The scalar clock has the same presence semantics as that inventory view.
const OBSERVATION: &str = concat!(
    "SELECT s.kind,",
    crate::archive::effective_last_seen!(),
    ",s.missing_since FROM ah_sources s WHERE s.id=?1"
);

/// Evidence observation included in the membership snapshot, even if the live path has since vanished.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceObservation {
    pub captured_at: i64,
    pub capture_format: String,
    pub kind: String,
    pub last_seen_at: Option<i64>,
    pub missing_since: Option<i64>,
}
pub(crate) struct Facts {
    source: String,
    pub(super) digest: String,
    pub(super) bytes: u64,
    pub(super) retained: bool,
    pub observation: SourceObservation,
    pub launch_call: Option<String>,
    pub cowork: Option<Cowork>,
}
impl Facts {
    /// Use the observation written in this evidence transaction. A sidecar
    /// outside the capture cache leaves its ticket for normal retained reads.
    pub(crate) fn captured(
        tx: &vault_store::Session<'_>,
        source: &crate::archive::SourceInfo,
        info: &crate::archive::RevisionInfo,
        launch: impl FnOnce(i64) -> Option<Option<String>>,
    ) -> vault_store::Result<Option<Self>> {
        use vault_store::OptionalRow;
        if source.harness == "claude-code"
            && cowork_metadata_path(&source.root, &source.relative_path).is_some()
        {
            return Ok(None);
        }
        let mut launch_call = None;
        if source.harness=="claude-code" && source.relative_path.contains("/subagents/") && let Some(stem)=source.relative_path.strip_suffix(".jsonl")
            && let Some(id)=tx.query_one("SELECT r.id FROM ah_sources s JOIN ah_revisions r ON r.id=s.latest_revision_id WHERE s.root=?1 AND s.harness='claude-code' AND s.relative_path=?2 AND r.bytes_retained=1",
                params![source.root.as_str(),format!("{stem}.meta.json")],|r|Ok(r.get::<i64>(0)?)).optional()? {
            let Some(call)=launch(id) else { return Ok(None) };
            launch_call=call;
        }
        let (last_seen_at, missing_since) =
            tx.query_one(OBSERVATION, [source.id.as_str()], |r| Ok((r.get(1)?, r.get(2)?)))?;
        Ok(Some(Self {
            source: source.id.clone(),
            digest: info.digest.clone(),
            bytes: info.byte_len,
            retained: info.bytes_retained,
            observation: SourceObservation {
                captured_at: info.captured_at,
                capture_format: info.capture_format.clone(),
                kind: source.kind.clone(),
                last_seen_at,
                missing_since,
            },
            launch_call,
            cowork: None,
        }))
    }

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
        Ok(self.store.read(Db::AgentHistoryEvidence,move|tx|{
            use vault_store::OptionalRow;
            let mut revision=tx.prepare("SELECT source_id,digest,byte_len,bytes_retained,captured_at,capture_format FROM ah_revisions NOT INDEXED WHERE rowid=?1 AND state='complete'")?;
            let mut source=tx.prepare(OBSERVATION)?;
            let mut facts=HashMap::new();
            for id in ids {
                let Some((src,digest,bytes,retained,captured_at,capture_format))=revision.query_one([id],|r|Ok((r.get::<String>(0)?,r.get(1)?,r.get::<i64>(2)? as u64,r.get::<i64>(3)?!=0,r.get(4)?,r.get(5)?))).optional()? else {continue};
                let Some((kind,last_seen_at,missing_since))=source.query_one([src.as_str()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()? else {continue};
                facts.insert(id,Facts {source:src,digest,bytes,retained,launch_call:None,cowork:None,observation:SourceObservation{captured_at,capture_format,kind,last_seen_at,missing_since}});
            }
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

    pub(crate) fn member_facts(
        &self,
        members: Vec<(i64, String, String, String)>,
    ) -> Result<HashMap<i64, Facts>> {
        let mut facts = self
            .facts(members.iter().map(|m| m.0).collect())
            .map_err(|e| self.recovery_error(Db::AgentHistoryEvidence, e))?;
        let sidecars: Vec<_> = members
            .iter()
            .filter(|(_, h, _, p)| h == "claude-code" && p.contains("/subagents/"))
            .filter_map(|(r, _, root, p)| {
                Some((r, root, format!("{}.meta.json", p.strip_suffix(".jsonl")?)))
            })
            .collect();
        let mut launches = if sidecars.is_empty() {
            HashMap::new()
        } else {
            let keys: Vec<_> =
                sidecars.into_iter().map(|(id, root, path)| (*id, root.clone(), path)).collect();
            self.store.read(Db::AgentHistoryEvidence,move |tx| {
                use vault_store::OptionalRow;
                let mut lookup=tx.prepare("SELECT r.id FROM ah_sources s CROSS JOIN ah_revisions r ON r.id=s.latest_revision_id WHERE s.harness='claude-code' AND s.root=?1 AND s.relative_path=?2 AND r.bytes_retained=1")?;
                let mut found=HashMap::new();
                for (id,root,path) in keys {
                    if let Some(rev)=lookup.query_one(params![root,path],|r|Ok(r.get::<i64>(0)?)).optional()? {found.insert(id,rev);}
                }
                Ok(found)
            })?
        };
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
            if let Some(id) = launches.remove(&revision)
                && let Some(member) = facts.get_mut(&revision)
            {
                #[derive(Deserialize)]
                struct Launch {
                    #[serde(rename = "toolUseId")]
                    call: String,
                }
                let saved =
                    self.run_files.lock().expect("run files").launch_calls.get(&id).cloned();
                member.launch_call = match saved {
                    Some(call) => call,
                    None => self.claude_metadata_at::<Launch>(id)?.map(|m| m.call),
                };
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
        self.claude_metadata_at(revision)
    }

    fn claude_metadata_at<T: serde::de::DeserializeOwned>(
        &self,
        revision: i64,
    ) -> Result<Option<T>> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use vault_store::Priority;

    #[test]
    fn membership_uses_the_inventory_clock_with_an_indexed_source_lookup() {
        let tmp = tempfile::tempdir().unwrap();
        let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
        archive.store.write(Db::AgentHistoryEvidence,Priority::Batch,|tx| {
            tx.execute("INSERT INTO ah_root_state VALUES('codex','root','available',1,90)",())?;
            let cases=[("listed",Some(50),None,0),("newer",Some(100),None,0),
                ("missing",Some(40),Some(60),0),("imported",Some(40),None,1),("unseen",None,None,0)];
            for (id,seen,missing,awaiting) in cases {
                tx.execute("INSERT INTO ah_sources(id,harness,root,relative_path,kind,retention,observed_at,last_seen_at,missing_since,awaiting_local_sighting)
                    VALUES(?1,'codex','root',?1,'transcript','appended',10,?2,?3,?4)",params![id,seen,missing,awaiting])?;
                let read=|r:&vault_store::Row|Ok((r.get::<String>(0)?,r.get::<Option<i64>>(1)?,r.get::<Option<i64>>(2)?));
                assert_eq!(tx.query_one(OBSERVATION,[id],read)?,
                    tx.query_one("SELECT kind,last_seen_at,missing_since FROM ah_observed_sources WHERE id=?1",[id],read)?);
            }
            let plan=tx.query(&format!("EXPLAIN QUERY PLAN {OBSERVATION}"),["listed"],|r|Ok(r.get::<String>(3)?))?;
            assert!(plan.iter().any(|s|s.contains("SEARCH s ") && s.contains("id=?")), "{plan:?}");
            Ok(())
        }).unwrap();
    }
}
