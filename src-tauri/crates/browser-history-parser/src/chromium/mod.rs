//! Chromium history parser.
//!
//! This module reads already-staged Chromium `History` and `Favicons`
//! databases. It deliberately avoids browser discovery and live-file copying;
//! those concerns belong to higher layers.

use crate::{
    error::ParseError,
    observation::{capability_snapshot, capture_native_row, inspect_schema},
    types::{
        CapabilityCoverage, ChromiumHistory, ChromiumReadCursor, ContextEvidence,
        DatabaseInspection, EngagementEvidence, HistoryBatchConsumer, HistoryDatabaseSet,
        NavigationEvidence, ParsedDownload, ParsedFavicon, ParsedSearchTerm, ParsedUrl,
        ParsedVisit, ParserWarning, SearchEvidence, SourceEvidenceChunk, StreamHistoryError,
        StreamedHistory, TypedEvidenceBatch,
    },
};
use chrono::{TimeZone, Utc};
use rusqlite::{Connection, OpenFlags, Row, params};
use std::convert::Infallible;
use std::path::Path;

const CHROME_UNIX_EPOCH_OFFSET_MICROS: i64 = 11_644_473_600_000_000;

#[derive(Debug, Default)]
struct ChromiumHistoryCollector {
    urls: Vec<ParsedUrl>,
    visits: Vec<ParsedVisit>,
    downloads: Vec<ParsedDownload>,
    search_terms: Vec<ParsedSearchTerm>,
    favicons: Vec<ParsedFavicon>,
}

impl HistoryBatchConsumer for ChromiumHistoryCollector {
    type Error = Infallible;

    fn urls(&mut self, batch: Vec<ParsedUrl>) -> Result<(), Self::Error> {
        self.urls.extend(batch);
        Ok(())
    }

    fn visits(&mut self, batch: Vec<ParsedVisit>) -> Result<(), Self::Error> {
        self.visits.extend(batch);
        Ok(())
    }

    fn downloads(&mut self, batch: Vec<ParsedDownload>) -> Result<(), Self::Error> {
        self.downloads.extend(batch);
        Ok(())
    }

    fn search_terms(&mut self, batch: Vec<ParsedSearchTerm>) -> Result<(), Self::Error> {
        self.search_terms.extend(batch);
        Ok(())
    }

    fn favicons(&mut self, batch: Vec<ParsedFavicon>) -> Result<(), Self::Error> {
        self.favicons.extend(batch);
        Ok(())
    }
}

#[derive(Debug, Default)]
struct VisitCapabilityStats {
    total_visits: usize,
    from_visit_count: usize,
    external_referrer_count: usize,
    visit_duration_count: usize,
    sync_state_count: usize,
    search_evidence_count: usize,
    engagement_evidence_count: usize,
}

/// Keep the canonical columns at fixed positions. Remaining source columns follow under
/// their original names so an unfamiliar Chromium column still reaches native evidence.
const OPTIONAL_VISIT_COLUMNS: &[(&str, &str)] = &[
    ("from_visit", "nav.from_visit"),
    ("transition", "nav.transition"),
    ("visit_duration", "engagement.visit_duration_ms"),
    ("is_known_to_sync", "context.sync_state"),
    ("visited_link_id", "context.visited_link_id"),
    ("external_referrer_url", "nav.external_referrer"),
    ("app_id", "context.app_id"),
    ("opener_visit", "nav.opener_visit"),
];

