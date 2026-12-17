//! A bounded publication uses one read-model transaction. The same reducers
//! stream larger publications through the archive's existing bounded jobs.
use crate::{Archive, Error};
use vault_store::{Db, Priority, Result, Session};

type Write = Box<dyn FnOnce(&Session<'_>) -> Result<()> + Send>;
#[derive(Default)]
pub(crate) struct PreparedWrites {
    jobs: std::cell::RefCell<Vec<Write>>,
    bytes: std::cell::Cell<usize>,
    rows: std::cell::Cell<usize>,
}
impl PreparedWrites {
    pub fn charge(&self, bytes: usize, rows: usize) -> Result<()> {
        let used = self.bytes.get().saturating_add(bytes);
        if used > crate::capture::WRITE_BYTES {
            return Err(crate::query::operation(Error::LimitExceeded(
                "prepared summary rows".into(),
            )));
        }
        self.bytes.set(used);
        self.rows.set(self.rows.get() + rows);
        Ok(())
    }
    pub fn push(&self, write: impl FnOnce(&Session<'_>) -> Result<()> + Send + 'static) {
        self.jobs.borrow_mut().push(Box::new(write));
    }
    pub fn rows(&self) -> usize {
        self.rows.get()
    }
    pub fn bytes(&self) -> usize {
        self.bytes.get()
    }
    pub fn install(self, tx: &Session<'_>) -> Result<()> {
        for write in self.jobs.into_inner() {
            write(tx)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ModelIo<'a, 'db> {
    Queued(&'a Archive),
    Transaction(&'a Session<'db>),
    Preparing(&'a Session<'db>, &'a PreparedWrites),
}

impl<'a, 'db> ModelIo<'a, 'db> {
    pub(crate) fn read<T: Send + 'static>(
        self,
        job: impl FnOnce(&Session<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        match self {
            Self::Queued(a) => a.store.read(Db::AgentHistoryReadModel, job),
            Self::Transaction(tx) | Self::Preparing(tx, _) => job(tx),
        }
    }
    pub(crate) fn write(
        self,
        job: impl FnOnce(&Session<'_>) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        match self {
            Self::Queued(a) => a.store.write(Db::AgentHistoryReadModel, Priority::Batch, job),
            Self::Transaction(tx) => job(tx),
            Self::Preparing(_, rows) => {
                rows.push(job);
                Ok(())
            }
        }
    }
    /// Branch and fork walks can exceed one transaction's budget.
    pub(crate) fn archive(self) -> crate::Result<&'a Archive> {
        match self {
            Self::Queued(a) => Ok(a),
            Self::Transaction(_) | Self::Preparing(_, _) => {
                Err(Error::LimitExceeded("publication needs a streamed build".into()))
            }
        }
    }
}
