//! Responsibilities: frame logical SQLite evidence and locate transcript cells by their retained byte ranges.
//! Not responsible for: opening live databases or interpreting a producer’s message schema.

use crate::adapters::{common, interpretation::UnknownSuffix};
use crate::read_model::{DecodedOffset, PhysicalOrdinal, RecordCoverage, RecordLocator};
use crate::{Diagnostic, ParseContext, Result};
use serde::Deserialize;
use serde_json::{Value, value::RawValue};
use std::{borrow::Cow, io::BufRead};

/// The table and column whose retained cells form a conversation in native key order.
#[derive(Clone, Copy)]
pub struct SqliteTranscript {
    pub table: &'static str,
    pub column: Option<&'static str>, // None locates the full evidence row.
}

#[derive(Deserialize)]
struct Column {
    name: String,
}

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(rename = "type", borrow)]
    kind: Cow<'a, str>,
    #[serde(borrow)]
    name: Option<Cow<'a, str>>,
    #[serde(borrow)]
    table: Option<Cow<'a, str>>,
    columns: Option<Vec<Column>>,
    #[serde(borrow)]
    values: Option<Vec<&'a RawValue>>,
}

pub(crate) struct Row<'a> {
    pub table: &'a str,
    columns: &'a [String],
    values: &'a [&'a RawValue],
    bytes: &'a [u8],
    start: u64,
    length: u64,
}

impl Row<'_> {
    fn cell(&self, name: &str) -> Option<&RawValue> {
        self.values.get(self.columns.iter().position(|c| c == name)?).copied()
    }

    pub fn value(&self, name: &str) -> Option<Value> {
        serde_json::from_str(self.cell(name)?.get()).ok()
    }

    pub fn blob(&self, name: &str) -> Option<Vec<u8>> {
        blob(&self.value(name)?)
    }

    fn transcript_cell(
        &self,
        column: &str,
    ) -> (u64, u64, std::result::Result<Value, &'static str>) {
        let Some(cell) = self.cell(column) else {
            return (self.start, self.length, Err("missing_transcript_column"));
        };
        let raw = cell.get();
        let offset = raw.as_ptr() as usize - self.bytes.as_ptr() as usize;
        let value = match serde_json::from_str::<Value>(raw) {
            Ok(value) if value.is_object() => Ok(value),
            Ok(_) => Err("non_object_record"),
            Err(_) => Err("malformed_record"),
        };
        (self.start + offset as u64, raw.len() as u64, value)
    }
}

pub(crate) fn blob(cell: &Value) -> Option<Vec<u8>> {
    if cell.get("type")?.as_str()? != "blob" {
        return None;
    }
    hex::decode(cell.get("hex")?.as_str()?).ok()
}

pub(crate) enum TableRow<'a> {
    Data(Row<'a>),
    Unread { table: &'a str, start: u64, length: u64, code: &'static str },
}

/// Keep table declarations while visiting one bounded logical row at a time. Syntax failures
/// retain their byte spans. I/O errors and visitor errors belong to the caller.
pub(crate) fn rows(
    input: &mut dyn BufRead,
    context: &ParseContext,
    mut visit: impl FnMut(TableRow<'_>) -> Result<()>,
) -> Result<Option<UnknownSuffix>> {
    let mut columns = Vec::new();
    let mut table = String::new();
    let mut bytes = Vec::new();
    let mut start = 0;
    loop {
        let line = match common::read_line(input, &mut bytes, context.max_record_bytes) {
            Ok(Some(line)) => line,
            Ok(None) => return Ok(None),
            Err(error) => {
                let cause = crate::read_model::transport::read_error(error);
                return match UnknownSuffix::from_error(&cause, start, 0) {
                    Some(suffix) => Ok(Some(suffix)),
                    None => Err(cause),
                };
            }
        };
        let length = line.length;
        if length > context.max_record_bytes as u64 + u64::from(line.terminated) {
            visit(TableRow::Unread { table: &table, start, length, code: "record_too_large" })?;
        } else {
            match serde_json::from_slice::<Line>(&bytes) {
                Ok(row) if row.kind == "table" => {
                    table = row.name.unwrap_or_default().into_owned();
                    columns = row.columns.unwrap_or_default().into_iter().map(|c| c.name).collect();
                }
                Ok(row) if row.kind == "row" && row.table.as_deref() == Some(&table) => {
                    visit(TableRow::Data(Row {
                        table: &table,
                        columns: &columns,
                        values: row.values.as_deref().unwrap_or_default(),
                        bytes: &bytes,
                        start,
                        length,
                    }))?;
                }
                Ok(row) if row.kind != "row" => {}
                _ => visit(TableRow::Unread {
                    table: &table,
                    start,
                    length,
                    code: "malformed_record",
                })?,
            }
        }
        start += length;
    }
}

#[derive(Default)]
pub(crate) struct Framed {
    pub records: u64,
    pub diagnostics: Vec<Diagnostic>,
    pub unknown_suffix: Option<UnknownSuffix>,
}

impl SqliteTranscript {
    /// Both publication scans and adapter parsing share these ordinals, byte ranges and gaps.
    pub(crate) fn records(
        self,
        input: &mut dyn BufRead,
        context: &ParseContext,
        mut side_table: impl FnMut(Row<'_>) -> Result<()>,
        mut record: impl FnMut(RecordLocator, Option<Value>, &[String]) -> Result<()>,
    ) -> Result<Framed> {
        let mut framed = Framed::default();
        let suffix = rows(input, context, |row| {
            let mut layout: &[String] = &[];
            let (start, length, cell) = match row {
                TableRow::Data(row) if row.table == self.table => match self.column {
                    Some(column) => row.transcript_cell(column),
                    None => {
                        layout = row.columns;
                        (
                            row.start,
                            row.length,
                            serde_json::from_slice(row.bytes).map_err(|_| "malformed_record"),
                        )
                    }
                },
                TableRow::Data(row) => return side_table(row),
                TableRow::Unread { table, start, length, code } if table == self.table => {
                    (start, length, Err(code))
                }
                TableRow::Unread { code, .. } => {
                    common::push_diagnostic(
                        &mut framed.diagnostics,
                        Diagnostic {
                            omitted_warnings: Vec::new(),
                            code: code.into(),
                            path: Some(context.relative_path.clone()),
                            ordinal: None,
                            detail: None,
                        },
                    );
                    return Ok(());
                }
            };
            let ordinal = framed.records;
            let (coverage, value) = match cell {
                Ok(value) => (RecordCoverage::Object, Some(value)),
                Err(code) => {
                    common::record_issue(&mut framed.diagnostics, context, ordinal, code);
                    (RecordCoverage::from_issue(code), None)
                }
            };
            record(
                RecordLocator {
                    owner: None,
                    ordinal: PhysicalOrdinal(ordinal),
                    start: DecodedOffset(start),
                    length,
                    frame: None,
                    coverage,
                },
                value,
                layout,
            )?;
            framed.records += 1;
            Ok(())
        })?;
        if let Some(mut suffix) = suffix {
            suffix.next_ordinal = framed.records;
            common::record_issue(
                &mut framed.diagnostics,
                context,
                framed.records,
                suffix.diagnostic(),
            );
            framed.unknown_suffix = Some(suffix);
        }
        Ok(framed)
    }
}
