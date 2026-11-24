//! Find scans the retained prefix of each selected line segment with the window's permit.
//! Mirrors and the selected Pi walk use the same publication as the displayed rows.
use super::{
    expression::readable_parts,
    schema::{EventDocument, EventSource},
};
use crate::{Archive, Error, ParseContext, Result, read_model::JobControl};
use std::collections::VecDeque;
use vault_store::{Db, params};

impl Archive {
    pub(super) fn visit_find_records(
        &self,
        source: &EventSource,
        job: &JobControl,
        mut visit: impl FnMut(EventDocument) -> Result<()>,
    ) -> Result<()> {
        let end = source.end.ok_or(Error::ReaderRebuildRequired)?;
        if end == 0 {
            return Ok(());
        }
        let owner = source.version.clone();
        let (revision, _) = self.version_info(&owner)?;
        let (limit, decoded, selection) = self.store.read(Db::AgentHistoryReadModel, move |tx| {
            tx.query_one(
                "SELECT record_limit,decoded_limit,(SELECT selected_visible FROM ah_reader_leaf WHERE owner=v.token)
                 FROM ah_reader_version v WHERE token=?1",
                [owner],
                |r| Ok((r.get::<i64>(0)? as usize, r.get::<i64>(1)? as u64, r.get::<Option<i64>>(2)?)),
            )
        })?;
        let job =
            JobControl { max_decoded_bytes: job.max_decoded_bytes.min(decoded), ..job.clone() };
        let context = ParseContext { max_record_bytes: limit, ..Default::default() };
        let deepseek =
            crate::read_model::RecordContext::Deepseek { version: source.format.map(|v| v as u64) };
        let mut mirrors = VecDeque::new();
        let mut more_mirrors = source.harness == "codex";
        let mut selected = VecDeque::new();
        let mut next_range = 0;
        let mut visible = 0;
        let mut finished = false;
        let scan = self.scan_revision_admitted(
            revision.id, &context, &job,
            &mut |loc, ctx, value| {
                let ordinal = loc.ordinal.0;
                if let Some(value) = value {
                    let ctx = if source.harness == "deepseek" { &deepseek } else { ctx };
                    let record = ctx.interpret(loc.ordinal, value.clone())?;
                    let mut included = true;
                    if let Some(total) = selection && (record.boundary.is_some() || !record.parts.is_empty()) {
                        // Pi's selected walk is ranked in visible coordinates.
                        while selected.front().is_some_and(|&(_,hi)| hi<=visible) { selected.pop_front(); }
                        while selected.is_empty() && next_range < total as u64 {
                            let hi=(next_range+200).min(total as u64);
                            let (_,ranges)=self.selected_visible_ranges(&source.version,next_range,hi)?;
                            selected.extend(ranges);
                            next_range=hi;
                        }
                        included=selected.front().is_some_and(|&(lo,hi)| (lo..hi).contains(&visible));
                        visible+=1;
                    }
                    if more_mirrors && mirrors.is_empty() {
                        let publication=source.publication.clone();
                        let id=source.session_id.clone();
                        let rows=self.store.read(Db::AgentHistoryReadModel, move |tx| {
                            tx.query(
                                "SELECT ordinal FROM ah_chat_mirror WHERE publication=?1 AND source=?2 AND ordinal>=?3
                                 ORDER BY ordinal LIMIT 256",
                                params![publication,id,ordinal as i64],|r|Ok(r.get::<i64>(0)? as u64),
                            )
                        })?;
                        more_mirrors=rows.len()==256;
                        mirrors.extend(rows);
                    }
                    if mirrors.front()==Some(&ordinal) {
                        mirrors.pop_front();
                        included=false;
                    }
                    if included {
                        visit(EventDocument {
                            ordinal:ordinal as i64,
                            native_id:record.event.native_id,
                            parts:readable_parts(record.parts,record.event.role.as_deref()),
                        })?;
                    }
                }
                if ordinal+1==end {
                    finished=true;
                    return Err(Error::Cancelled);
                }
                Ok(())
            },
        );
        match scan {
            Err(Error::Cancelled) if finished => Ok(()),
            Err(e) => Err(e),
            Ok(_) => Err(Error::ReaderRebuildRequired),
        }
    }
}
