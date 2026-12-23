//! A singleton's turns, calls, activity and insights depend on its own parsed
//! records. Bind the selected parent, sidecar and time of capture at publication.
use super::*;
use crate::{
    Harness, SessionMetadata,
    adapters::identity::ConversationKey,
    read_model::publication::{PreparedWrites, fact_pages::NativeRows},
};

pub(crate) struct NativeSummary {
    pub token: String,
    writes: PreparedWrites,
    reduced: Reduced,
    child: bool,
    parent: Option<String>,
    harness: String,
    origin: String,
    folder: Option<String>,
    title: Option<String>,
}
impl NativeSummary {
    pub fn prepare(
        harness: Harness,
        source: &str,
        metadata: &SessionMetadata,
        key: &ConversationKey,
        rows: NativeRows<'_>,
        unread: usize,
        cancel: &vault_store::CancelToken,
    ) -> crate::Result<Self> {
        // A worker Devin keeps inside the conversation is found from the conversation's whole
        // outline (`VersionInput::workers`), which publication reads; these rows stream once.
        if harness == Harness::Devin && !key.relation.subagent_heads.is_empty() {
            return Err(crate::Error::Unsupported(
                "a Devin worker is reduced at publication".into(),
            ));
        }
        let token = uuid::Uuid::new_v4().simple().to_string();
        let parent =
            key.relation.parent_native_id.clone().or_else(|| metadata.parent_session_id.clone());
        let child = parent.is_some() || key.relation.parent_path.is_some();
        let ownership = Ownership::independent(if harness == Harness::ClaudeCode {
            key.relation.parent_native_id.clone()
        } else {
            None
        });
        let initial = if harness == Harness::Codex {
            crate::read_model::usage::Counter {
                from_start: true,
                reasoning: Some(0),
                ..Default::default()
            }
        } else {
            Default::default()
        };
        let mut state = reduce::Summary::new(metadata.created_at, metadata.updated_at);
        let writes = PreparedWrites::default();
        let mut out = Inserts::recording(&writes).versioned(
            crate::read_model::publication::versioned::Writer::new(&token, super::REDUCED),
        );
        let mut rank = 0i64;
        let mut mirrors = Vec::new();
        let mut totals = (0, 0);
        state.member(
            reduce::Member {
                harness: harness.as_str(),
                source,
                current: source,
                publication: &token,
                child,
                scheduled: false,
                contributes: true,
                classified: true,
                initial,
                ownership: &ownership,
                workers: None,
            },
            &mut out,
            |emit| {
                totals = rows.visit(|row| {
                    if row.entry.visible {
                        if row.obs.mirror_of.is_some() {
                            mirrors.push(rank);
                        }
                        rank += 1;
                    }
                    cancel.check()?;
                    emit(row)
                })?;
                Ok(())
            },
        )?;
        let mut skipped = 0;
        for rank in mirrors {
            crate::read_model::publication::line_facts::mirror_rank(
                &mut out,
                &token,
                source,
                rank,
                &mut skipped,
            )?;
        }
        if totals.0 != 0 {
            crate::read_model::publication::line_facts::line_stats(
                &mut out,
                &token,
                source,
                state.line_tokens,
                totals.1 + unread as i64,
            )?;
        }
        let reduced = finish_rows(state, &mut out, &token)?;
        out.finish()?;
        Ok(Self {
            token,
            writes,
            reduced,
            child,
            parent: key.relation.parent_native_id.clone(),
            harness: harness.to_string(),
            origin: metadata.origin.clone(),
            folder: metadata.project_path.clone(),
            title: metadata.title.clone(),
        })
    }
    pub fn rows(&self) -> usize {
        self.writes.rows()
    }
    pub fn bytes(&self) -> usize {
        self.writes.bytes()
    }
    pub fn matches(&self, member: &SourceMember) -> bool {
        self.harness == member.harness
            && member.copy_of.is_none()
            && member.fork_id.is_none()
            && member.relation.base_native_id.is_none()
            && member.relation.forked_from_native_id.is_none()
            && member.cowork.is_none()
            && !member.awaiting_rebuild
            && self.parent == member.relation.parent_native_id
            && self.child
                == (member.parent_id.is_some()
                    || member.relation.parent_path.is_some()
                    || member.relation.parent_native_id.is_some())
    }
    pub fn install(self, tx: &Session<'_>, id: &str, member: &SourceMember) -> crate::Result<()> {
        self.writes.install(tx)?;
        let mut out = Inserts::new(crate::read_model::publication::ModelIo::Transaction(tx));
        finish_summary(
            &mut out,
            self.reduced,
            &self.token,
            id,
            Header {
                origin: self.origin,
                harness: self.harness,
                folder: self.folder,
                native_title: self.title,
            },
            std::slice::from_ref(member),
            member,
        )
    }
}