fn visit_projection(schema: &crate::SchemaObservation) -> (String, &'static str) {
    let visits = schema.tables.iter().find(|t| t.name == "visits").expect("required visit table");
    let mut columns = vec![
        "visits.id, visits.url, urls.url AS page_url, urls.title AS page_title, visits.visit_time"
            .to_owned(),
    ];
    for &(name, _) in OPTIONAL_VISIT_COLUMNS {
        columns.push(if visits.columns.iter().any(|column| column.name == name) {
            format!("visits.{name}")
        } else {
            format!("NULL AS {name}")
        });
    }
    for column in &visits.columns {
        let name = column.name.as_str();
        if !matches!(name, "id" | "url" | "visit_time")
            && !OPTIONAL_VISIT_COLUMNS.iter().any(|(known, _)| *known == name)
        {
            columns.push(format!("visits.{}", crate::observation::quoted_identifier(name)));
        }
    }
    let supported = schema.tables.iter().any(|t| {
        t.name == "visit_source"
            && ["id", "source"].iter().all(|name| t.columns.iter().any(|c| c.name == *name))
    });
    let join = if supported {
        // Chromium omits SOURCE_BROWSED (1) from this sparse table.
        columns.push(
            "CASE WHEN visit_source.id IS NULL THEN 1 ELSE visit_source.source END AS visit_source"
                .into(),
        );
        "LEFT JOIN visit_source ON visit_source.id=visits.id"
    } else {
        columns.push("NULL AS visit_source".into());
        ""
    };
    (columns.join(", "), join)
}

fn ingest_visits_sql(columns: &str, join: &str, window: crate::VisitWindow) -> String {
    crate::visit_query::visits_with_join(
        crate::native_visits::VisitTable::Chromium,
        columns,
        join,
        window,
    )
}
/// Incremental download ingest query used by the archive pipeline.
pub const DOWNLOADS_SQL: &str =
    "SELECT id, guid, current_path, target_path, start_time, received_bytes, total_bytes, state,
            mime_type, original_mime_type
     FROM downloads
     WHERE id > ?1
     ORDER BY id ASC";
/// Incremental keyword-search-term query used by the archive pipeline.
pub const SEARCH_TERMS_SQL: &str =
    "SELECT keyword_id, url_id, term, normalized_term, urls.last_visit_time, urls.url
     FROM keyword_search_terms JOIN urls ON urls.id = keyword_search_terms.url_id
     WHERE urls.last_visit_time >= ?1 ORDER BY urls.last_visit_time, urls.id, keyword_id";
/// Incremental favicons query used by the archive pipeline.
pub const FAVICONS_SQL: &str = "SELECT icon_mapping.page_url, favicons.url, favicons.icon_type,
            IFNULL(favicon_bitmaps.width, 0), IFNULL(favicon_bitmaps.height, 0),
            IFNULL(favicon_bitmaps.last_updated, 0), favicon_bitmaps.image_data
     FROM icon_mapping
     JOIN favicons ON favicons.id = icon_mapping.icon_id
     LEFT JOIN favicon_bitmaps ON favicon_bitmaps.icon_id = favicons.id
     WHERE IFNULL(favicon_bitmaps.last_updated, 0) >= ?1
     ORDER BY IFNULL(favicon_bitmaps.last_updated, 0) ASC";

/// Inspects a staged Chromium source and reports table coverage/warnings.
pub fn inspect_history(source: &HistoryDatabaseSet) -> Result<DatabaseInspection, ParseError> {
    let connection = open_readonly(&source.history_path)?;
    let mut statement = connection.prepare(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )?;
    let table_names = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut warnings = Vec::new();
    for table_name in ["urls", "visits"] {
        if !table_names.iter().any(|existing| existing == table_name) {
            warnings.push(ParserWarning {
                code: "missing-table".to_string(),
                message: format!("required Chromium table `{table_name}` is missing"),
            });
        }
    }

    Ok(DatabaseInspection { table_names, warnings })
}

/// Parses a staged Chromium source into deterministic parser read models.
pub fn parse_history(
    source: &HistoryDatabaseSet,
    cursor: ChromiumReadCursor,
) -> Result<ChromiumHistory, ParseError> {
    let mut collector = ChromiumHistoryCollector::default();
    let streamed =
        stream_history(source, cursor, 10_000, &mut collector).map_err(|error| match error {
            StreamHistoryError::Parse(error) => error,
            StreamHistoryError::Consumer(never) => match never {},
        })?;
    Ok(ChromiumHistory {
        inspection: streamed.inspection,
        schema_observation: streamed.schema_observation,
        capability_snapshot: streamed.capability_snapshot,
        urls: collector.urls,
        visits: collector.visits,
        downloads: collector.downloads,
        search_terms: collector.search_terms,
        favicons: collector.favicons,
        typed_evidence: streamed.typed_evidence,
        native_entities: streamed.native_entities,
        warnings: streamed.warnings,
    })
}

