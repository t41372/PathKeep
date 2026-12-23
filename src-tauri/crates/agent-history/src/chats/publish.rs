//! Materialize list keys, native turn intervals and operation annotations while
//! the new reader publication is private. The head switch makes them visible.
mod native;
mod reduce;
use super::facts::{Interpreter, Sender, Tokens, Totals, Turn};
use super::inserts::Inserts;
use crate::{
    query::operation,
    read_model::publication::{
        SourceMember,
        copies::Ownership,
        fact_pages::{self, VersionInput},
        versioned::{self, ACTIVITY, OPERATION, RESPONSE, TURN, VARIANT},
    },
};
use vault_store::Value;

/// What the reducer writes in full for every version; `Inserts::finish` ends the rows of the
/// version replaced that it did not write again. Prompts come from `seal_build`.
pub(crate) const REDUCED: &[&versioned::Table] = &[
    &versioned::TURN,
    &versioned::RESPONSE,
    &versioned::ATTACHMENT,
    &versioned::CALL,
    &versioned::ACTIVITY,
    &versioned::NOTICE,
    &versioned::VARIANT,
    &versioned::MIRROR,
    &versioned::EXTRA,
    &versioned::OPERATION,
];

pub(crate) use native::NativeSummary;
use serde_json::json;
use std::collections::BTreeSet;
use vault_store::{OptionalRow, Result, Session, params};

pub(super) fn order_key(value: Option<i64>, id: &str) -> String {
    match value {
        Some(n) => format!("1{:016x}/{id}", (n as u64) ^ (1 << 63)),
        None => format!("0/{id}"),
    }
}
#[derive(Default)]
struct PromptTitle {
    tokens: Option<Tokens>,
    first_time: Option<i64>,
    title: Option<String>,
}
fn turn(
    tx: &mut Inserts<'_, '_>,
    source: &str,
    t: Turn,
    total: &mut Totals,
    first: &mut PromptTitle,
) -> Result<()> {
    if first.first_time.is_none() && t.prompt.is_some() {
        first.first_time = Some(t.started_at.unwrap_or(i64::MAX));
    }
    if first.title.is_none() {
        first.title = t.prompt.as_ref().filter(|text| !text.trim().is_empty()).cloned();
    }
    total.merge(&t.facts);
    for response in t.responses.values() {
        first.tokens.get_or_insert_with(Tokens::default).add(response.tokens);
        tx.put(
            &RESPONSE,
            vec![source.into(), response.ordinal.into()],
            vec![t.ordinal.into(), serde_json::to_string(response).map_err(operation)?.into()],
        )?;
    }
    tx.put(
        &TURN,
        vec![source.into(), t.ordinal.into()],
        vec![
            t.last_ordinal.into(),
            t.started_at.into(),
            t.ended_at.into(),
            t.footer_ordinal.into(),
            t.wire().to_string().into(),
        ],
    )?;
    Ok(())
}
/// Operations alone stay the bare array they always were. A message also says
/// who sent it: `{"sender", "operations"?}`.
fn annotate_row(
    tx: &mut Inserts<'_, '_>,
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
    tx.put(&OPERATION, vec![source.into(), ordinal.into()], vec![facts.to_string().into()])?;
    Ok(())
}

/// A singleton prepared by membership already supplies both inputs that queued
/// publication normally obtains from its private member rows.
pub(crate) struct SummaryMember {
    pub descriptor: SourceMember,
    pub version: VersionInput,
}

pub(crate) fn stage_summary(
    archive: crate::read_model::publication::ModelIo<'_, '_>,
    id: &str,
    publication: &str,
    current: &str,
    cancel: &vault_store::CancelToken,
    singleton: Option<SummaryMember>,
) -> crate::Result<()> {
    let (p, key) = (publication.to_owned(), current.to_owned());
    let (harness, folder, native_title, started, last, origin) = archive.read(move |tx| {
        tx.query_one(
            "SELECT harness,project_path,title,created_at,updated_at,origin FROM ah_sessions WHERE id=?1",
            [key],
            |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<Option<String>>(1)?,
                    r.get::<Option<String>>(2)?,
                    r.get::<Option<i64>>(3)?,
                    r.get::<Option<i64>>(4)?,
                    r.get::<String>(5)?,
                ))
            },
        )
    })?;
    let (members, mut prepared) = match singleton {
        Some(member) => (vec![member.descriptor], Some(member.version)),
        None => (
            archive.read(move |tx| {
                tx.query(
                    "SELECT descriptor FROM ah_reader_member WHERE publication=?1 ORDER BY source",
                    [p],
                    |r| {
                        serde_json::from_str::<SourceMember>(&r.get::<String>(0)?)
                            .map_err(operation)
                    },
                )
            })?,
            None,
        ),
    };
    let classified = crate::adapters::interpretation::supported(harness.parse()?);
    let mut tx = Inserts::new(archive).versioned(versioned::Writer::new(publication, REDUCED));
    let elected = members.iter().find(|m| m.source_id == current).expect("elected membership");
    let mut summary = reduce::Summary::new(started, last);
    for m in &members {
        // A superseded DeepSeek generation and a byte-identical copy contribute no new work.
        let contributes = (harness != "deepseek" || m.source_id == current) && m.copy_of.is_none();
        if m.awaiting_rebuild {
            continue;
        }
        let source = m.source_id.as_str();
        let (p, src) = (publication.to_owned(), source.to_owned());
        let member = m.clone();
        let version = prepared.take();
        let (input, initial) = archive.read(move |tx| {
            let input = match version {
                Some(input) => input,
                None => VersionInput::member(tx, &p, &src)?,
            };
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
                    tx.put(
                        &VARIANT,
                        vec![source.into(), n.into()],
                        vec![id.into(), parent.into(), tip.into()],
                    )
                },
                cancel,
            )?;
        }
        let ownership = Ownership::resolve(archive, m, &input, cancel)?;
        let workers = if harness == "devin" && !m.relation.subagent_heads.is_empty() {
            Some(input.workers(archive.archive()?, &m.relation.subagent_heads, cancel)?)
        } else {
            None
        };
        summary.member(
            reduce::Member {
                harness: &harness,
                source,
                current,
                publication,
                child: m.parent_id.is_some()
                    || m.relation.parent_native_id.is_some()
                    || m.relation.parent_path.is_some(),
                scheduled: m.cowork.as_ref().is_some_and(|s| s.scheduled),
                contributes,
                classified,
                initial,
                ownership: &ownership,
                workers: workers.as_ref(),
            },
            &mut tx,
            |visit| input.visit(archive, 0..input.records, Some(&ownership), true, cancel, visit),
        )?;
    }
    let reduced = finish_rows(summary, &mut tx, publication)?;
    finish_summary(
        &mut tx,
        reduced,
        publication,
        id,
        Header { harness, folder, native_title, origin },
        &members,
        elected,
    )?;
    tx.finish()?;
    Ok(())
}

