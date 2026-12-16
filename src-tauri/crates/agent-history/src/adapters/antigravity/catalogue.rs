//! Responsibilities: join retained summaries and annotations to their cascade and report malformed catalogues.
//! Not responsible for: opening producer files or resolving cross-conversation links.

use super::{proto::*, *};
use std::{
    collections::{BTreeMap, HashMap},
    io::{BufReader, Read},
};
use vault_store::{Db, OptionalRow, params};

#[derive(Default)]
pub(crate) struct Catalogues {
    sessions: BTreeMap<String, HashMap<String, SessionMetadata>>,
    damaged: Vec<(String, String)>,
}

pub(super) fn trajectory(session: &mut SessionMetadata, m: TrajectoryMetadata) {
    if let Some(parent) = nonempty(m.parent).filter(|id| id != &session.native_id) {
        session.parent_session_id = Some(parent);
    }
    if let Some(t) = m.created.and_then(|t| t.millis()) {
        session.created_at = Some(t);
    }
    for uri in m.workspaces.into_iter().map(|w| w.uri).chain(m.workspace_uris) {
        add_workspace(session, &uri);
    }
}

fn add_workspace(session: &mut SessionMetadata, uri: &str) {
    let Some(folder) = folder_path(uri) else { return };
    if session.project_path.is_none() {
        session.project_path = Some(folder);
    } else if session.project_path.as_ref() != Some(&folder)
        && !session.additional_project_paths.contains(&folder)
    {
        session.additional_project_paths.push(folder);
    }
}

fn folder_path(uri: &str) -> Option<String> {
    if uri.is_empty() {
        return None;
    }
    let Ok(url) = url::Url::parse(uri) else { return Some(uri.to_owned()) };
    if url.scheme() != "file" || url.host_str().is_some_and(|host| host != "localhost") {
        // Preserve the recorded primary workspace even when it has no local filesystem path.
        return Some(uri.to_owned());
    }
    // Workspaces belong to the producing machine, including after a cross-platform move.
    let path = percent_encoding::percent_decode_str(url.path()).decode_utf8().ok()?;
    if let Some(drive) = path.strip_prefix('/')
        && drive.as_bytes().get(1) == Some(&b':')
    {
        Some(drive.replace('/', "\\"))
    } else {
        Some(path.into_owned())
    }
}

pub(crate) fn is_catalogue(path: &str) -> bool {
    matches!(
        path,
        "conversation_summaries.db" | "agyhub_summaries_proto.pb" | "jetbox_summaries_proto.pb"
    )
}

fn apply_summary(session: &mut SessionMetadata, summary: Summary) {
    session.title = summary
        .annotations
        .and_then(|a| nonempty(a.title))
        .or_else(|| session.title.take())
        .or_else(|| nonempty(summary.title));
    session.reported_step_count = Some(summary.steps.into());
    session.created_at = summary.created.and_then(|t| t.millis());
    session.updated_at = summary.updated.and_then(|t| t.millis()).or(session.updated_at);
    let mut metadata = summary.trajectory.unwrap_or_default();
    if metadata.workspaces.is_empty() {
        metadata.workspaces = summary.workspaces;
    }
    if metadata.parent.is_empty() {
        metadata.parent = session.parent_session_id.take().unwrap_or_default();
    }
    trajectory(session, metadata);
    session.forked_from_session_id =
        nonempty(summary.fork_parent).filter(|id| id != &session.native_id);
    if summary.source == 17 {
        session.origin = "cli".into();
    }
}