/// Streams canonical Chromium rows into a caller-provided batch consumer.
///
/// The consumer sees URL/visit/download/search-term/favicon batches as they
/// are parsed, which lets archive ingest start persisting canonical rows before
/// the entire staged source database has been materialized in memory.
pub fn stream_history<C>(
    source: &HistoryDatabaseSet,
    cursor: ChromiumReadCursor,
    chunk_size: usize,
    consumer: &mut C,
) -> Result<StreamedHistory, StreamHistoryError<C::Error>>
where
    C: HistoryBatchConsumer,
{
    let inspection = inspect_history(source)?;
    let schema_observation =
        inspect_schema(&open_readonly(&source.history_path)?, &["urls", "visits"])?;
    validate_required_tables(&inspection)?;

    let history = open_readonly(&source.history_path)?;
    let chunk_size = chunk_size.max(1);
    let mut warnings = inspection.warnings.clone();
    let mut typed_evidence = TypedEvidenceBatch::default();
    let mut native_entities = Vec::new();
    let retain_source_evidence = consumer.retain_source_evidence_in_report();

    stream_url_batches(&history, cursor, chunk_size, consumer, &mut native_entities)?;
    let mut visit_stats = stream_visit_batches(
        &history,
        &schema_observation,
        crate::VisitWindow {
            after_id: cursor.after_visit_id,
            recent_since_ms: cursor.recent_visits_since_ms,
        },
        chunk_size,
        consumer,
        retain_source_evidence,
        &mut typed_evidence,
        &mut native_entities,
    )?;

    if has_table(&inspection, "downloads") {
        stream_download_batches(
            &history,
            cursor.after_download_id,
            chunk_size,
            consumer,
            retain_source_evidence,
            &mut typed_evidence,
            &mut native_entities,
        )?;
    } else {
        warnings.push(ParserWarning {
            code: "missing-table".to_string(),
            message: "optional Chromium table `downloads` is missing".to_string(),
        });
    }

    if has_table(&inspection, "keyword_search_terms") {
        stream_search_term_batches(
            &history,
            cursor.after_search_url_time,
            chunk_size,
            consumer,
            retain_source_evidence,
            &mut typed_evidence,
            &mut native_entities,
            &mut visit_stats,
        )?;
    } else {
        warnings.push(ParserWarning {
            code: "missing-table".to_string(),
            message: "optional Chromium table `keyword_search_terms` is missing".to_string(),
        });
    }

    match &source.favicons_path {
        Some(path) => {
            stream_favicon_batches(path, cursor.after_favicon_last_updated, chunk_size, consumer)?;
        }
        None => warnings.push(ParserWarning {
            code: "missing-source".to_string(),
            message: "favicons database was not provided".to_string(),
        }),
    }

    let mut capability_snapshot = build_capability_snapshot(&inspection, &visit_stats);
    let visits = schema_observation
        .tables
        .iter()
        .find(|t| t.name == "visits")
        .expect("required visit table");
    for &(column, key) in OPTIONAL_VISIT_COLUMNS {
        if !visits.columns.iter().any(|c| c.name == column)
            && !capability_snapshot.items.iter().any(|item| item.key == key)
        {
            capability_snapshot.items.push(CapabilityCoverage {
                key: key.into(),
                available: false,
                total_rows: visit_stats.total_visits,
                ..Default::default()
            });
        }
    }
    Ok(StreamedHistory {
        inspection,
        schema_observation,
        capability_snapshot,
        typed_evidence,
        native_entities,
        warnings,
    })
}

