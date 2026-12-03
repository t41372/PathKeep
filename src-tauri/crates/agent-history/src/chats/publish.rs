//! Materialize list keys, native turn intervals and operation annotations while
//! the new reader publication is private. The head switch makes them visible.
use super::facts::{Interpreter, Sender, Tokens, Totals, Turn};
use super::inserts::Inserts;
use crate::{
    query::operation,
    read_model::publication::{
        SourceMember,
        copies::Ownership,
        fact_pages::{self, VersionInput},
    },
};
use serde_json::json;
use std::collections::BTreeSet;
use vault_store::{OptionalRow, Result, Session, params};

pub(super) fn order_key(value: Option<i64>, id: &str) -> String {
    match value {
        Some(n) => format!("1{:016x}/{id}", (n as u64) ^ (1 << 63)),
        None => format!("0/{id}"),
    }
}
fn turn(
    tx: &mut Inserts<'_, '_>,
    publication: &str,
    source: &str,
    t: Turn,
    total: &mut Totals,
    first: &mut Option<String>,
) -> Result<()> {
    if first.is_none() {
        *first = t.prompt.as_ref().filter(|text| !text.trim().is_empty()).cloned();
    }
    total.merge(&t.facts);
    for response in t.responses.values() {
        tx.execute(
            "INSERT INTO ah_chat_response VALUES(?1,?2,?3,?4,?5)",
            params![
                publication,
                source,
                response.ordinal,
                t.ordinal,
                serde_json::to_string(response).map_err(operation)?
            ],
        )?;
    }
    tx.execute(
        "INSERT INTO ah_chat_turn VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            publication,
            source,
            t.ordinal,
            t.last_ordinal,
            t.started_at,
            t.ended_at,
            t.footer_ordinal,
            t.wire().to_string()
        ],
    )?;
    Ok(())
}
/// Operations alone stay the bare array they always were. A message also says
/// who sent it: `{"sender", "operations"?}`.
fn annotate_row(
    tx: &mut Inserts<'_, '_>,
    publication: &str,
    source: &str,
    ordinal: i64,
    sender: Option<Sender>,
    operations: &[serde_json::Value],
) -> Result<()> {
    let facts = match sender {
        Some(sender) if operations.is_empty() => serde_json::json!({ "sender": sender }),
        Some(sender) => serde_json::json!({ "sender": sender, "operations": operations }),
        None if operations.is_empty() => return Ok(()),
        None => serde_json::json!(operations),
    };
    tx.execute(
        "INSERT INTO ah_chat_operation VALUES(?1,?2,?3,?4)",
        params![publication, source, ordinal, facts.to_string()],
    )?;
    Ok(())
}

