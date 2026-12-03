//! A bounded publication uses one read-model transaction. The same reducers
//! stream larger publications through the archive's existing bounded jobs.
use crate::{Archive, Error};
use vault_store::{Db, Priority, Result, Session};

#[derive(Clone, Copy)]
pub(crate) enum ModelIo<'a, 'db> {
    Queued(&'a Archive),
    Transaction(&'a Session<'db>),
}

impl<'a, 'db> ModelIo<'a, 'db> {
    pub(crate) fn read<T: Send + 'static>(
        self,
        job: impl FnOnce(&Session<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        match self {
            Self::Queued(a) => a.store.read(Db::AgentHistoryReadModel, job),
            Self::Transaction(tx) => job(tx),
        }
    }
    pub(crate) fn write<T: Send + 'static>(
        self,
        job: impl FnOnce(&Session<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        match self {
            Self::Queued(a) => a.store.write(Db::AgentHistoryReadModel, Priority::Batch, job),
            Self::Transaction(tx) => job(tx),
        }
    }
    /// Branch and fork walks can exceed one transaction's budget.
    pub(crate) fn archive(self) -> crate::Result<&'a Archive> {
        match self {
            Self::Queued(a) => Ok(a),
            Self::Transaction(_) => {
                Err(Error::LimitExceeded("publication needs a streamed build".into()))
            }
        }
    }
}
