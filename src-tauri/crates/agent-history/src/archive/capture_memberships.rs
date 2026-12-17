//! Ready public completions and post-switch memberships share the Evidence writer.
//! Claims remain replayable until the corresponding transaction commits.
use super::{BatchFile, BatchMember, VerifiedRevision};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub(super) enum Receipt {
    Member(i64, BatchMember),
    Complete(usize, Arc<BatchFile<VerifiedRevision>>),
}

#[derive(Default)]
pub(crate) struct EvidenceReceipts(Mutex<VecDeque<Receipt>>);

impl EvidenceReceipts {
    pub(crate) fn finish(&self, members: Vec<(i64, BatchMember)>) {
        self.0
            .lock()
            .expect("Evidence receipts")
            .extend(members.into_iter().map(|(id, m)| Receipt::Member(id, m)));
    }
    pub(crate) fn complete(&self, files: Vec<(usize, BatchFile<VerifiedRevision>)>) {
        self.0
            .lock()
            .expect("Evidence receipts")
            .extend(files.into_iter().map(|(i, f)| Receipt::Complete(i, Arc::new(f))));
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.0.lock().expect("Evidence receipts").is_empty()
    }
    /// Only the caller holding the publication gate can authorize a completion.
    /// If the writer fails, remove its uncommitted files before releasing that gate.
    pub(crate) fn withdraw_completions(&self) {
        self.0.lock().expect("Evidence receipts").retain(|r| matches!(r, Receipt::Member(..)));
    }
    pub(super) fn claim(&self) -> VecDeque<Receipt> {
        self.0.lock().expect("Evidence receipts").clone()
    }
    pub(super) fn acknowledge(&self, count: usize) {
        self.0.lock().expect("Evidence receipts").drain(..count);
    }
}