/// Converts Chromium's microsecond timestamp format to Unix milliseconds.
pub fn chrome_time_to_unix_ms(value: i64) -> i64 {
    // Clamp keeps the numeric `*_ms` column and the derived ISO string in
    // agreement for corrupt/far-future source rows (see clamp_unix_millis).
    crate::types::clamp_unix_millis(
        value.saturating_sub(CHROME_UNIX_EPOCH_OFFSET_MICROS).div_euclid(1_000),
    )
}

/// Converts Chromium's microsecond timestamp format to RFC3339.
pub fn chrome_time_to_iso(value: i64) -> String {
    let milliseconds = chrome_time_to_unix_ms(value);
    Utc.timestamp_millis_opt(milliseconds)
        .single()
        .unwrap_or_else(|| Utc.timestamp_opt(0, 0).single().expect("unix epoch"))
        .to_rfc3339()
}

fn open_readonly(path: &Path) -> Result<Connection, ParseError> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|source| ParseError::OpenDatabase { path: path.to_path_buf(), source })
}

fn inspect_connection_tables(connection: &Connection) -> Result<DatabaseInspection, ParseError> {
    let mut statement = connection.prepare(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )?;
    let table_names = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(DatabaseInspection { table_names, warnings: Vec::new() })
}

fn stream_sql<T, E>(result: Result<T, rusqlite::Error>) -> Result<T, StreamHistoryError<E>> {
    result.map_err(ParseError::from).map_err(StreamHistoryError::Parse)
}

fn validate_required_tables(inspection: &DatabaseInspection) -> Result<(), ParseError> {
    for table_name in ["urls", "visits"] {
        if !has_table(inspection, table_name) {
            return Err(ParseError::MissingTable { table: table_name });
        }
    }
    Ok(())
}

fn has_table(inspection: &DatabaseInspection, table_name: &str) -> bool {
    inspection.table_names.iter().any(|existing| existing == table_name)
}

fn flush_source_evidence<C>(
    consumer: &mut C,
    retain_source_evidence: bool,
    typed_evidence: &mut TypedEvidenceBatch,
    native_entities: &mut Vec<crate::types::NativeEntity>,
    chunk: &mut SourceEvidenceChunk,
) -> Result<(), StreamHistoryError<C::Error>>
where
    C: HistoryBatchConsumer,
{
    if chunk.is_empty() {
        return Ok(());
    }

    let chunk = std::mem::take(chunk);
    if retain_source_evidence {
        typed_evidence.search.extend(chunk.typed_evidence.search);
        typed_evidence.navigation.extend(chunk.typed_evidence.navigation);
        typed_evidence.engagement.extend(chunk.typed_evidence.engagement);
        typed_evidence.context.extend(chunk.typed_evidence.context);
        native_entities.extend(chunk.native_entities);
    } else {
        consumer.source_evidence(chunk).map_err(StreamHistoryError::Consumer)?;
    }
    Ok(())
}

fn stream_url_batches<C>(
    connection: &Connection,
    cursor: ChromiumReadCursor,
    chunk_size: usize,
    consumer: &mut C,
    native_entities: &mut Vec<crate::types::NativeEntity>,
) -> Result<(), StreamHistoryError<C::Error>>
where
    C: HistoryBatchConsumer,
{
    crate::url_pages::stream(
        connection,
        crate::url_pages::Family::Chromium,
        cursor.url_scan,
        cursor.after_url_last_visit_time,
        cursor.after_visit_id,
        chunk_size,
        consumer,
        native_entities,
        parsed_url_from_row,
    )
}

