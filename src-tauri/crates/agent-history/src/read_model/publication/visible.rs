//! Sparse rank/select bitmaps for native records with reader parts and structural boundaries.
//! Turn ownership and token accounting do not participate in these ranks.
use super::*;
use crate::Archive;
use vault_store::Session;
#[derive(Serialize, Deserialize)]
struct RankBlock {
    first: u64,
    before: u64,
    mask: [u8; 32],
}

pub(super) struct Builder {
    blocks: pages::Buffer,
    nonempty: pages::Buffer,
    counted: u64,
    before: u64,
    mask: [u8; 32],
    used: usize,
}
impl Default for Builder {
    fn default() -> Self {
        Self {
            blocks: pages::Buffer::new(RANK, pages::META_BYTES),
            nonempty: pages::Buffer::new(NONEMPTY, pages::META_BYTES),
            counted: 0,
            before: 0,
            mask: [0; 32],
            used: 0,
        }
    }
}
impl Builder {
    pub fn add(&mut self, a: &Archive, owner: &str, entry: &Entry) -> Result<()> {
        if self.used == 256 {
            self.flush(a, owner)?;
        }
        if entry.visible {
            self.mask[self.used / 8] |= 1 << (self.used % 8);
        }
        self.used += 1;
        Ok(())
    }
    pub fn flush(&mut self, a: &Archive, owner: &str) -> Result<()> {
        if self.used == 0 {
            return Ok(());
        }
        let first = self.blocks.len() * 256;
        let mask = std::mem::take(&mut self.mask);
        self.blocks.push(a, owner, &RankBlock { first, before: self.before, mask })?;
        if mask.iter().any(|b| *b != 0) {
            self.nonempty.push(a, owner, &(self.before, self.counted))?;
        }
        self.counted += 1;
        self.before += mask.iter().map(|b| u64::from(b.count_ones())).sum::<u64>();
        self.used = 0;
        Ok(())
    }
    pub fn finish(&mut self, a: &Archive, owner: &str) -> Result<(i64, i64, i64)> {
        self.flush(a, owner)?;
        self.blocks.flush(a, owner)?;
        self.nonempty.flush(a, owner)?;
        Ok((self.counted as i64, self.before as i64, self.nonempty.len() as i64))
    }
}
pub(super) fn prefix(tx: &Session<'_>, owner: &str, end: i64) -> vault_store::Result<i64> {
    if end == 0 {
        return Ok(0);
    }
    let rank = (end as u64 - 1) / 256;
    let (page_start, blocks) = pages::in_snapshot::<RankBlock>(tx, owner, RANK, rank)?;
    let block = blocks
        .get((rank - page_start) as usize)
        .filter(|b| b.first == rank * 256)
        .ok_or_else(|| crate::query::operation(pages::invalid("rank block")))?;
    Ok((block.before
        + (0..end as u64 - block.first)
            .filter(|&n| block.mask[n as usize / 8] & (1 << (n % 8)) != 0)
            .count() as u64) as i64)
}
impl Archive {
    /// Seeks in displayable-record order. Structural compaction and context-edit markers
    /// remain reachable even when their native representation has no readable text.
    pub fn reader_visible_window(
        &self,
        h: &ReaderPublication,
        branch: Option<&str>,
        first: u64,
        count: usize,
        job: &JobControl,
    ) -> Result<Vec<DisplayRow>> {
        let _guard = self.jobs.enter_window(&job.cancel)?;
        self.at_head(h, || {
            let mut window = Window::default();
            self.append_visible_window(h, branch, first, count, job, &mut window)?;
            window.read(self, false, job)
        })
    }
    pub(crate) fn append_visible_window(
        &self,
        h: &ReaderPublication,
        branch: Option<&str>,
        first: u64,
        count: usize,
        job: &JobControl,
        window: &mut Window,
    ) -> Result<()> {
        read::window_limit(first, count)?;
        for (owner, start, n) in self.line_runs(h, branch, first, count, true)? {
            let lo = first.saturating_sub(start);
            let hi = (first + count as u64 - start).min(n);
            let (marker, ranges) = self.selected_visible_ranges(&owner, lo, hi)?;
            if let Some(n) = marker {
                let (info, _) = self.version_info(&owner)?;
                window.marker(DisplayRow {
                    diffs: vec![],
                    source_id: info.source_id,
                    ordinal: PhysicalOrdinal(n),
                    native_id: None,
                    parent_id: None,
                    kind: "unresolved_parent".into(),
                    role: None,
                    timestamp: None,
                    parts: vec![],
                    record_bytes: 0,
                    truncated: false,
                    tokens_before: None,
                    boundary: Some(StructuralBoundary {
                        kind: BoundaryKind::UnresolvedParent,
                        tokens_before: None,
                    }),
                });
            }
            for (lo, hi) in ranges {
                self.append_visible(&owner, lo, hi, job, window)?;
            }
        }
        Ok(())
    }
    pub(super) fn append_visible(
        &self,
        owner: &str,
        lo: u64,
        hi: u64,
        job: &JobControl,
        window: &mut Window,
    ) -> Result<()> {
        let extent = Extents::load(self, owner, job)?;
        if hi > extent.visible
            || lo >= hi
            || extent.nonempty == 0
            || extent.blocks != extent.records.div_ceil(256)
        {
            return Err(Error::ReaderRebuildRequired);
        }
        let summary = |n| -> Result<(u64, u64)> {
            let (start, rows) = pages::load::<(u64, u64)>(self, owner, NONEMPTY, n, job)
                .map_err(navigation_error)?;
            Ok(rows[(n - start) as usize])
        };
        let (mut low, mut high) = (0, extent.nonempty);
        while low < high {
            let mid = low + (high - low) / 2;
            if summary(mid)?.0 <= lo { low = mid + 1 } else { high = mid }
        }
        let start = low.checked_sub(1).ok_or(Error::ReaderRebuildRequired)?;
        let mut ordinals = Vec::with_capacity((hi - lo) as usize);
        for n in start..extent.nonempty {
            let (before, block) = summary(n)?;
            if before >= hi {
                break;
            }
            let (offset, rows) = pages::load::<RankBlock>(self, owner, RANK, block, job)
                .map_err(navigation_error)?;
            let rank = &rows[(block - offset) as usize];
            if block >= extent.blocks || rank.first != block * 256 || rank.before != before {
                return Err(Error::ReaderRebuildRequired);
            }
            let base = rank.first;
            let mask = rank.mask;
            let mut visible = before;
            for bit in 0..256 {
                if mask[bit / 8] & (1 << (bit % 8)) != 0 {
                    if (lo..hi).contains(&visible) {
                        ordinals.push(base + bit as u64);
                    }
                    visible += 1;
                }
            }
        }
        if ordinals.len() as u64 != hi - lo {
            return Err(Error::ReaderRebuildRequired);
        }
        window.physical(owner, ordinals);

        Ok(())
    }
}

/// A prompt builder walks ordinals in order and reuses the decoded rank page.
#[derive(Default)]
pub(crate) struct RankCursor {
    first: u64,
    blocks: Vec<RankBlock>,
}
impl RankCursor {
    pub(crate) fn at(
        &mut self,
        s: &Session<'_>,
        owner: &str,
        n: u64,
    ) -> vault_store::Result<Option<u64>> {
        let block = n / 256;
        if !(self.first..self.first + self.blocks.len() as u64).contains(&block) {
            (self.first, self.blocks) = pages::in_snapshot(s, owner, RANK, block)?;
        }
        let b = &self.blocks[(block - self.first) as usize];
        let bit = (n % 256) as usize;
        if b.mask[bit / 8] & (1 << (bit % 8)) == 0 {
            return Ok(None);
        }
        let whole: u64 = b.mask[..bit / 8].iter().map(|x| u64::from(x.count_ones())).sum();
        let partial = b.mask[bit / 8] & ((1u16 << (bit % 8)) - 1) as u8;
        Ok(Some(b.before + whole + u64::from(partial.count_ones())))
    }
}
