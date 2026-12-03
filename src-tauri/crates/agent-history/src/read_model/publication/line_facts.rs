//! Quantities on the displayed line. The summary separately counts original
//! work on abandoned suffixes and the root's child conversations.
use super::{Entry, OUTLINE, leaves, pages};
use crate::{
    Archive, Result,
    chats::facts::{Interpreter, Sender, Tokens, Turn},
    query::operation,
    read_model::{JobControl, RecordCoverage},
};
use vault_store::{OptionalRow, Priority, Session, params};

pub(crate) fn leaf_key(source: &str, leaf: u64) -> String {
    format!("leaf/{source}/{leaf}")
}
pub(crate) fn line_facts(
    archive: super::ModelIo<'_, '_>,
    publication: &str,
    cancel: &vault_store::CancelToken,
) -> Result<()> {
    let p = publication.to_owned();
    let lines = archive.read( move |s| {
        s.query("SELECT l.branch,l.source,l.version,l.records,l.first_visible,json_extract(m.descriptor,'$.copy_of')
         FROM ah_reader_line l LEFT JOIN ah_reader_member m ON m.publication=l.publication AND m.source=l.source
         WHERE l.publication=?1 ORDER BY l.branch,l.first_rank", [p], |r| {
            Ok((
                r.get::<String>(0)?,
                r.get::<String>(1)?,
                r.get::<String>(2)?,
                r.get::<i64>(3)?,
                r.get::<i64>(4)?,
                r.get::<Option<String>>(5)?,
            ))
        })
    })?;
    let mut writer = crate::chats::inserts::Inserts::new(archive);
    let mut totals = std::collections::BTreeMap::<String, (Option<Tokens>, i64)>::new();
    let mut skipped = std::collections::BTreeMap::<String, i64>::new();
    for (branch, source, version, records, first_visible, copy) in lines {
        let count = skipped.entry(branch.clone()).or_default();
        let mut mask = super::visible::RankCursor::default();
        let mut after = -1;
        loop {
            cancel.check()?;
            let (p, src, v) = (publication.to_owned(), source.clone(), version.clone());
            let (cursor, last, positions) = archive.read( move |s| {
                let mirrors = s.query("SELECT ordinal FROM ah_chat_mirror WHERE publication=?1 AND source=?2 AND ordinal>?3 AND ordinal<?4 ORDER BY ordinal LIMIT 256", params![p, src, after, records], |r| {
                    Ok(r.get::<i64>(0)?)
                })?;
                let mut positions = vec![];
                for &n in &mirrors {
                    if let Some(rank) = mask.at(s, &v, n as u64)? {
                        positions.push(first_visible + rank as i64);
                    }
                }
                Ok((mask, mirrors.last().copied(), positions))
            })?;
            mask = cursor;
            for native in positions {
                let screen = native - *count;
                *count += 1;
                writer.execute(
                    "INSERT INTO ah_chat_mirror_rank VALUES(?1,?2,?3,?4,?5)",
                    params![publication, branch.as_str(), native, screen, *count],
                )?;
            }
            let Some(last) = last else { break };
            after = last;
        }
        let (tokens, bad) = totals.entry(branch).or_default();
        let producing = copy.unwrap_or(source);
        let p = publication.to_owned();
        let control = cancel.clone();
        let (sum, unread) = archive.read( move |s| {
            let mut sum = None;
            let unread = unread_in_range(s, &version, 0, records as u64)?;
            let owner = s.query_one("SELECT coalesce((SELECT ?1 FROM ah_reader_member WHERE publication=?1 AND source=?2),(SELECT h.publication FROM ah_sessions m JOIN ah_reader_head h ON h.conversation=m.conversation_id WHERE m.id=?2))", params![p, producing.as_str()], |r| {
                Ok(r.get::<Option<String>>(0)?)
            })?;
            let selected = leaves::selection(s, &version)?;
            let mut ranks = super::visible::RankCursor::default();
            let mut stmt = s.prepare("SELECT ordinal,json_extract(facts,'$.tokens') FROM ah_chat_response WHERE publication=?1 AND source=?2 AND ordinal<?3 ORDER BY ordinal")?;
            let mut rows = stmt.query(params![owner, producing, records])?;
            while let Some(row) = rows.next()? {
                control.check()?;
                if let Some(sel) = &selected
                    && sel.boundary.is_none()
                {
                    if !s.query_one(
                        "SELECT EXISTS(SELECT 1 FROM ah_reader_walk_run WHERE owner=?1 AND leaf=?2 AND first_ordinal<=?3 AND first_ordinal+count>?3)",
                        params![version.as_str(), sel.latest.map(|n| n as i64), row.get::<i64>(0)?],
                        |r| Ok(r.get::<i64>(0)? != 0),
                    )? {
                        continue;
                    }
                } else if selected.is_some() {
                    let Some(n) = ranks.at(s, &version, row.get::<i64>(0)? as u64)? else {
                        continue;
                    };
                    if !s.query_one("SELECT EXISTS(SELECT 1 FROM ah_reader_walk_run WHERE owner=?1 AND leaf=-1 AND first_ordinal<=?2 AND first_ordinal+count>?2)", params![version.as_str(), n as i64], |r| {
                        Ok(r.get::<i64>(0)? != 0)
                    })? {
                        continue;
                    }
                }
                sum.get_or_insert_with(Tokens::default)
                    .add(serde_json::from_str(&row.get::<String>(1)?).map_err(operation)?);
            }
            Ok((sum, unread))
        })?;
        *bad += unread;
        if let Some(sum) = sum {
            tokens.get_or_insert_with(Tokens::default).add(sum);
        }
    }
    for (branch, (tokens, bad)) in totals {
        writer.execute(
            "INSERT INTO ah_chat_line_stats VALUES(?1,?2,?3,?4)",
            params![
                publication,
                branch,
                tokens.map(|t| serde_json::to_string(&t)).transpose().map_err(operation)?,
                bad
            ],
        )?;
    }
    writer.flush()?;
    Ok(())
}