fn stream_visit_batches<C>(
    connection: &Connection,
    schema: &crate::SchemaObservation,
    window: crate::VisitWindow,
    chunk_size: usize,
    consumer: &mut C,
    retain_source_evidence: bool,
    typed_evidence: &mut TypedEvidenceBatch,
    native_entities: &mut Vec<crate::types::NativeEntity>,
) -> Result<VisitCapabilityStats, StreamHistoryError<C::Error>>
where
    C: HistoryBatchConsumer,
{
    let mut visit_stats = VisitCapabilityStats::default();
    let (projection, join) = visit_projection(schema);
    let mut statement =
        stream_sql(connection.prepare(&ingest_visits_sql(&projection, join, window)))?;
    let column_names =
        statement.column_names().iter().map(|name| name.to_string()).collect::<Vec<_>>();
    let mut rows = stream_sql(statement.query(rusqlite::params_from_iter(
        crate::visit_query::parameters(crate::native_visits::VisitTable::Chromium, window),
    )))?;
    let mut batch = Vec::with_capacity(chunk_size);
    let mut source_evidence = SourceEvidenceChunk::default();
    while let Some(row) = stream_sql(rows.next())? {
        let visit = stream_sql(parsed_visit_from_row(row))?;
        track_visit_capability_stats(&mut visit_stats, &visit);
        if let Some(evidence) = navigation_evidence_for_visit(&visit) {
            source_evidence.typed_evidence.navigation.push(evidence);
        }
        if let Some(evidence) = engagement_evidence_for_visit(&visit) {
            visit_stats.engagement_evidence_count += 1;
            source_evidence.typed_evidence.engagement.push(evidence);
        }
        source_evidence.typed_evidence.context.extend(context_evidence_for_visit(&visit));
        source_evidence.native_entities.push(stream_sql(capture_native_row(
            row,
            &column_names,
            "chromium-visit-row",
            "id",
            Some("url"),
        ))?);
        batch.push(visit);
        if batch.len() >= chunk_size {
            consumer.visits(std::mem::take(&mut batch)).map_err(StreamHistoryError::Consumer)?;
            flush_source_evidence(
                consumer,
                retain_source_evidence,
                typed_evidence,
                native_entities,
                &mut source_evidence,
            )?;
        }
    }
    if !batch.is_empty() {
        consumer.visits(batch).map_err(StreamHistoryError::Consumer)?;
    }
    flush_source_evidence(
        consumer,
        retain_source_evidence,
        typed_evidence,
        native_entities,
        &mut source_evidence,
    )?;
    Ok(visit_stats)
}

fn stream_download_batches<C>(
    connection: &Connection,
    last_download_id: i64,
    chunk_size: usize,
    consumer: &mut C,
    retain_source_evidence: bool,
    typed_evidence: &mut TypedEvidenceBatch,
    native_entities: &mut Vec<crate::types::NativeEntity>,
) -> Result<(), StreamHistoryError<C::Error>>
where
    C: HistoryBatchConsumer,
{
    let mut statement = stream_sql(connection.prepare(DOWNLOADS_SQL))?;
    let column_names =
        statement.column_names().iter().map(|name| name.to_string()).collect::<Vec<_>>();
    let mut rows = stream_sql(statement.query(params![last_download_id]))?;
    let mut batch = Vec::with_capacity(chunk_size);
    let mut source_evidence = SourceEvidenceChunk::default();
    while let Some(row) = stream_sql(rows.next())? {
        batch.push(stream_sql(parsed_download_from_row(row))?);
        source_evidence.native_entities.push(stream_sql(capture_native_row(
            row,
            &column_names,
            "chromium-download-row",
            "id",
            None,
        ))?);
        if batch.len() >= chunk_size {
            consumer.downloads(std::mem::take(&mut batch)).map_err(StreamHistoryError::Consumer)?;
            flush_source_evidence(
                consumer,
                retain_source_evidence,
                typed_evidence,
                native_entities,
                &mut source_evidence,
            )?;
        }
    }
    if !batch.is_empty() {
        consumer.downloads(batch).map_err(StreamHistoryError::Consumer)?;
    }
    flush_source_evidence(
        consumer,
        retain_source_evidence,
        typed_evidence,
        native_entities,
        &mut source_evidence,
    )?;
    Ok(())
}

