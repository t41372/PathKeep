//! Resolve a physical line in R and interpret its retained objects in E. A page
//! is provisional until its original line stamp is checked again.
use super::{EventQuery, EventView, Page, cursor, line, operation, page_limit};
use crate::{Archive, Error, Result, read_model::JobControl};
use vault_store::{Db, OptionalRow, params};

struct EventSegment {
    source: String,
    owner: String,
    end: u64,
    record_limit: usize,
    decoded_limit: u64,
}

impl Archive {
    fn event_line(&self, id: &str) -> Result<Option<(String, Vec<EventSegment>)>> {
        let id = id.to_owned();
        self.store
            .read(Db::AgentHistoryReadModel, move |s| {
                let Some(line) = line::snapshot(s, &id).map_err(operation)? else {
                    return Ok(None);
                };
                let stamp = cursor::scope(&line).map_err(operation)?;
                let mut segments = vec![];
                for segment in line {
                    let (owner, records, record_limit, decoded_limit) = s
                        .query_one(
                            "SELECT v.token,v.records,v.record_limit,v.decoded_limit
                             FROM ah_reader_version v JOIN ah_sessions m ON m.id=v.source
                               AND m.projection_id=v.attempt AND m.revision_id=v.revision
                             WHERE v.source=?1 AND v.attempt=?2 AND v.state='published'",
                            params![segment.source.as_str(), segment.projection],
                            |r| {
                                Ok((
                                    r.get::<String>(0)?,
                                    r.get::<i64>(1)? as u64,
                                    r.get::<i64>(2)? as usize,
                                    r.get::<i64>(3)? as u64,
                                ))
                            },
                        )
                        .optional()?
                        .ok_or_else(|| operation(Error::ReaderRebuildRequired))?;
                    crate::read_model::publication::verify_version(s, &owner)?;
                    let end = segment.end.unwrap_or(records);
                    if end > records {
                        return Err(operation(Error::ReaderRebuildRequired));
                    }
                    segments.push(EventSegment {
                        source: segment.source,
                        owner,
                        end,
                        record_limit,
                        decoded_limit,
                    });
                }
                Ok(Some((stamp, segments)))
            })
            .map_err(Into::into)
    }

    pub fn events(&self, query: &EventQuery) -> Result<Page<EventView>> {
        let job = JobControl::default();
        let _permit = self.jobs.enter_window(&job.cancel)?;
        let _pin = self.jobs.pin_publication()?;
        let limit = page_limit(query.limit)? as usize;
        let after =
            query.after.as_deref().map(cursor::decode::<cursor::EventCursor>).transpose()?;
        let id = &query.session_id;
        if let Some(c) = &after {
            cursor::valid_version(c.version)?;
            if &c.session_id != id || c.ordinal > i64::MAX as u64 {
                return Err(cursor::invalid());
            }
        }
        let (stamp, segments) = self.event_line(id)?.ok_or_else(|| {
            if after.is_some() { Error::StaleCursor } else { Error::NotFound(id.clone()) }
        })?;
        if let Some(c) = &after {
            if c.line != stamp {
                return Err(Error::StaleCursor);
            }
            if c.segment >= segments.len() {
                return Err(cursor::invalid());
            }
        }
        let mut items = Vec::new();
        let mut bytes = 0;
        let mut last_segment = 0;
        let mut more = false;
        for (i, segment) in
            segments.iter().enumerate().skip(after.as_ref().map_or(0, |c| c.segment))
        {
            let mut first = after.as_ref().filter(|c| c.segment == i).map_or(0, |c| c.ordinal + 1);
            if first >= segment.end {
                continue;
            }
            let (info, _) = self.version_info(&segment.owner)?;
            while first < segment.end && !more {
                let count =
                    (segment.end - first).min(200).min((limit + 1 - items.len()) as u64) as usize;
                let entries = self.source_outline(&segment.owner, &info, first, count, &job)?;
                self.native_batch(&info, &entries, &job, |event| {
                    let cost = event.text.len() + serde_json::to_vec(&event.payload)?.len();
                    if items.len() == limit || (!items.is_empty() && bytes + cost > 4 * 1024 * 1024)
                    {
                        more = true;
                        return Ok(false);
                    }
                    bytes += cost;
                    items.push(EventView { source_id: segment.source.clone(), event });
                    last_segment = i;
                    Ok(true)
                })?;
                first += count as u64;
            }
            if more {
                break;
            }
        }
        if self.line_stamp(id)? != stamp {
            return Err(Error::StaleCursor);
        }
        let next_cursor = if more {
            Some(cursor::encode(&cursor::EventCursor {
                version: cursor::version(),
                session_id: id.clone(),
                line: stamp,
                segment: last_segment,
                ordinal: items.last().unwrap().ordinal,
            })?)
        } else {
            None
        };
        Ok(Page { items, next_cursor })
    }

    /// A complete export decodes each segment once, stopping at its proven cut.
    pub(crate) fn stream_events(
        &self,
        id: &str,
        stamp: &str,
        job: &JobControl,
        mut visit: impl FnMut(EventView) -> Result<()>,
    ) -> Result<()> {
        let _permit = self.jobs.enter_window(&job.cancel)?;
        let _pin = self.jobs.pin_publication()?;
        let (actual, segments) = self.event_line(id)?.ok_or(Error::StaleCursor)?;
        if actual != stamp {
            return Err(Error::StaleCursor);
        }
        for segment in segments {
            if segment.end == 0 {
                continue;
            }
            let (info, _) = self.version_info(&segment.owner)?;
            let mut done = false;
            let control = JobControl {
                max_decoded_bytes: job.max_decoded_bytes.min(segment.decoded_limit),
                ..job.clone()
            };
            let scan = self.scan_revision_admitted(
                info.id,
                &crate::ParseContext {
                    max_record_bytes: segment.record_limit,
                    ..Default::default()
                },
                &control,
                &mut |loc, ctx, obj| {
                    if let Some(obj) = obj {
                        visit(EventView {
                            source_id: segment.source.clone(),
                            event: ctx.interpret(loc.ordinal, obj.clone())?.event,
                        })?;
                    }
                    if loc.ordinal.0 + 1 == segment.end {
                        done = true;
                        return Err(Error::Cancelled);
                    }
                    Ok(())
                },
            );
            match scan {
                Err(Error::Cancelled) if done => {}
                Err(e) => return Err(e),
                Ok(_) => return Err(Error::ReaderRebuildRequired),
            }
        }
        Ok(())
    }
}
