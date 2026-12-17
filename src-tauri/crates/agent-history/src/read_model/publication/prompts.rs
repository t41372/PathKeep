//! Build the prompt TOC in selected-line order. Its text is a two-line
//! preview and its rank can be sought directly even at the end of a long chat.
use super::versioned::{PROMPT, Pin, Writer, visible};
use super::{leaves, visible::RankCursor};
use crate::read_model::pinned;
use vault_store::{OptionalRow, Session, Value, params};
/// The prompts of a publication's lines go through the version writer: only the ones that
/// differ from the version it replaces are written.
pub(crate) fn stage_prompts(s: &Session<'_>, publication: &str) -> vault_store::Result<()> {
    let mut prompts: Vec<(Vec<Value>, Vec<Value>)> = Vec::new();
    let lines=s.query("SELECT branch,source,version,records,first_visible FROM ah_reader_line WHERE publication=?1 ORDER BY branch,first_rank",
        [publication],|r|Ok((r.get::<String>(0)?,r.get::<String>(1)?,r.get::<String>(2)?,r.get::<i64>(3)?,r.get::<i64>(4)?)))?;
    let mut last = String::new();
    let mut next = 0;
    for (branch, source, version, records, base) in lines {
        if last != branch {
            next = 0;
            last.clone_from(&branch);
        }
        let selected = leaves::selection(s, &version)?;
        let mut rank = RankCursor::default();
        let mut statement=s.prepare(&format!("SELECT t.ordinal,json_extract(t.facts,'$.prompt') FROM ah_chat_turn t
            JOIN ah_chat_operation a ON {} AND a.source=t.source AND a.ordinal=t.ordinal
            WHERE {} AND t.source=?3 AND t.ordinal<?4 AND json_extract(t.facts,'$.prompt') IS NOT NULL
            AND json_extract(a.facts,'$.sender')='person' ORDER BY t.ordinal",visible("a",1,2),visible("t",1,2)))?;
        let origin=s.query_one("SELECT coalesce((SELECT ?1 FROM ah_reader_member WHERE publication=?1 AND source=?2),(SELECT c.publication FROM ah_sessions a JOIN ah_chat_summary c ON c.id=a.conversation_id AND c.live=1 WHERE a.id=?2))",params![publication,source.as_str()],|r|Ok(r.get::<Option<String>>(0)?))?;
        let Some(origin) = origin else { continue };
        let Some(Pin { chain, version: at }) = Pin::of(s, &origin)? else { continue };
        let mut rows = statement.query(params![chain, at, source.as_str(), records])?;
        while let Some(row) = rows.next()? {
            let n: i64 = row.get(0)?;
            let screen_rank = if let Some(offset) = rank.at(s, &version, n as u64)? {
                let visible = if let Some(sel) = &selected {
                    let Some(pos) = s
                        .query_one(
                            pinned::RUN_AT_ORDINAL,
                            params![version.as_str(), offset as i64, sel.visible as i64],
                            |r| Ok(r.get::<i64>(0)?),
                        )
                        .optional()?
                    else {
                        continue;
                    };
                    pos
                } else {
                    offset as i64
                };
                let native_rank = base + visible;
                let removed = pinned::skipped_before_native(s, publication, &branch, native_rank)?;
                let rank = native_rank - removed;
                rank + super::supplement::added_before_native(s, publication, &branch, rank)?
            } else {
                let Some(extra)=s.query_one("SELECT rank FROM ah_chat_insert_rank WHERE publication=?1 AND branch=?2 AND source=?3 AND ordinal=?4",params![publication,branch.as_str(),source.as_str(),n],|r|Ok(r.get::<i64>(0)?)).optional()? else{continue};
                extra
            };
            prompts.push((
                vec![branch.as_str().into(), next.into()],
                vec![
                    source.as_str().into(),
                    n.into(),
                    screen_rank.into(),
                    row.get::<String>(1)?.into(),
                ],
            ));
            next += 1;
        }
    }
    let mut writer = Writer::new(publication, &[&PROMPT]);
    writer.write(s, &PROMPT, prompts)?;
    writer.finish(s)
}