pub(crate) fn stage_summary(
    archive: crate::read_model::publication::ModelIo<'_, '_>,
    id: &str,
    publication: &str,
    current: &str,
    cancel: &vault_store::CancelToken,
) -> crate::Result<()> {
    let (p, key) = (publication.to_owned(), current.to_owned());
    let ((harness, folder, native_title, mut started, mut last), members) =
        archive.read( move |tx| {
            let summary = tx.query_one("SELECT harness,project_path,title,created_at,updated_at FROM ah_sessions WHERE id=?1", [key], |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<Option<String>>(1)?,
                    r.get::<Option<String>>(2)?,
                    r.get::<Option<i64>>(3)?,
                    r.get::<Option<i64>>(4)?,
                ))
            })?;
            let members = tx.query("SELECT descriptor FROM ah_reader_member WHERE publication=?1 ORDER BY source", [p.as_str()], |r| {
                serde_json::from_str::<SourceMember>(&r.get::<String>(0)?).map_err(operation)
            })?;
            Ok((summary, members))
        })?;
    let classified = crate::adapters::interpretation::supported(harness.parse()?);
    let mut tx = Inserts::new(archive);
    let elected = members.iter().find(|m| m.source_id == current).expect("elected membership");
    let mut own = Totals::default();
    let mut own_spans = Vec::new();
    let mut activity = std::collections::BTreeMap::<i64, (i64, i64)>::new();
    let mut first_prompt: Option<(i64, String)> = None;
    let mut detail = json!({});
    let mut assignment = None;
    let mut reading = crate::insights::ReadingTimes::default();
    for m in &members {
        // A superseded DeepSeek generation and a byte-identical copy contribute no new work.
        let mut contributes =
            (harness != "deepseek" || m.source_id == current) && m.copy_of.is_none();
        if m.awaiting_rebuild {
            continue;
        }
        let source = m.source_id.as_str();
        let (p, src) = (publication.to_owned(), source.to_owned());
        let member = m.clone();
        let (input, initial) = archive.read(move |tx| {
            let input = VersionInput::member(tx, &p, &src)?;
            let initial = if member.harness == "codex" {
                fact_pages::initial_counter(tx, &p, &member)?
            } else {
                Default::default()
            };
            Ok((input, initial))
        })?;
        if harness == "pi" {
            input.variants(
                archive.archive()?,
                |n, id, parent, tip| {
                    tx.execute(
                        "INSERT INTO ah_chat_variant VALUES(?1,?2,?3,?4,?5,?6)",
                        params![publication, source, n, id, parent, tip],
                    )
                },
                cancel,
            )?;
        }
        let ownership = Ownership::resolve(archive, m, &input, cancel)?;
        if contributes {
            own.ownership_partial |= ownership.partial;
            contributes &= !ownership.unknown;
        }
        let child = m.parent_id.is_some()
            || m.relation.parent_native_id.is_some()
            || m.relation.parent_path.is_some();
        // The reader includes inherited history. Insights and own totals share the owned reducer.
        let mut owned_parser =
            ownership.has_copies().then(|| Interpreter::new(harness.clone(), child, initial));
        let mut parser = Interpreter::new(harness.clone(), child, initial);
        parser.scheduled_cowork = m.cowork.as_ref().is_some_and(|s| s.scheduled);
        if let Some(owned) = &mut owned_parser {
            owned.scheduled_cowork = parser.scheduled_cowork;
            parser = parser.showing_copies();
        }
        let mut insight = crate::insights::Writer::new(publication, source, &mut own_spans);
        let mut displayed = Totals::default();
        let mut display_title = None;
        let mut leading_attachments = false;
        input.visit(archive, 0..input.records, Some(&ownership), true, cancel, |row| {
            let entry = row.entry;
            let n = entry.locator.ordinal.0 as i64;
            let time = entry.timestamp;
            let kind = &entry.kind;
            let role = entry.role.as_deref();
            let obs = row.obs;
            if let Some(first) = obs.mirror_of {
                tx.execute(
                    "INSERT INTO ah_chat_mirror VALUES(?1,?2,?3,?4)",
                    params![publication, source, n, first as i64],
                )?;
                if harness == "codex" && kind == "response_item.message" && role == Some("user") && first > n as u64 {
                    // Local-image UI inputs can point at temporary paths. Route
                    // each inline chip back to the prepared model row that owns its bytes.
                    for image in &obs.images {
                        tx.execute(
                            "INSERT INTO ah_chat_attachment VALUES(?1,?2,?3,?4,?5,NULL,?6,NULL)",
                            params![publication, source, first as i64, n, image.key.as_str(), image.mime.as_deref()],
                        )?;
                    }
                }
                // A Claude resume physically replays a row, including its attachments.
                if harness == "claude-code" {
                    return Ok(());
                }
            }
            let facts = &obs.facts;
            let sample = row.sample.as_ref();
            // Antigravity records worker assignments as ordinary input steps in the child body.
            // The child reducer attributes them to the program.
            let prompt = if child && harness != "antigravity" { obs.assignment.as_deref() } else { row.prompt.as_deref() };
            let reduced = obs.mirror_of.is_none().then(|| {
                parser.reduce(n, kind, role, time, prompt, facts, sample)
            });
            for (key, name, display_kind, reason) in row.refs {
                let ui_file = harness == "codex" && display_kind.as_deref() == Some("attachment")
                    && matches!(kind.as_str(), "event_msg.item_completed.UserMessage" | "event_msg.user_message");
                let display = if ui_file {
                    obs.mirror_of.map_or(n, |original| original as i64)
                } else if kind == "attachment" {
                    parser.turn.as_ref().map_or(-1, |t| t.ordinal)
                } else {
                    n
                };
                leading_attachments |= display == -1;
                tx.execute(
                    "INSERT INTO ah_chat_attachment VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![
                        publication,
                        source,
                        display,
                        n,
                        key,
                        name.or_else(|| obs.filename.clone()),
                        display_kind,
                        reason
                    ],
                )?;
            }
            let Some(reduced) = reduced else { return Ok(()) };
            let mut ops = reduced.operations;
            let inherited = row.copied
                || ownership.inherited(entry.locator.ordinal.0, time, obs.envelope_session.as_deref(), row.fork_key.as_ref());
            if inherited && harness == "codex" && let Some(original) = &mut owned_parser {
                original.inherit_context(facts, sample);
            }
            if contributes
                && !inherited
                && let Some(original) = owned_parser.as_mut()
            {
                let prior = original.reduce(n, kind, role, time, prompt, facts, sample);
                if let Some(t) = prior.finished {
                    insight.turn(&mut tx, &t,&mut reading)?;
                    own.merge(&t.facts);
                }
            }
            if let Some(notice) = facts.notice {
                let (code, tone) = notice.labels();
                let display = n;
                tx.execute(
                    "INSERT INTO ah_chat_notice VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![publication, source, display, n, code, tone, time],
                )?;
            }
            ops.extend(obs.images.iter().map(|image| image.wire()));
            // A media-only prompt may have no renderable text or inline image descriptor.
            // Give its prompt-directory entry a display rank as well.
            if (classified && !entry.visible && !child && row.prompt.is_some())
                || ops.iter().any(|o| o["kind"] == "attachment") || facts.notice.is_some() {
                tx.execute(
                    "INSERT INTO ah_chat_extra VALUES(?1,?2,?3)",
                    params![publication, source, n],
                )?;
            }
            if let Some(t) = reduced.finished {
                if contributes && owned_parser.is_none() {
                    insight.turn(&mut tx, &t,&mut reading)?;
                }
                turn(&mut tx, publication, source, t, &mut displayed, &mut display_title)?;
            }
            if contributes
                && !inherited
                && let Some(at) = time
            {
                let hour = activity.entry(at.div_euclid(3_600_000)).or_insert((at, at));
                hour.0 = hour.0.min(at);
                hour.1 = hour.1.max(at);
                started = Some(started.map_or(at, |s| s.min(at)));
                last = Some(last.map_or(at, |s| s.max(at)));
            }
            for op in &ops {
                let Some(call) = op["callId"].as_str() else { continue };
                if op["kind"] == "call" {
                    let launch = obs.launches.iter().find(|l| l.id == call);
                    tx.execute(
                        "INSERT INTO ah_chat_call(publication,source,call_id,name,ordinal,description,agent_type) VALUES(?1,?2,?3,?4,?5,?6,?7)
                        ON CONFLICT(publication,source,call_id) DO UPDATE SET name=excluded.name,ordinal=excluded.ordinal,description=excluded.description,agent_type=excluded.agent_type",
                        params![
                            publication,
                            source,
                            call,
                            op["name"].as_str(),
                            n,
                            launch.and_then(|l| l.description.as_deref()),
                            launch.and_then(|l| l.agent_type.as_deref())
                        ],
                    )?;
                } else if op["kind"] == "result" {
                    tx.execute(
                        "INSERT INTO ah_chat_call(publication,source,call_id,result_ordinal,status,duration,child_ref) VALUES(?1,?2,?3,?4,?5,?6,?7)
                        ON CONFLICT(publication,source,call_id) DO UPDATE SET result_ordinal=excluded.result_ordinal,status=excluded.status,duration=excluded.duration,child_ref=excluded.child_ref",
                        params![
                            publication,
                            source,
                            call,
                            n,
                            op["status"].as_str(),
                            op["durationMs"].as_i64(),
                            op["agentId"].as_str()
                        ],
                    )?;
                }
            }
            annotate_row(&mut tx, publication, source, n, reduced.sender, &ops)?;
            Ok(())
        })?;
        if let Some(t) = parser.turn.take() {
            let t = t.finish();
            if contributes && owned_parser.is_none() {
                insight.turn(&mut tx, &t, &mut reading)?;
            }
            turn(&mut tx, publication, source, t, &mut displayed, &mut display_title)?;
        }
        if leading_attachments {
            tx.flush()?;
            let (p, src) = (publication.to_owned(), source.to_owned());
            archive.write(move |tx| super::attachments::place_leading(tx, &p, &src))?;
        }
        if contributes {
            if let Some(mut original) = owned_parser {
                if let Some(t) = original.turn.take() {
                    let t = t.finish();
                    insight.turn(&mut tx, &t, &mut reading)?;
                    own.merge(&t.facts);
                }
                own.merge(&original.structure);
            } else {
                own.merge(&displayed);
                own.merge(&parser.structure);
            }
        }
        insight.flush(&mut tx)?;
        if (harness != "deepseek" || source == current)
            && let Some(title) = display_title
        {
            tx.flush()?;
            let (p, src) = (publication.to_owned(), source.to_owned());
            let at = archive.read( move |s| {
                    s.query_one("SELECT started FROM ah_chat_turn WHERE publication=?1 AND source=?2 AND json_extract(facts,'$.prompt') IS NOT NULL ORDER BY ordinal LIMIT 1", params![p, src], |r| Ok(r.get::<Option<i64>>(0)?))
                        .optional()
                })?
                .flatten()
                .unwrap_or(i64::MAX);
            if first_prompt.as_ref().is_none_or(|(prior, _)| at < *prior) {
                first_prompt = Some((at, title));
            }
        }
        if source == current {
            detail = parser.details;
            assignment = parser.assignment;
        }
    }
    reading.publish(publication, &mut tx)?;
    for (hour, (lo, hi)) in activity {
        tx.execute(
            "INSERT INTO ah_chat_activity VALUES(?1,?2,?3,?4)",
            params![publication, hour, lo, hi],
        )?;
    }
    if let Some(session) = &elected.cowork {
        detail["cowork"] = json!({"session":session.key,"folders":session.folders,"cwd":folder});
    }
    if let Some(call) = &elected.launch_call {
        detail["launchCallId"] = json!(call);
    }
    let first_prompt = first_prompt.map(|(_, title)| title).or(assignment);
    let title_source = if native_title.is_some() {
        "tool"
    } else if first_prompt.is_some() {
        "firstPrompt"
    } else {
        "unknown"
    };
    let title =
        native_title.or_else(|| first_prompt.map(|title| title.chars().take(160).collect()));
    let bytes = members.iter().map(|m| m.bytes as i64).sum::<i64>();
    let saved = members.iter().map(|m| m.observation.captured_at).max();
    let missing = members.iter().all(|m| m.observation.missing_since.is_some());
    let root = elected.parent_id.is_none()
        && elected.relation.parent_native_id.is_none()
        && elected.relation.parent_path.is_none();
    own.clock_ms = crate::insights::work::elapsed(own_spans);
    own.conversations = 1;
    own.usage_conversations = i64::from(own.tokens.is_some());
    let branch_children = elected.relation.subagent_heads.len() as i64;
    if branch_children > 0 {
        detail["branchChildren"] = json!(branch_children);
    }
    let totals = serde_json::to_string(&own).map_err(operation)?;
    if let Some(path) = folder.as_deref().filter(|p| !p.is_empty()) {
        tx.execute("INSERT OR IGNORE INTO ah_project_paths VALUES(?1)", params![path])?;
    }
    tx.execute(
        "INSERT INTO ah_chat_summary(publication,id,root,parent,harness,folder,title,title_source,started,last_activity,missing,bytes,saved,own,totals,recent_key,start_key,agent_key,tokens_key,turns_key,detail,messages,turns,agent_ms,tokens_total,has_edits,has_pr,project_id,children)
        VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,(SELECT project FROM ah_project_folder WHERE path=?6),?27)",
        params![
            publication,
            id,
            i64::from(root),
            elected.parent_id.as_deref(),
            harness,
            folder,
            title,
            title_source,
            started,
            last,
            i64::from(missing),
            bytes,
            saved,
            totals,
            order_key(last, id),
            order_key(started, id),
            order_key(own.clock_ms, id),
            order_key(own.tokens.map(Tokens::total), id),
            order_key(Some(own.turns), id),
            detail.to_string(),
            own.messages,
            own.turns,
            own.agent_ms,
            own.tokens.map(Tokens::total),
            i64::from(!own.edited_files.is_empty()),
            i64::from(!own.pull_requests.is_empty()),
            branch_children
        ],
    )?;
    tx.execute("UPDATE ah_chat_summary SET insight_first_usage=(SELECT min(first_usage) FROM ah_insight_page WHERE publication=?1),insight_first=(SELECT min(lo) FROM ah_insight_page WHERE publication=?1),
        insight_last=(SELECT max(hi) FROM ah_insight_page WHERE publication=?1) WHERE publication=?1", params![publication])?;
    tx.flush()?;
    Ok(())
}