fn unread_in_range(
    s: &Session<'_>,
    version: &str,
    mut pos: u64,
    end: u64,
) -> vault_store::Result<i64> {
    let mut bad = s.query_one("SELECT count(*) FROM ah_projection_gaps WHERE projection_id=
        (SELECT attempt FROM ah_reader_version WHERE token=?1) AND code IN ('opaque_object','limited_object','invalid_object')
        AND ordinal>=?2 AND ordinal<?3", params![version, pos as i64, end as i64], |r| {
        Ok(r.get::<i64>(0)?)
    })?;
    while pos < end {
        let (first, page) = pages::in_snapshot::<Entry>(s, version, OUTLINE, pos)?;
        for e in page.into_iter().skip((pos - first) as usize).take((end - pos) as usize) {
            bad += i64::from(!matches!(
                e.locator.coverage,
                RecordCoverage::Object | RecordCoverage::Blank
            ));
            pos += 1;
        }
    }
    Ok(bad)
}

impl Archive {
    /// Precompute the ordinary selected branch while publishing. An earlier
    /// leaf acquires its own footers and prompt directory on first selection.
    pub(crate) fn ensure_leaf_facts(
        &self,
        pub_id: &str,
        source: &str,
        version: &str,
        leaf: u64,
        job: &JobControl,
    ) -> Result<String> {
        let key = leaf_key(source, leaf);
        let (p, k) = (pub_id.to_owned(), key.clone());
        if self.store.read(super::DB, move |s| {
            s.query_one("SELECT EXISTS(SELECT 1 FROM ah_chat_line_stats WHERE publication=?1 AND branch=?2)", params![p, k], |r| Ok(r.get::<i64>(0)? != 0))
        })? {
            return Ok(key);
        }
        let _pin = self.jobs.pin_publication()?;
        self.leaf_page(version, leaf, 0, 1, job)?;
        let (p, src) = (pub_id.to_owned(), source.to_owned());
        let (input, child, harness, private) =
            self.store.write(super::DB, Priority::Batch, move |tx| {
                let member = super::fact_pages::VersionInput::member(tx, &p, &src)?;
                let descriptor: String = tx.query_one(
                    "SELECT descriptor FROM ah_reader_member WHERE publication=?1 AND source=?2",
                    params![p, src],
                    |r| Ok(r.get(0)?),
                )?;
                let member_info: super::SourceMember =
                    serde_json::from_str(&descriptor).map_err(operation)?;
                let child = member_info.parent_id.is_some()
                    || member_info.relation.parent_native_id.is_some()
                    || member_info.relation.parent_path.is_some();
                // The epoch pin keeps private batches alive. Existing retired-publication GC
                // reclaims them on cancellation, a lost race or a process exit.
                let token = tx.query_one("SELECT lower(hex(randomblob(16)))", (), |r| {
                    Ok(r.get::<String>(0)?)
                })?;
                tx.execute(
                    "INSERT INTO ah_reader_retired(publication) VALUES(?1)",
                    [token.as_str()],
                )?;
                Ok((member, child, member_info.harness, token))
            })?;
        if input.owner != version {
            return Err(crate::Error::StaleCursor);
        }
        let mut writer = crate::chats::inserts::Inserts::new(super::ModelIo::Queued(self));
        let mut parser = Interpreter::new(harness, child, Default::default());
        let (mut unread, mut number, mut visible, mut added) = (0_i64, 0_i64, 0_i64, 0_i64);
        let mut total = None;
        let mut save = |writer: &mut crate::chats::inserts::Inserts<'_, '_>,
                        t: Turn|
         -> vault_store::Result<()> {
            if let Some(n) = t.facts.tokens {
                total.get_or_insert_with(Tokens::default).add(n);
            }
            writer.execute(
                "INSERT INTO ah_chat_turn VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    private.as_str(),
                    key.as_str(),
                    t.ordinal,
                    t.last_ordinal,
                    t.started_at,
                    t.ended_at,
                    t.footer_ordinal,
                    t.wire().to_string()
                ],
            )
        };
        let mut before = i64::MAX;
        loop {
            let v = version.to_owned();
            let runs = self.store.read(super::DB, move |tx| {
                tx.query("SELECT reverse_rank,first_ordinal,count FROM ah_reader_walk_run WHERE owner=?1 AND leaf=?2 AND reverse_rank<?3 ORDER BY reverse_rank DESC LIMIT 128", params![v, leaf as i64, before], |r| {
                    Ok((r.get::<i64>(0)?, r.get::<i64>(1)? as u64, r.get::<i64>(2)? as u64))
                })
            })?;
            if runs.is_empty() {
                break;
            }
            for (rank, lo, count) in runs {
                before = rank;
                let v = version.to_owned();
                unread +=
                    self.store.read(super::DB, move |s| unread_in_range(s, &v, lo, lo + count))?;
                input.visit(
                    super::ModelIo::Queued(self),
                    lo..lo + count,
                    None,
                    false,
                    &job.cancel,
                    |row| {
                        let n = row.entry.locator.ordinal.0 as i64;
                        let result_images = !row.obs.images.is_empty()
                            && row.obs.images.iter().all(|i| i.tool_call_id.is_some());
                        let prompt = if result_images {
                            None
                        } else if child {
                            row.obs.assignment.as_deref()
                        } else {
                            row.prompt.as_deref()
                        };
                        let reduced = parser.reduce(
                            n,
                            &row.entry.kind,
                            row.entry.role.as_deref(),
                            row.entry.timestamp,
                            prompt,
                            &row.obs.facts,
                            row.sample.as_ref(),
                        );
                        if let Some(t) = reduced.finished {
                            save(&mut writer, t)?;
                        }
                        let ordinary = row.entry.visible;
                        let extra = !ordinary
                            && ((!child && row.prompt.is_some())
                                || !row.obs.images.is_empty()
                                || row.obs.facts.notice.is_some());
                        if extra {
                            writer.execute(
                                "INSERT INTO ah_chat_insert_rank VALUES(?1,?2,?3,?4,?5,?6,?7)",
                                params![
                                    private.as_str(),
                                    key.as_str(),
                                    visible,
                                    visible - added,
                                    added + 1,
                                    source,
                                    n
                                ],
                            )?;
                            added += 1;
                        }
                        if ordinary || extra {
                            if reduced.sender == Some(Sender::Person)
                                && let Some(prompt) = parser
                                    .turn
                                    .as_ref()
                                    .filter(|t| t.ordinal == n)
                                    .and_then(|t| t.prompt.as_deref())
                            {
                                writer.execute(
                                    "INSERT INTO ah_chat_prompt VALUES(?1,?2,?3,?4,?5,?6,?7)",
                                    params![
                                        private.as_str(),
                                        key.as_str(),
                                        number,
                                        source,
                                        n,
                                        visible,
                                        prompt
                                    ],
                                )?;
                                number += 1;
                            }
                            visible += 1;
                        }
                        Ok(())
                    },
                )?;
            }
        }
        if let Some(t) = parser.turn.take() {
            save(&mut writer, t.finish())?;
        }
        writer.flush()?;
        job.cancel.check()?;
        let (p, k, src, v) =
            (pub_id.to_owned(), key.clone(), source.to_owned(), version.to_owned());
        let cancel = job.cancel.clone();
        self.store.write(super::DB, Priority::Batch, move |tx| {
            cancel.check()?;
            tx.query_one("SELECT 1 FROM ah_reader_member WHERE publication=?1 AND source=?2 AND version=?3 AND (EXISTS(SELECT 1 FROM ah_reader_head WHERE publication=?1) OR EXISTS(SELECT 1 FROM ah_reader_build WHERE publication=?1))", params![p.as_str(), src, v], |_| Ok(()))
                .optional()?
                .ok_or_else(|| operation(crate::Error::StaleCursor))?;
            if tx.query_one("SELECT EXISTS(SELECT 1 FROM ah_chat_line_stats WHERE publication=?1 AND branch=?2)", params![p.as_str(), k.as_str()], |r| {
                Ok(r.get::<i64>(0)? != 0)
            })? {
                return Ok(());
            }
            for table in ["ah_chat_turn", "ah_chat_prompt", "ah_chat_insert_rank"] {
                tx.execute(
                    &format!("UPDATE {table} SET publication=?1 WHERE publication=?2"),
                    params![p.as_str(), private.as_str()],
                )?;
            }
            tx.execute(
                "INSERT INTO ah_chat_line_stats VALUES(?1,?2,?3,?4)",
                params![
                    p,
                    k,
                    total.map(|t| serde_json::to_string(&t)).transpose().map_err(operation)?,
                    unread
                ],
            )?;
            tx.execute("DELETE FROM ah_reader_retired WHERE publication=?1", [private])?;
            Ok(())
        })?;
        self.jobs.request_collection();
        Ok(key)
    }

    pub(crate) fn selected_leaf_facts(
        &self,
        pub_id: &str,
        source: &str,
        leaf: Option<u64>,
        job: &JobControl,
    ) -> Result<Option<String>> {
        let (p, src) = (pub_id.to_owned(), source.to_owned());
        let version = self.store.read(super::DB, move |s| {
            s.query_one("SELECT m.version,v.leaf_count,l.latest,l.unresolved_at FROM ah_reader_member m JOIN ah_reader_version v ON v.token=m.version LEFT JOIN ah_reader_leaf l ON l.owner=v.token WHERE m.publication=?1 AND m.source=?2", params![p, src], |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<i64>(1)?,
                    r.get::<Option<i64>>(2)?,
                    r.get::<Option<i64>>(3)?,
                ))
            })
            .optional()
        })?;
        let Some((v, count, latest, boundary)) = version else { return Ok(None) };
        let selection =
            leaf.or_else(|| latest.filter(|_| count > 1 && boundary.is_none()).map(|n| n as u64));
        selection.map(|n| self.ensure_leaf_facts(pub_id, source, &v, n, job)).transpose()
    }
}