fn stream_search_term_batches<C>(
    connection: &Connection,
    last_visit_time: i64,
    chunk_size: usize,
    consumer: &mut C,
    retain_source_evidence: bool,
    typed_evidence: &mut TypedEvidenceBatch,
    native_entities: &mut Vec<crate::types::NativeEntity>,
    visit_stats: &mut VisitCapabilityStats,
) -> Result<(), StreamHistoryError<C::Error>>
where
    C: HistoryBatchConsumer,
{
    let mut statement = stream_sql(connection.prepare(SEARCH_TERMS_SQL))?;
    let column_names =
        statement.column_names().iter().map(|name| name.to_string()).collect::<Vec<_>>();
    let mut rows = stream_sql(statement.query(params![last_visit_time]))?;
    let mut batch = Vec::with_capacity(chunk_size);
    let mut source_evidence = SourceEvidenceChunk::default();
    while let Some(row) = stream_sql(rows.next())? {
        let term = stream_sql(parsed_search_term_from_row(row))?;
        source_evidence.typed_evidence.search.push(SearchEvidence {
            source_visit_id: None,
            source_url_id: Some(term.url_id),
            evidence_key: "search.native_terms".to_string(),
            evidence_value: term.term.clone(),
            normalized_value: Some(term.normalized_term.clone()),
            source_field: "keyword_search_terms.term".to_string(),
        });
        visit_stats.search_evidence_count += 1;
        source_evidence.native_entities.push(stream_sql(capture_native_row(
            row,
            &column_names,
            "chromium-search-term-row",
            "url_id",
            None,
        ))?);
        batch.push(term);
        if batch.len() >= chunk_size {
            consumer
                .search_terms(std::mem::take(&mut batch))
                .map_err(StreamHistoryError::Consumer)?;
            flush_source_evidence(
                consumer,
                retain_source_evidence,
                typed_evidence,
                native_entities,
                &mut source_evidence,
            )?;
        }
    }
    if !batch.is_empty() {
        consumer.search_terms(batch).map_err(StreamHistoryError::Consumer)?;
    }
    flush_source_evidence(
        consumer,
        retain_source_evidence,
        typed_evidence,
        native_entities,
        &mut source_evidence,
    )?;
    Ok(())
}

fn stream_favicon_batches<C>(
    favicons_path: &Path,
    last_favicon_last_updated: i64,
    chunk_size: usize,
    consumer: &mut C,
) -> Result<(), StreamHistoryError<C::Error>>
where
    C: HistoryBatchConsumer,
{
    let connection = open_readonly(favicons_path)?;
    let inspection = inspect_connection_tables(&connection)?;
    if !has_table(&inspection, "favicons")
        || !has_table(&inspection, "icon_mapping")
        || !has_table(&inspection, "favicon_bitmaps")
    {
        return Ok(());
    }

    let mut statement = stream_sql(connection.prepare(FAVICONS_SQL))?;
    let mut rows = stream_sql(statement.query(params![last_favicon_last_updated]))?;
    let mut batch = Vec::with_capacity(chunk_size);
    while let Some(row) = stream_sql(rows.next())? {
        batch.push(stream_sql(parsed_favicon_from_row(row))?);
        if batch.len() >= chunk_size {
            consumer.favicons(std::mem::take(&mut batch)).map_err(StreamHistoryError::Consumer)?;
        }
    }
    if !batch.is_empty() {
        consumer.favicons(batch).map_err(StreamHistoryError::Consumer)?;
    }
    Ok(())
}

fn track_visit_capability_stats(stats: &mut VisitCapabilityStats, visit: &ParsedVisit) {
    stats.total_visits += 1;
    if visit.from_visit.is_some() {
        stats.from_visit_count += 1;
    }
    if visit.external_referrer_url.is_some() {
        stats.external_referrer_count += 1;
    }
    if visit.visit_duration_ms.is_some() {
        stats.visit_duration_count += 1;
    }
    if visit.is_known_to_sync {
        stats.sync_state_count += 1;
    }
}