fn catalogue(
    archive: &crate::Archive,
    revision: i64,
    path: &str,
    job: &crate::read_model::JobControl,
) -> Result<Option<HashMap<String, SessionMetadata>>> {
    let mut sessions = HashMap::new();
    let mut reader = BufReader::new(archive.raw_reader(revision)?.with_scan_control(job));
    if path.ends_with(".pb") {
        while !reader.fill_buf()?.is_empty() {
            let Some(tag) = varint(&mut reader)? else { return Ok(None) };
            if tag == 0 || tag & 7 != 2 {
                return Ok(None);
            }
            let Some(length) = varint(&mut reader)? else { return Ok(None) };
            let mut entry = (&mut reader).take(length);
            if tag == 10 {
                if length > ParseContext::default().max_record_bytes as u64 {
                    return Ok(None);
                }
                let mut data = Vec::new();
                entry.read_to_end(&mut data)?;
                let Ok(SummaryEntry { id, summary: Some(summary) }) =
                    SummaryEntry::decode(data.as_slice())
                else {
                    return Ok(None);
                };
                if !discovery::uuid(&id) {
                    return Ok(None);
                }
                let mut session = SessionMetadata { native_id: id.clone(), ..Default::default() };
                apply_summary(&mut session, summary);
                sessions.insert(id, session);
            } else {
                std::io::copy(&mut entry, &mut std::io::sink())?;
            }
            if entry.limit() != 0 {
                return Ok(None);
            }
        }
        return Ok(Some(sessions));
    }
    let mut valid = true;
    let suffix = sqlite_transcript::rows(&mut reader, &ParseContext::default(), |item| {
        let row = match item {
            sqlite_transcript::TableRow::Data(row) if row.table == "conversation_summaries" => row,
            sqlite_transcript::TableRow::Unread { table, code, .. }
                if table == "conversation_summaries" || code != "record_too_large" =>
            {
                valid = false;
                return Ok(());
            }
            _ => return Ok(()),
        };
        let text =
            |key| row.value(key).and_then(|v| v.as_str().map(str::to_owned)).and_then(nonempty);
        let Some(id) = text("conversation_id").filter(|id| discovery::uuid(id)) else {
            valid = false;
            return Ok(());
        };
        let mut session = SessionMetadata {
            native_id: id.clone(),
            title: text("title"),
            parent_session_id: text("parent_conversation_id"),
            reported_step_count: row.value("step_count").and_then(|v| v["value"].as_u64()),
            updated_at: text("last_modified_time")
                .and_then(|t| chrono::DateTime::parse_from_rfc3339(&t.replace(' ', "T")).ok())
                .map(|v| v.timestamp_millis()),
            ..Default::default()
        };
        if text("source").as_deref() == Some("CORTEX_TRAJECTORY_SOURCE_CLI") {
            session.origin = "cli".into();
        }
        if let Some(cell) = row.value("raw_summary")
            && cell["type"] != "null"
        {
            let Some(summary) =
                sqlite_transcript::blob(&cell).and_then(|b| Summary::decode(b.as_slice()).ok())
            else {
                valid = false;
                return Ok(());
            };
            apply_summary(&mut session, summary);
        }
        if session.project_path.is_none()
            && let Some(uris) =
                text("workspace_uris").and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        {
            for uri in uris {
                add_workspace(&mut session, &uri);
            }
        }
        sessions.insert(id, session);
        Ok(())
    })?;
    Ok((valid && suffix.is_none()).then_some(sessions))
}

/// EOF within a varint is a truncated native map. An actual read failure still propagates.
fn varint(reader: &mut impl BufRead) -> std::io::Result<Option<u64>> {
    let mut bytes = [0; 10];
    for n in 0..bytes.len() {
        let Some(&b) = reader.fill_buf()?.first() else { return Ok(None) };
        reader.consume(1);
        bytes[n] = b;
        if b < 128 {
            return Ok(prost::encoding::decode_varint(&mut &bytes[..=n]).ok());
        }
    }
    Ok(None)
}

/// The annotation writer can put several fields on one line and escape quotes inside a title.
fn annotation_title(bytes: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(bytes).ok()?;
    let re = std::sync::LazyLock::force(&TITLE);
    let quoted = re.captures(s)?.get(1)?.as_str();
    serde_json::from_str::<String>(quoted).ok().and_then(nonempty)
}
static TITLE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r#"(?m)(?:^|\s)title\s*:\s*("(?:[^"\\]|\\.)*")"#).unwrap()
});

