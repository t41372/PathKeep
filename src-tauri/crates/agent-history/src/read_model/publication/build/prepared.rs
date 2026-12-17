//! Install prepared pages in source order. Flat versions within the write
//! budget share a transaction. Oversized versions stage private pages until ready.
use super::*;
use crate::archive::RevisionInfo;

fn reserve(
    tx: &Session<'_>,
    info: &RevisionInfo,
    parser: &str,
    record: i64,
    decoded: i64,
) -> vault_store::Result<Option<(ProjectionAttempt, String)>> {
    crate::archive::projection::allocate_attempt(
        tx,
        info.source_id.clone(),
        info.id,
        parser.to_owned(),
        false,
    )?
    .map(|attempt| {
        let owner = create_version(tx, &attempt, info, record, decoded)?;
        Ok((attempt, owner))
    })
    .transpose()
}

impl BuiltPages {
    pub(crate) fn collect_pieces(&mut self) {
        // Display replay is already possible from the native frame for
        // nonselective versions. Drop those pieces before charging the job.
        if self.saved.is_none() {
            if self.max_frame <= REPLAY_LIMIT {
                self.pending.retain(|p| !p.is_display());
            }
            return;
        }
        let saved = self.saved.take().into_iter().flat_map(|q| q.items).flatten();
        let mut pieces: Vec<_> = saved.chain(std::mem::take(&mut self.pending)).collect();
        if self.max_frame <= REPLAY_LIMIT {
            pieces.retain(|p| !p.is_display());
        }
        self.pending = pieces;
    }

    pub(crate) fn stage(
        self,
        tx: &Session<'_>,
        info: &RevisionInfo,
        parser: &str,
        record: i64,
        decoded: i64,
    ) -> vault_store::Result<Option<ProjectionAttempt>> {
        let Some((attempt, owner)) = reserve(tx, info, parser, record, decoded)? else {
            return Ok(None);
        };
        self.ready(tx, &owner)?;
        Ok(Some(attempt))
    }
}

impl Archive {
    pub(crate) fn install_capture_pages(
        &self,
        source_id: &str,
        parser: &str,
        context: &ParseContext,
        job: &JobControl,
        info: RevisionInfo,
        mut pages: BuiltPages,
    ) -> Result<Option<ProjectionAttempt>> {
        if info.source_id != source_id {
            return Err(Error::StaleCursor);
        }
        let record = context.max_record_bytes as i64;
        let decoded = job.max_decoded_bytes.min(i64::MAX as u64) as i64;
        let parser = parser.to_owned();
        pages.collect_pieces();
        job.cancel.check()?;
        if pages.write_bytes() <= crate::capture::WRITE_BYTES {
            return Ok(self.store.write(DB, Priority::Batch, move |tx| {
                pages.stage(tx, &info, &parser, record, decoded)
            })?);
        }
        let stage = self
            .store
            .write(DB, Priority::Batch, move |tx| reserve(tx, &info, &parser, record, decoded))?;
        let Some((attempt, owner)) = stage else { return Ok(None) };
        let mut writes = PageWrites::default();
        for piece in std::mem::take(&mut pages.pending) {
            writes.push(self, job, &owner, piece)?;
        }
        writes.flush(self, job)?;
        job.cancel.check()?;
        self.store.write(DB, Priority::Batch, move |tx| pages.ready(tx, &owner))?;
        Ok(Some(attempt))
    }
}

#[derive(Default)]
struct PageWrites {
    bytes: usize,
    pieces: usize,
    files: Vec<(String, Vec<pages::EncodedPiece>)>,
}
impl PageWrites {
    fn push(
        &mut self,
        a: &Archive,
        job: &JobControl,
        owner: &str,
        piece: pages::EncodedPiece,
    ) -> Result<()> {
        let bytes = piece.bytes() + owner.len();
        if self.bytes + bytes > crate::capture::WRITE_BYTES
            || self.pieces == 1024
            || (self.files.len() == 32 && self.files.last().is_some_and(|(id, _)| id != owner))
        {
            self.flush(a, job)?;
        }
        if self.files.last().is_none_or(|(id, _)| id != owner) {
            self.files.push((owner.to_owned(), Vec::new()));
        }
        self.bytes += bytes;
        self.pieces += 1;
        self.files.last_mut().expect("page owner").1.push(piece);
        Ok(())
    }
    fn flush(&mut self, a: &Archive, job: &JobControl) -> Result<()> {
        if self.files.is_empty() {
            return Ok(());
        }
        job.cancel.check()?;
        let batch = std::mem::take(self);
        a.store.write(DB, Priority::Batch, move |tx| {
            for (owner, pieces) in batch.files {
                require_staging(tx, &owner)?;
                pages::insert_pages(tx, &owner, pieces)?;
            }
            Ok(())
        })?;
        Ok(())
    }
}