fn navigation_evidence_for_visit(visit: &ParsedVisit) -> Option<NavigationEvidence> {
    (visit.from_visit.is_some()
        || visit.external_referrer_url.is_some()
        || visit.transition.is_some())
    .then(|| NavigationEvidence {
        source_visit_id: visit.source_visit_id,
        edge_kind: "visit-navigation".to_string(),
        target_visit_id: visit.from_visit,
        target_url: visit.external_referrer_url.clone(),
        transition: visit.transition,
        source_field: "visits.from_visit/external_referrer_url/transition".to_string(),
    })
}

fn engagement_evidence_for_visit(visit: &ParsedVisit) -> Option<EngagementEvidence> {
    visit.visit_duration_ms.map(|value| EngagementEvidence {
        source_visit_id: visit.source_visit_id,
        metric_key: "engagement.visit_duration_ms".to_string(),
        metric_value_int: Some(value),
        metric_value_real: None,
        source_field: "visits.visit_duration".to_string(),
    })
}

fn context_evidence_for_visit(visit: &ParsedVisit) -> Vec<ContextEvidence> {
    let mut items = Vec::new();
    if visit.app_id.is_some() {
        items.push(ContextEvidence {
            source_visit_id: Some(visit.source_visit_id),
            source_url_id: Some(visit.source_url_id),
            context_key: "context.app_id".to_string(),
            value_json: serde_json::json!(visit.app_id).to_string(),
            source_field: "visits.app_id".to_string(),
        });
    }
    if visit.is_known_to_sync {
        items.push(ContextEvidence {
            source_visit_id: Some(visit.source_visit_id),
            source_url_id: Some(visit.source_url_id),
            context_key: "context.is_known_to_sync".to_string(),
            value_json: "true".to_string(),
            source_field: "visits.is_known_to_sync".to_string(),
        });
    }
    if visit.visited_link_id.is_some() {
        items.push(ContextEvidence {
            source_visit_id: Some(visit.source_visit_id),
            source_url_id: Some(visit.source_url_id),
            context_key: "context.visited_link_id".to_string(),
            value_json: serde_json::json!(visit.visited_link_id).to_string(),
            source_field: "visits.visited_link_id".to_string(),
        });
    }
    items
}

fn build_capability_snapshot(
    inspection: &DatabaseInspection,
    visit_stats: &VisitCapabilityStats,
) -> crate::types::CapabilitySnapshot {
    capability_snapshot(vec![
        CapabilityCoverage {
            key: "search.native_terms".to_string(),
            available: has_table(inspection, "keyword_search_terms"),
            populated_rows: visit_stats.search_evidence_count,
            total_rows: visit_stats.search_evidence_count,
            notes: vec!["Chromium keyword_search_terms table".to_string()],
        },
        CapabilityCoverage {
            key: "nav.from_visit".to_string(),
            available: visit_stats.from_visit_count > 0,
            populated_rows: visit_stats.from_visit_count,
            total_rows: visit_stats.total_visits,
            notes: vec!["Chromium visits.from_visit".to_string()],
        },
        CapabilityCoverage {
            key: "nav.external_referrer".to_string(),
            available: visit_stats.external_referrer_count > 0,
            populated_rows: visit_stats.external_referrer_count,
            total_rows: visit_stats.total_visits,
            notes: vec!["Chromium visits.external_referrer_url".to_string()],
        },
        CapabilityCoverage {
            key: "engagement.visit_duration_ms".to_string(),
            available: visit_stats.visit_duration_count > 0,
            populated_rows: visit_stats.engagement_evidence_count,
            total_rows: visit_stats.total_visits,
            notes: vec!["Chromium visits.visit_duration".to_string()],
        },
        CapabilityCoverage {
            key: "context.sync_state".to_string(),
            available: visit_stats.sync_state_count > 0,
            populated_rows: visit_stats.sync_state_count,
            total_rows: visit_stats.total_visits,
            notes: vec!["Chromium visits.is_known_to_sync".to_string()],
        },
    ])
}

