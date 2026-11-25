//! Test-only freelist readings on the thread that owns a database writer.
//! Each successful writer job contributes only its committed samples.
use crate::{Result, Session};
use std::cell::RefCell;

thread_local! {
    static COUNTS: RefCell<Option<Vec<i64>>> = const { RefCell::new(None) };
}

impl Session<'_> {
    /// Read total and reusable pages from the same database snapshot.
    pub fn page_counts(&self) -> Result<(i64, i64)> {
        self.runtime.block_on(async {
            let mut rows = self
                .conn
                .query(
                    "SELECT page_count,freelist_count FROM pragma_page_count,pragma_freelist_count",
                    (),
                )
                .await?;
            let row = rows.next().await?.expect("page counts return one row");
            Ok((row.get(0)?, row.get(1)?))
        })
    }

    /// Start or finish sampling this writer. The test selects a single store and role.
    pub fn sample_page_releases(&self, enable: bool) -> Result<Vec<i64>> {
        assert!(!self.read_only);
        let next = if enable { Some(vec![self.page_counts()?.1]) } else { None };
        Ok(COUNTS.replace(next).unwrap_or_default())
    }

    pub(crate) fn sample_reusable_pages(&self) -> Result<()> {
        COUNTS.with_borrow_mut(|counts| {
            if let Some(counts) = counts {
                let free = self.page_counts()?.1;
                if counts.last() != Some(&free) {
                    counts.push(free);
                }
            }
            Ok(())
        })
    }
}

pub(crate) fn checkpoint() -> Option<usize> {
    COUNTS.with_borrow(|samples| samples.as_ref().map(Vec::len))
}

pub(crate) fn rolled_back(checkpoint: Option<usize>) {
    COUNTS.with_borrow_mut(|samples| {
        if let (Some(samples), Some(checkpoint)) = (samples, checkpoint) {
            samples.truncate(checkpoint);
        }
    })
}