pub(crate) fn switch_summaries(tx: &Session<'_>) -> Result<()> {
    crate::insights::work::switching(tx)?;
    tx.execute(
        "INSERT OR IGNORE INTO ah_search_dirty SELECT conversation FROM ah_reader_build",
        (),
    )?;
    if !tx.query_one("SELECT EXISTS(SELECT 1 FROM ah_reader_build)", (), |r| {
        Ok(r.get::<i64>(0)? != 0)
    })? {
        return Ok(());
    }
    tx.execute("UPDATE ah_chat_clock SET publication=publication+1 WHERE id=1", ())?;
    tx.execute("INSERT INTO ah_meta(key,value) SELECT 'cowork_epoch','1' WHERE EXISTS(
        SELECT 1 FROM ah_reader_build b CROSS JOIN ah_chat_summary s ON s.id=b.conversation
        WHERE (s.live=1 OR s.publication=b.publication) AND json_extract(s.detail,'$.cowork') IS NOT NULL)
        ON CONFLICT(key) DO UPDATE SET value=CAST(value AS INTEGER)+1",())?;
    tx.execute("INSERT OR IGNORE INTO ah_project_dirty SELECT s.folder FROM ah_reader_build b CROSS JOIN ah_chat_summary s ON s.id=b.conversation
        WHERE s.folder IS NOT NULL AND (s.live=1 OR s.publication=b.publication)",())?;
    let parents=tx.query("SELECT DISTINCT s.parent FROM ah_reader_build b CROSS JOIN ah_chat_summary s ON s.id=b.conversation WHERE s.parent IS NOT NULL AND (s.live=1 OR s.publication=b.publication)",(),|r|Ok(r.get::<String>(0)?))?;
    {
        let mut select = tx.prepare("SELECT conversation,publication FROM ah_reader_build")?;
        let mut rows = select.query(())?;
        while let Some(r) = rows.next()? {
            let id: String = r.get(0)?;
            let next: String = r.get(1)?;
            let old = tx.query(
                "SELECT publication FROM ah_chat_summary WHERE id=?1 AND live=1",
                [id],
                |r| Ok(r.get::<String>(0)?),
            )?;
            for publication in old {
                tx.execute(
                    "UPDATE ah_chat_summary SET live=0 WHERE publication=?1",
                    [publication],
                )?;
            }
            tx.execute("UPDATE ah_chat_summary SET live=1 WHERE publication=?1", [next])?;
        }
    }
    super::subagents::apply_launch_details(tx)?;
    let mut roots: BTreeSet<String> = parents.into_iter().collect();
    roots.extend(tx.query("SELECT b.conversation FROM ah_reader_build b WHERE EXISTS(SELECT 1 FROM ah_chat_summary c WHERE c.live=1 AND c.parent=b.conversation)",(),|r|Ok(r.get::<String>(0)?))?);
    let mut affected = BTreeSet::new();
    for id in roots {
        let mut current = Some(id);
        while let Some(id) = current {
            if !affected.insert(id.clone()) {
                break;
            }
            current = tx
                .query_one("SELECT parent FROM ah_chat_summary WHERE live=1 AND id=?1", [id], |r| {
                    Ok(r.get::<Option<String>>(0)?)
                })
                .optional()?
                .flatten();
        }
    }
    for id in affected {
        crate::projects::rollups::dirty_conversation(tx, &id)?;
        let mut total = Totals::default();
        let mut children = 0;
        let mut branch_children = 0_i64;
        let mut own_time = None;
        let mut own_clock = None;
        let mut is_root = false;
        let family = super::family::members(tx, vec![id.clone()])?;
        for page in super::family::pages(&family) {
            tx.for_each(
                "SELECT s.id,s.own,s.root,coalesce(json_extract(s.detail,'$.branchChildren'),0)
                FROM json_each(?1) m CROSS JOIN ah_chat_summary s INDEXED BY ah_chat_id ON s.id=CAST(m.value AS TEXT) AND s.live=1",
                [page?],
                |r| {
                    branch_children += r.get::<i64>(3)?;
                    let mut facts: Totals =
                        serde_json::from_str(&r.get::<String>(1)?).map_err(operation)?;
                    if r.get::<String>(0)? == id {
                        own_time = facts.agent_ms;
                        own_clock = facts.clock_ms;
                        is_root = r.get::<i64>(2)? != 0;
                    } else {
                        children += 1;
                        facts.messages = 0;
                        facts.turns = 0;
                        facts.recorded_turns = 0;
                        facts.derived_turns = 0;
                        facts.unknown_duration_turns = 0;
                    }
                    total.merge(&facts);
                    Ok(())
                },
            )?;
        }
        if !is_root {
            total.agent_ms = own_time;
        }
        total.clock_ms = if is_root && children > 0 {
            match total.agent_ms {
                Some(ms) if ms > 0 => Some(crate::insights::work::family_elapsed(tx, &family)?),
                zero_or_unknown => zero_or_unknown,
            }
        } else {
            own_clock
        };
        tx.execute(
            "UPDATE ah_chat_summary SET totals=?1,children=?2,tokens_key=?3,tokens_total=?5,has_edits=?6,has_pr=?7,agent_ms=?8,agent_key=?9 WHERE id=?4 AND live=1",
            params![
                serde_json::to_string(&total).map_err(operation)?,
                children+branch_children,
                order_key(total.tokens.map(Tokens::total), &id),
                id.as_str(),total.tokens.map(Tokens::total),i64::from(!total.edited_files.is_empty()),i64::from(!total.pull_requests.is_empty()),
                total.agent_ms, order_key(total.clock_ms, &id)
            ],
        )?;
    }
    Ok(())
}