fn parsed_url_from_row(row: &Row<'_>) -> rusqlite::Result<ParsedUrl> {
    let last_visit_time = row.get::<_, i64>(5)?;
    Ok(ParsedUrl {
        source_url_id: row.get(0)?,
        url: row.get(1)?,
        title: row.get(2)?,
        visit_count: row.get(3)?,
        typed_count: row.get(4)?,
        last_visit_ms: chrome_time_to_unix_ms(last_visit_time),
        last_visit_iso: chrome_time_to_iso(last_visit_time),
        hidden: row.get::<_, i64>(6)? != 0,
        // Expose the raw chrome_micros timestamp so the ingest watermark
        // keeps sub-millisecond precision. Without this, the round-trip
        // unix_ms → chrome_micros in `url_last_visit_marker` truncates up
        // to 999 µs and the next incremental ingest's
        // `WHERE last_visit_time >= ?1` predicate re-matches the same URL.
        source_last_visit_marker: Some(last_visit_time),
    })
}

fn parsed_visit_from_row(row: &Row<'_>) -> rusqlite::Result<ParsedVisit> {
    let visit_time = row.get::<_, i64>(4)?;
    let from_visit = row.get(5)?;
    let opener_visit: Option<i64> = row.get(12)?;
    Ok(ParsedVisit {
        source_visit_time: Some(crate::native_visits::chromium_key(visit_time)),
        source_visit_id: row.get(0)?,
        source_url_id: row.get(1)?,
        url: row.get(2)?,
        title: row.get(3)?,
        visit_time_ms: chrome_time_to_unix_ms(visit_time),
        visit_time_iso: chrome_time_to_iso(visit_time),
        from_visit,
        opener_visit: opener_visit.filter(|opener| from_visit == Some(0) && *opener > 0),
        transition: row.get(6)?,
        // Chromium records `visit_duration` in microseconds; the archive keeps milliseconds.
        visit_duration_ms: row.get::<_, Option<i64>>(7)?.map(|micros| micros.div_euclid(1_000)),
        is_known_to_sync: row.get::<_, Option<i64>>(8)?.unwrap_or_default() != 0,
        visited_link_id: row.get(9)?,
        external_referrer_url: row.get(10)?,
        app_id: row.get(11)?,
    })
}

fn parsed_download_from_row(row: &Row<'_>) -> rusqlite::Result<ParsedDownload> {
    let start_time = row.get::<_, Option<i64>>(4)?;
    Ok(ParsedDownload {
        source_download_id: row.get(0)?,
        guid: row.get(1)?,
        current_path: row.get(2)?,
        target_path: row.get(3)?,
        start_time_ms: start_time.map(chrome_time_to_unix_ms),
        start_time_iso: start_time.map(chrome_time_to_iso),
        received_bytes: row.get(5)?,
        total_bytes: row.get(6)?,
        state: row.get(7)?,
        mime_type: row.get(8)?,
        original_mime_type: row.get(9)?,
    })
}

fn parsed_search_term_from_row(row: &Row<'_>) -> rusqlite::Result<ParsedSearchTerm> {
    Ok(ParsedSearchTerm {
        url_last_visit_time: row.get(4)?,
        url: row.get(5)?,
        keyword_id: row.get(0)?,
        url_id: row.get(1)?,
        term: row.get(2)?,
        normalized_term: row.get(3)?,
    })
}

fn parsed_favicon_from_row(row: &Row<'_>) -> rusqlite::Result<ParsedFavicon> {
    let last_updated = row.get::<_, i64>(5)?;
    Ok(ParsedFavicon {
        page_url: row.get(0)?,
        icon_url: row.get(1)?,
        icon_type: row.get(2)?,
        width: row.get(3)?,
        height: row.get(4)?,
        last_updated_ms: chrome_time_to_unix_ms(last_updated),
        last_updated_iso: chrome_time_to_iso(last_updated),
        image_data: row.get(6)?,
    })
}

#[cfg(test)]
mod tests;