fn with_catalogues<T>(
    archive: &crate::Archive,
    job: &crate::read_model::JobControl,
    visit: impl FnOnce(&Catalogues) -> T,
) -> Result<T> {
    let mut cache = archive
        .antigravity_catalogues
        .lock()
        .map_err(|_| crate::Error::Integrity("catalogue lock".into()))?;
    if cache.is_none() {
        let sources=archive.store.read(Db::AgentHistoryEvidence,|db|{
            db.query(
                "SELECT root,relative_path,latest_revision_id FROM ah_sources
                 WHERE harness='antigravity' AND latest_revision_id IS NOT NULL
                 AND relative_path IN ('conversation_summaries.db','agyhub_summaries_proto.pb','jetbox_summaries_proto.pb')
                 ORDER BY root,relative_path='conversation_summaries.db' DESC",(),
                |r|Ok((r.get::<String>(0)?,r.get::<String>(1)?,r.get::<i64>(2)?)))
        })?;
        let mut catalogs = Catalogues::default();
        for (root, name, revision) in sources {
            if let Some(entries) = catalogue(archive, revision, &name, job)? {
                let dest = catalogs.sessions.entry(root).or_default();
                for (id, session) in entries {
                    dest.entry(id).or_insert(session);
                }
            } else {
                catalogs.damaged.push((root, name));
            }
        }
        *cache = Some(catalogs);
    }
    Ok(visit(cache.as_ref().expect("loaded above")))
}

pub(crate) fn damaged(
    archive: &crate::Archive,
    job: &crate::read_model::JobControl,
) -> Result<Vec<(String, String)>> {
    with_catalogues(archive, job, |catalogs| catalogs.damaged.clone())
}

pub(crate) fn supplemental(
    archive: &crate::Archive,
    root: &str,
    id: &str,
    ext: &str,
    job: &crate::read_model::JobControl,
) -> Result<SessionMetadata> {
    let (mut s, roots) = with_catalogues(archive, job, |catalogs| {
        let catalogs = &catalogs.sessions;
        let session = catalogs
            .get(root)
            .and_then(|c| c.get(id))
            .or_else(|| catalogs.values().find_map(|c| c.get(id)))
            .cloned()
            .unwrap_or_else(|| SessionMetadata { native_id: id.to_owned(), ..Default::default() });
        let roots = std::iter::once(root.to_owned())
            .chain(catalogs.keys().filter(|r| r.as_str() != root).cloned())
            .collect::<Vec<_>>();
        (session, roots)
    })?;
    let annotation = format!("annotations/{id}.pbtxt");
    let revision = archive.store.read(Db::AgentHistoryEvidence, move |db| {
        for root in roots {
            let revision = db
                .query_one(
                    "SELECT latest_revision_id FROM ah_sources WHERE harness='antigravity'
                 AND root=?1 AND relative_path=?2 AND latest_revision_id IS NOT NULL",
                    params![root, annotation.as_str()],
                    |row| Ok(row.get::<i64>(0)?),
                )
                .optional()?;
            if revision.is_some() {
                return Ok(revision);
            }
        }
        Ok(None)
    })?;
    if let Some(revision) = revision {
        let mut data = Vec::new();
        archive.raw_reader(revision)?.take(1024 * 1024).read_to_end(&mut data)?;
        s.title = annotation_title(&data).or(s.title);
    }
    if s.origin == "unknown" {
        s.origin = match (origin(root), ext) {
            ("app", "pb") => "unknown",
            (v, _) => v,
        }
        .into();
    }
    Ok(s)
}

pub(crate) fn enrich(report: &mut ParseReport, supplemental: Option<&SessionMetadata>) {
    let (Some(s), Some(fallback)) = (&mut report.session, supplemental) else { return };
    s.title = fallback.title.clone().or(s.title.take());
    s.created_at = s.created_at.or(fallback.created_at);
    s.updated_at = s.updated_at.or(fallback.updated_at);
    if s.project_path.is_none() {
        s.project_path.clone_from(&fallback.project_path);
        s.additional_project_paths.clone_from(&fallback.additional_project_paths);
    }
    s.parent_session_id = s.parent_session_id.take().or_else(|| fallback.parent_session_id.clone());
    s.forked_from_session_id =
        s.forked_from_session_id.take().or_else(|| fallback.forked_from_session_id.clone());
    s.reported_step_count = fallback.reported_step_count;
    if s.origin == "unknown" {
        s.origin.clone_from(&fallback.origin);
    }
}
