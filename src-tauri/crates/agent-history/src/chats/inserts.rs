//! Buffer already reduced publication rows. Only statement execution holds the R writer.
use crate::Archive;
use vault_store::{Db, Error, Priority, Result, Value};
pub(crate) struct Inserts<'a> {
    archive: &'a Archive,
    rows: Vec<(&'static str, Vec<Value>)>,
    bytes: usize,
}
impl<'a> Inserts<'a> {
    pub fn new(archive: &'a Archive) -> Self {
        Self { archive, rows: vec![], bytes: 0 }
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
        self.bytes += args
            .iter()
            .map(|v| match v {
                Value::Text(s) => s.len(),
                Value::Blob(b) => b.len(),
                _ => 8,
            })
            .sum::<usize>();
        self.rows.push((sql, args));
        if self.rows.len() >= 128 || self.bytes >= 1024 * 1024 {
            self.flush()?;
        }
        Ok(())
    }
    pub fn flush(&mut self) -> Result<()> {
        if self.rows.is_empty() {
            return Ok(());
        }
        let rows = std::mem::take(&mut self.rows);
        self.bytes = 0;
        self.archive.store.write(Db::AgentHistoryReadModel, Priority::Batch, move |tx| {
            for (sql, args) in rows {
                tx.execute(sql, args)?;
            }
            Ok(())
        })
    }
}
