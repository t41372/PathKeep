//! Buffer already reduced publication rows. Only statement execution holds the R writer.
//! Rows of the shared per-record tables go through the version writer, which writes only
//! the ones that differ from the version being replaced (`versioned`).
use crate::read_model::publication::versioned::{Change, Table, Writer};
use crate::read_model::publication::{ModelIo, PreparedWrites};
use std::sync::{Arc, Mutex};
use vault_store::{Error, Result, Value};
/// A shared row, compared already (`Some`) or to compare in the writing transaction.
type Row = (&'static Table, Option<Change>, Vec<Value>, Vec<Value>);
pub(crate) struct Inserts<'a, 'db> {
    sink: Sink<'a, 'db>,
    rows: Vec<(&'static str, Vec<Value>)>,
    versioned: Option<Arc<Mutex<Writer>>>,
    /// Whether the writer holds the replaced version's rows, so puts compare as they come.
    loaded: bool,
    shared: Vec<Row>,
    bytes: usize,
    row_limit: usize,
}
#[derive(Clone, Copy)]
enum Sink<'a, 'db> {
    Model(ModelIo<'a, 'db>),
    Prepared(&'a PreparedWrites),
}
impl Sink<'_, '_> {
    fn write(
        self,
        write: impl FnOnce(&vault_store::Session<'_>) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        match self {
            Self::Model(model) => model.write(write),
            Self::Prepared(plan) => {
                plan.push(write);
                Ok(())
            }
        }
    }
}
impl<'a, 'db> Inserts<'a, 'db> {
    pub fn new(model: ModelIo<'a, 'db>) -> Self {
        match model {
            ModelIo::Preparing(_, plan) => Self::recording(plan),
            _ => Self::with(Sink::Model(model)),
        }
    }
    pub fn recording(plan: &'a PreparedWrites) -> Self {
        Self::with(Sink::Prepared(plan))
    }
    fn with(sink: Sink<'a, 'db>) -> Self {
        Self {
            sink,
            rows: vec![],
            versioned: None,
            loaded: false,
            shared: vec![],
            bytes: 0,
            row_limit: 1024,
        }
    }
    /// Rows put into shared tables go through `writer`; `finish` ends the ones not put again.
    pub fn versioned(mut self, writer: Writer) -> Self {
        self.versioned = Some(Arc::new(Mutex::new(writer)));
        self
    }
    /// A row of a shared per-record table: its key after the conversation, then its values.
    pub fn put(
        &mut self,
        table: &'static Table,
        key: Vec<Value>,
        values: Vec<Value>,
    ) -> Result<()> {
        let Some(writer) = self.versioned.clone() else {
            return Err(Error::Operation(
                format!("{} written without a version", table.name).into(),
            ));
        };
        // Against the database, the replaced version is read once, outside any write
        // transaction, and an unchanged row is never buffered: counted towards a batch, the
        // unchanged rows of a long conversation cut its writes into many small transactions.
        // Rows prepared before their build exists are compared when they are written.
        let change = if let Sink::Model(model) = self.sink {
            if !self.loaded {
                let preload = writer.clone();
                model.read(move |tx| preload.lock().expect("version writer").preload(tx))?;
                self.loaded = true;
            }
            match writer.lock().expect("version writer").classify(table, &key, &values)? {
                Some(change) => Some(change),
                None => return Ok(()),
            }
        } else {
            None
        };
        let bytes = key.iter().chain(&values).map(size).sum::<usize>();
        if !(self.rows.is_empty() && self.shared.is_empty())
            && self.bytes + bytes > crate::capture::WRITE_BYTES
        {
            self.flush()?;
        }
        self.bytes += bytes;
        self.shared.push((table, change, key, values));
        if self.rows.len() + self.shared.len() >= self.row_limit {
            self.flush()?;
        }
        Ok(())
    }
    /// Flushes, then ends the rows of the writer's tables that this version did not put.
    pub fn finish(&mut self) -> Result<()> {
        self.flush()?;
        if let Some(writer) = self.versioned.clone() {
            self.sink.write(move |tx| writer.lock().expect("version writer").finish(tx))?;
        }
        Ok(())
    }
    pub fn execute<const N: usize, E>(
        &mut self,
        sql: &'static str,
        args: [std::result::Result<Value, E>; N],
    ) -> Result<()>
    where
        Error: From<E>,
    {
        let args =
            args.into_iter().collect::<std::result::Result<Vec<_>, _>>().map_err(Error::from)?;
        let bytes = args.iter().map(size).sum::<usize>();
        if !(self.rows.is_empty() && self.shared.is_empty())
            && self.bytes + bytes > crate::capture::WRITE_BYTES
        {
            self.flush()?;
        }
        self.bytes += bytes;
        self.rows.push((sql, args));
        if self.rows.len() >= self.row_limit {
            self.flush()?;
        }
        Ok(())
    }
    pub fn flush(&mut self) -> Result<()> {
        if self.rows.is_empty() && self.shared.is_empty() {
            return Ok(());
        }
        let rows = std::mem::take(&mut self.rows);
        let shared = std::mem::take(&mut self.shared);
        if let Sink::Prepared(plan) = self.sink {
            plan.charge(self.bytes, rows.len() + shared.len())?;
        }
        self.bytes = 0;
        let count = rows.len() + shared.len();
        let start = std::time::Instant::now();
        let writer = self.versioned.clone();
        self.sink.write(move |tx| {
            let mut rows = rows.into_iter().peekable();
            while let Some((sql, args)) = rows.next() {
                let mut statement = tx.prepare(sql)?;
                statement.execute(args)?;
                while let Some((_, args)) = rows.next_if(|(next, _)| *next == sql) {
                    statement.execute(args)?;
                }
            }
            if let Some(writer) = writer {
                let mut writer = writer.lock().expect("version writer");
                let mut shared = shared.into_iter().peekable();
                while let Some((table, change, key, values)) = shared.next() {
                    let same = |next: &Row| {
                        std::ptr::eq(next.0, table) && next.1.is_some() == change.is_some()
                    };
                    if let Some(change) = change {
                        let mut batch = vec![(change, key, values)];
                        while let Some((_, change, key, values)) = shared.next_if(same) {
                            batch.push((change.expect("compared"), key, values));
                        }
                        writer.apply(tx, table, batch)?;
                    } else {
                        let mut batch = vec![(key, values)];
                        while let Some((_, _, key, values)) = shared.next_if(same) {
                            batch.push((key, values));
                        }
                        writer.write(tx, table, batch)?;
                    }
                }
            }
            Ok(())
        })?;
        if matches!(self.sink, Sink::Model(ModelIo::Queued(_))) {
            self.row_limit = (count as u128 * 80_000 / start.elapsed().as_micros().max(1))
                .clamp(1, 16384) as usize;
        }
        Ok(())
    }
}

fn size(value: &Value) -> usize {
    match value {
        Value::Text(s) => s.len(),
        Value::Blob(b) => b.len(),
        _ => 8,
    }
}