struct Reduced {
    own: Totals,
    branch: Option<Totals>,
    first_prompt: Option<String>,
    detail: serde_json::Value,
    started: Option<i64>,
    last: Option<i64>,
}
fn finish_rows(
    summary: reduce::Summary,
    tx: &mut Inserts<'_, '_>,
    publication: &str,
) -> crate::Result<Reduced> {
    let reduce::Summary {
        mut own,
        own_spans,
        branch,
        activity,
        first_prompt,
        detail,
        assignment,
        reading,
        started,
        last,
        ..
    } = summary;
    reading.publish(publication, tx)?;
    for (hour, (lo, hi)) in activity {
        tx.put(&ACTIVITY, vec![hour.into()], vec![lo.into(), hi.into()])?;
    }

    own.clock_ms = crate::insights::work::elapsed(own_spans);
    own.conversations = 1;
    own.usage_conversations = i64::from(own.tokens.is_some());
    Ok(Reduced {
        own,
        branch,
        first_prompt: first_prompt.map(|(_, title)| title).or(assignment),
        detail,
        started,
        last,
    })
}

struct Header {
    origin: String,
    harness: String,
    folder: Option<String>,
    native_title: Option<String>,
}
fn finish_summary(
    tx: &mut Inserts<'_, '_>,
    reduced: Reduced,
    publication: &str,
    id: &str,
    header: Header,
    members: &[SourceMember],
    elected: &SourceMember,
) -> crate::Result<()> {
    let Header { harness, folder, native_title, origin } = header;
    let Reduced { own, branch, first_prompt, mut detail, started, last } = reduced;
    if harness == "claude-code" {
        detail["origin"] = json!(origin);
    }
    if let Some(session) = &elected.cowork {
        detail["cowork"] = json!({"session":session.key,"folders":session.folders,"cwd":folder});
    }
    if let Some(call) = &elected.launch_call {
        detail["launchCallId"] = json!(call);
    }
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
    let branch_children = elected.relation.subagent_heads.len() as i64;
    if branch_children > 0 {
        detail["branchChildren"] = json!(branch_children);
    }
    // What the workers inside the conversation did, for the family totals to add like a child's.
    if let Some(branch) = &branch {
        detail["branchWork"] = serde_json::to_value(branch).map_err(operation)?;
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
    tx.execute(crate::read_model::pinned::INSIGHT_SPAN, params![publication])?;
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
    // A conversation with children, or with workers Devin keeps inside it, gets totals of its own.
    roots.extend(tx.query("SELECT b.conversation FROM ah_reader_build b WHERE EXISTS(SELECT 1 FROM ah_chat_summary c WHERE c.live=1 AND c.parent=b.conversation)
        OR EXISTS(SELECT 1 FROM ah_chat_summary s INDEXED BY ah_chat_id WHERE s.id=b.conversation AND s.live=1 AND json_extract(s.detail,'$.branchWork') IS NOT NULL)",(),|r|Ok(r.get::<String>(0)?))?);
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
        let mut branch_work = false;
        let family = super::family::members(tx, vec![id.clone()])?;
        let as_child = |facts: &mut Totals| {
            facts.messages = 0;
            facts.turns = 0;
            facts.recorded_turns = 0;
            facts.derived_turns = 0;
            facts.unknown_duration_turns = 0;
        };
        for page in super::family::pages(&family) {
            tx.for_each(
                "SELECT s.id,s.own,s.root,coalesce(json_extract(s.detail,'$.branchChildren'),0),json_extract(s.detail,'$.branchWork')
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
                        as_child(&mut facts);
                    }
                    total.merge(&facts);
                    if let Some(branch) = r.get::<Option<String>>(4)? {
                        let mut work: Totals = serde_json::from_str(&branch).map_err(operation)?;
                        as_child(&mut work);
                        total.merge(&work);
                        branch_work = true;
                    }
                    Ok(())
                },
            )?;
        }
        if !is_root {
            total.agent_ms = own_time;
        }
        total.clock_ms = if is_root && (children > 0 || branch_work) {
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
