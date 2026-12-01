//! Responsibilities: inspect source schemas and capture stable native-row JSON.
//! Not responsible for: persistence, deduplication or source mutation.
//! Why: evidence identity must not change when a dependency enables JSON key-order retention.

use crate::{
    error::ParseError,
    types::{
        CapabilityCoverage, CapabilitySnapshot, HistoryBatchConsumer, NativeEntity, ObservedColumn,
        ObservedTable, SchemaObservation, SourceEvidenceChunk, StreamHistoryError,
    },
};
use rusqlite::{Connection, Row, ToSql, types::ValueRef};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Inspects the current SQLite connection and returns a machine-readable schema observation.
pub fn inspect_schema(
    connection: &Connection,
    required_tables: &[&str],
) -> Result<SchemaObservation, ParseError> {
    let table_names = table_names(connection)?;
    let mut tables = Vec::new();
    for table_name in &table_names {
        tables.push(observed_table(
            connection,
            table_name,
            required_tables.contains(&table_name.as_str()),
        )?);
    }
    for table_name in required_tables {
        if !table_names.iter().any(|existing| existing == table_name) {
            tables.push(ObservedTable {
                name: (*table_name).to_string(),
                present: false,
                required: true,
                row_count: None,
                columns: Vec::new(),
            });
        }
    }
    tables.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(SchemaObservation { tables })
}

/// Captures one full native table row as JSON payloads.
pub fn capture_native_rows(
    connection: &Connection,
    sql: &str,
    params: &[&dyn ToSql],
    entity_kind: &str,
    primary_key_column: &str,
    parent_key_column: Option<&str>,
) -> Result<Vec<NativeEntity>, ParseError> {
    let mut statement = connection.prepare(sql)?;
    let column_names =
        statement.column_names().iter().map(|name| name.to_string()).collect::<Vec<_>>();
    let rows = statement.query_map(params, |row| {
        native_entity_from_row(
            row,
            &column_names,
            entity_kind,
            primary_key_column,
            parent_key_column,
        )
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Converts the current SQLite row into one preserved native-entity payload.
///
/// Streamed ingest paths use this helper to build source-native evidence while
/// they are already scanning canonical rows, avoiding a second full query over
/// the same table just to reconstruct raw-row JSON later.
pub fn capture_native_row(
    row: &Row<'_>,
    column_names: &[String],
    entity_kind: &str,
    primary_key_column: &str,
    parent_key_column: Option<&str>,
) -> rusqlite::Result<NativeEntity> {
    native_entity_from_row(row, column_names, entity_kind, primary_key_column, parent_key_column)
}

/// Bound optional-table evidence to the same chunk size as canonical rows.
pub(crate) fn stream_native_table_source_evidence<C>(
    connection: &Connection,
    sql: &str,
    entity_kind: &str,
    chunk_size: usize,
    consumer: &mut C,
) -> Result<(), StreamHistoryError<C::Error>>
where
    C: HistoryBatchConsumer,
{
    let mut statement = connection.prepare(sql).map_err(ParseError::from)?;
    let column_names =
        statement.column_names().iter().map(|name| name.to_string()).collect::<Vec<_>>();
    let mut rows = statement.query([]).map_err(ParseError::from)?;
    let mut chunk = SourceEvidenceChunk::default();
    while let Some(row) = rows.next().map_err(ParseError::from)? {
        chunk.native_entities.push(
            capture_native_row(row, &column_names, entity_kind, "id", None)
                .map_err(ParseError::from)?,
        );
        if chunk.native_entities.len() >= chunk_size {
            consumer
                .source_evidence(std::mem::take(&mut chunk))
                .map_err(StreamHistoryError::Consumer)?;
        }
    }
    if !chunk.is_empty() {
        consumer.source_evidence(chunk).map_err(StreamHistoryError::Consumer)?;
    }
    Ok(())
}

/// Builds a capability snapshot from a list of coarse coverage entries.
pub fn capability_snapshot(items: Vec<CapabilityCoverage>) -> CapabilitySnapshot {
    CapabilitySnapshot { items }
}

fn table_names(connection: &Connection) -> Result<Vec<String>, ParseError> {
    let mut statement = connection.prepare(
        "SELECT name
         FROM sqlite_master
         WHERE type = 'table'
           AND name NOT LIKE 'sqlite_%'
         ORDER BY name",
    )?;
    Ok(statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

fn observed_table(
    connection: &Connection,
    table_name: &str,
    required: bool,
) -> Result<ObservedTable, ParseError> {
    let pragma_sql = format!("PRAGMA table_info({})", quoted_identifier(table_name));
    let mut statement = connection.prepare(&pragma_sql)?;
    let columns = statement
        .query_map([], |row| {
            Ok(ObservedColumn {
                name: row.get(1)?,
                data_type: row.get(2)?,
                not_null: row.get::<_, i64>(3)? != 0,
                primary_key_ordinal: row.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let row_count_sql = format!("SELECT COUNT(*) FROM {}", quoted_identifier(table_name));
    let row_count = connection.query_row(&row_count_sql, [], |row| row.get(0)).ok();
    Ok(ObservedTable { name: table_name.to_string(), present: true, required, row_count, columns })
}

fn native_entity_from_row(
    row: &Row<'_>,
    column_names: &[String],
    entity_kind: &str,
    primary_key_column: &str,
    parent_key_column: Option<&str>,
) -> rusqlite::Result<NativeEntity> {
    let payload = row_payload_json(row, column_names)?;
    let primary_key =
        payload.get(primary_key_column).map(value_to_key).unwrap_or_else(|| "unknown".to_string());
    let parent_primary_key =
        parent_key_column.and_then(|column| payload.get(column).map(value_to_key));
    let mut payload = Value::Object(payload);
    crate::canonicalize_json(&mut payload);
    Ok(NativeEntity {
        entity_kind: entity_kind.to_string(),
        native_primary_key: primary_key,
        parent_native_primary_key: parent_primary_key,
        payload_json: payload.to_string(),
        metadata: BTreeMap::from([
            ("primaryKeyColumn".to_string(), primary_key_column.to_string()),
            ("columnCount".to_string(), column_names.len().to_string()),
        ]),
    })
}

fn row_payload_json(
    row: &Row<'_>,
    column_names: &[String],
) -> rusqlite::Result<Map<String, Value>> {
    let mut payload = Map::new();
    for (index, column_name) in column_names.iter().enumerate() {
        let value = row.get_ref(index)?;
        payload.insert(column_name.clone(), value_ref_to_json(value));
    }
    Ok(payload)
}

fn value_ref_to_json(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(integer) => json!(integer),
        ValueRef::Real(real) => json!(real),
        ValueRef::Text(text) => Value::String(String::from_utf8_lossy(text).to_string()),
        ValueRef::Blob(blob) => Value::String(hex::encode(blob)),
    }
}

fn value_to_key(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(boolean) => boolean.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(string) => string.clone(),
        Value::Array(_) | Value::Object(_) => value.to_string(),
    }
}

pub(crate) fn quoted_identifier(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    //! Failure modes: SQL column order changes native payload bytes and evidence keys when
    //! another dependency enables serde_json/preserve_order. Values must remain intact.
    use super::*;
    #[test]
    fn native_rows_keep_sorted_json_independent_of_sql_column_order() {
        let connection = Connection::open_in_memory().unwrap();
        let rows = capture_native_rows(
            &connection,
            "SELECT 1 AS z, 2 AS a, 3 AS id",
            &[],
            "row",
            "id",
            None,
        )
        .unwrap();
        assert_eq!(rows[0].payload_json, r#"{"a":2,"id":3,"z":1}"#);
    }
}
