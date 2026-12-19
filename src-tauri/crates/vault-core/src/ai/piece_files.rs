//! Responsibilities: the storage the semantic indexes share. An index publishes a manifest
//! naming immutable pieces; a piece is a directory of record families, each stored as pages of
//! a fixed number of records, so record `n` is read without the pages before it. This module
//! reads and writes those pages through the index's files, finds a vector's key and int8 codes
//! by its number across a list of pieces, measures pieces on disk, lists them, and removes the
//! ones a publication does not name.
//! Not responsible for: what a piece holds, when pieces merge, or which pieces a publication
//! names (the index: `conversation_vectors`, `page_vectors`).
//! Failure modes: a page of another length than its record count says (a torn or foreign
//! file) is refused; a record or vector number outside the pieces is refused, never read from
//! another piece.
use anyhow::{Context, Result, ensure};
use std::{fs, path::Path};

/// The size a page is filled to.
pub(crate) const PAGE_BYTES: usize = 1024 * 1024;
use vault_crypto::PIECE_DIRECTORY_PREFIX as PIECE_PREFIX;
pub(crate) use vault_crypto::valid_piece_directory as valid_piece_name;

/// Where an index keeps its manifest and pieces: plain files, or encrypted with its key.
pub(crate) trait PieceFiles {
    fn path(&self) -> &Path;
    /// A file of piece `piece`, or of the index itself when `None`.
    fn read(&self, piece: Option<&str>, name: &str) -> Result<Vec<u8>>;
    fn write(&self, piece: Option<&str>, name: &str, data: &[u8]) -> Result<()>;
}
impl PieceFiles for vault_crypto::SealedFiles {
    fn path(&self) -> &Path {
        vault_crypto::SealedFiles::path(self)
    }
    fn read(&self, piece: Option<&str>, name: &str) -> Result<Vec<u8>> {
        Ok(vault_crypto::SealedFiles::read(self, piece, name)?)
    }
    fn write(&self, piece: Option<&str>, name: &str, data: &[u8]) -> Result<()> {
        Ok(vault_crypto::SealedFiles::write(self, piece, name, data)?)
    }
}
impl PieceFiles for agent_history::search::SemanticFiles {
    fn path(&self) -> &Path {
        agent_history::search::SemanticFiles::path(self)
    }
    fn read(&self, piece: Option<&str>, name: &str) -> Result<Vec<u8>> {
        Ok(agent_history::search::SemanticFiles::read(self, piece, name)?)
    }
    fn write(&self, piece: Option<&str>, name: &str, data: &[u8]) -> Result<()> {
        Ok(agent_history::search::SemanticFiles::write(self, piece, name, data)?)
    }
}

/// A name no earlier publication had.
pub(crate) fn publication_name() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("random publication name: {e}"))?;
    Ok(format!("{PIECE_PREFIX}{}", hex::encode(bytes)))
}

/// One family of fixed-size records, stored as pages of `per_page` records each.
#[derive(Clone, Copy)]
pub(crate) struct Family {
    name: &'static str,
    pub(crate) stride: usize,
}
impl Family {
    pub(crate) const fn new(name: &'static str, stride: usize) -> Self {
        Self { name, stride }
    }
    pub(crate) fn per_page(self) -> u64 {
        (PAGE_BYTES / self.stride).max(1) as u64
    }
    fn pages(self, records: u64) -> u64 {
        records.div_ceil(self.per_page())
    }
    fn file(self, page: u64) -> String {
        format!("{}-{page}", self.name)
    }
}
/// The content hash of each vector's text.
pub(crate) const KEYS: Family = Family::new("keys", 32);
/// The scale (f32, little-endian) and int8 codes of each vector.
pub(crate) fn codes(dimension: usize) -> Family {
    Family::new("codes", dimension + 4)
}

/// Read page `page` of a family holding `records` records, checking its length.
pub(crate) fn page(
    files: &impl PieceFiles,
    dir: &str,
    family: Family,
    records: u64,
    page: u64,
) -> Result<Vec<u8>> {
    let per = family.per_page();
    ensure!(page * per < records, "semantic index page out of range");
    let data = files.read(Some(dir), &family.file(page))?;
    let expected = (records - page * per).min(per) as usize * family.stride;
    ensure!(data.len() == expected, "incomplete semantic index page");
    Ok(data)
}
/// Every page of a family in order.
pub(crate) fn each_page(
    files: &impl PieceFiles,
    dir: &str,
    family: Family,
    records: u64,
    mut visit: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    for n in 0..family.pages(records) {
        visit(&page(files, dir, family, records, n)?)?;
    }
    Ok(())
}

/// Random access to one family of one piece, keeping the page read last.
pub(crate) struct Records<'a, F> {
    files: &'a F,
    dir: String,
    family: Family,
    records: u64,
    cached: Option<(u64, Vec<u8>)>,
}
impl<'a, F: PieceFiles> Records<'a, F> {
    pub(crate) fn new(files: &'a F, dir: &str, family: Family, records: u64) -> Self {
        Self { files, dir: dir.to_owned(), family, records, cached: None }
    }
    pub(crate) fn get(&mut self, n: u64) -> Result<&[u8]> {
        ensure!(n < self.records, "semantic index record out of range");
        let (number, offset) = (n / self.family.per_page(), n % self.family.per_page());
        if self.cached.as_ref().is_none_or(|(p, _)| *p != number) {
            let data = page(self.files, &self.dir, self.family, self.records, number)?;
            self.cached = Some((number, data));
        }
        let data = &self.cached.as_ref().unwrap().1;
        let start = offset as usize * self.family.stride;
        Ok(&data[start..start + self.family.stride])
    }
    fn forget(&mut self) {
        self.cached = None;
    }
}

/// Pieces whose page read last stays cached in `Vectors`.
const CACHED_PIECES: usize = 4;

/// The vectors of a list of pieces, by number: a piece's vectors follow those before it.
pub(crate) struct Vectors<'a, F> {
    pieces: Vec<PieceVectors<'a, F>>,
    /// The pieces read last, the latest first: only these keep their page cached. Reading every
    /// vector in order (a merge) kept a page of every piece until the end, a megabyte or two
    /// each; a few pieces still serve an update that looks up url rows' vectors in one piece
    /// and now and then in a later one.
    recent: Vec<usize>,
}
/// One piece's vectors: the number of its first, its keys, its codes.
struct PieceVectors<'a, F> {
    first: u32,
    keys: Records<'a, F>,
    codes: Records<'a, F>,
}
impl<'a, F: PieceFiles> Vectors<'a, F> {
    /// `pieces` lists each piece's directory and vector count, in publication order.
    pub(crate) fn new<'p>(
        files: &'a F,
        pieces: impl IntoIterator<Item = (&'p str, u32)>,
        dimension: usize,
    ) -> Self {
        let mut first = 0;
        let mut out = Vec::new();
        for (name, vectors) in pieces.into_iter().filter(|(_, vectors)| *vectors > 0) {
            let n = u64::from(vectors);
            out.push(PieceVectors {
                first,
                keys: Records::new(files, name, KEYS, n),
                codes: Records::new(files, name, codes(dimension), n),
            });
            first += vectors;
        }
        Self { pieces: out, recent: Vec::with_capacity(CACHED_PIECES + 1) }
    }
    fn locate(&mut self, n: u32) -> Result<(&mut PieceVectors<'a, F>, u64)> {
        let i = self.pieces.partition_point(|piece| piece.first <= n);
        let i = i.checked_sub(1).context("semantic index vector out of range")?;
        if self.recent.first() != Some(&i) {
            self.recent.retain(|&r| r != i);
            self.recent.insert(0, i);
            if self.recent.len() > CACHED_PIECES {
                let oldest = self.recent.pop().expect("more than the cached pieces");
                let piece = &mut self.pieces[oldest];
                piece.keys.forget();
                piece.codes.forget();
            }
        }
        let piece = &mut self.pieces[i];
        let local = u64::from(n - piece.first);
        Ok((piece, local))
    }
    pub(crate) fn key(&mut self, n: u32) -> Result<[u8; 32]> {
        let (piece, local) = self.locate(n)?;
        Ok(piece.keys.get(local)?.try_into()?)
    }
    /// The scale and codes, as a piece stores them.
    pub(crate) fn codes(&mut self, n: u32) -> Result<&[u8]> {
        let (piece, local) = self.locate(n)?;
        piece.codes.get(local)
    }
}

/// Where a new piece's pages go: the index's files, under the piece's own directory.
pub(crate) struct Out<'a, F> {
    pub(crate) files: &'a F,
    pub(crate) name: String,
}
/// Buffers one family's records and writes each page once it is full.
pub(crate) struct Sink {
    family: Family,
    buffer: Vec<u8>,
    page: u64,
    pub(crate) records: u64,
}
impl Sink {
    pub(crate) fn new(family: Family) -> Self {
        Self { family, buffer: Vec::new(), page: 0, records: 0 }
    }
    pub(crate) fn push(&mut self, out: &Out<'_, impl PieceFiles>, record: &[&[u8]]) -> Result<()> {
        let before = self.buffer.len();
        for part in record {
            self.buffer.extend_from_slice(part);
        }
        ensure!(self.buffer.len() - before == self.family.stride, "semantic index record size");
        self.records += 1;
        if self.records % self.family.per_page() == 0 {
            self.flush(out)?;
        }
        Ok(())
    }
    pub(crate) fn flush(&mut self, out: &Out<'_, impl PieceFiles>) -> Result<()> {
        if !self.buffer.is_empty() {
            out.files.write(Some(&out.name), &self.family.file(self.page), &self.buffer)?;
            self.buffer.clear();
            self.page += 1;
        }
        Ok(())
    }
}
/// A private directory for a new piece under the index; it is removed when dropped unless
/// the publication that names it keeps it.
pub(crate) fn new_piece<F: PieceFiles>(files: &F) -> Result<(Out<'_, F>, tempfile::TempDir)> {
    fs::create_dir_all(files.path())?;
    let temp = tempfile::Builder::new().prefix(PIECE_PREFIX).tempdir_in(files.path())?;
    let name = temp.path().file_name().unwrap().to_string_lossy().into_owned();
    Ok((Out { files, name }, temp))
}

/// Bytes on disk under a directory. A running build replaces and removes files while this
/// counts: one gone meanwhile, or the whole directory, counts as nothing.
pub(crate) fn bytes(dir: &Path) -> Result<u64> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e.into()),
    };
    let mut total = 0;
    for entry in entries {
        match entry?.metadata() {
            Ok(m) if m.is_file() => total += m.len(),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(total)
}
/// The piece directories under an index, published or not.
pub(crate) fn directories(root: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e.into()),
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(PIECE_PREFIX) {
            continue;
        }
        // A stopped build's directory can go while this lists.
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => out.push(name),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(out)
}
/// Remove every piece directory the published list does not name: retired pieces, and what
/// a build that stopped halfway left behind. Called under the index's publication lock.
pub(crate) fn sweep<'p>(root: &Path, published: impl IntoIterator<Item = &'p str> + Clone) {
    let names = match directories(root) {
        Ok(names) => names,
        Err(e) => {
            return eprintln!("Listing semantic index pieces under {}: {e:#}", root.display());
        }
    };
    for name in names.into_iter().filter(|n| !published.clone().into_iter().any(|p| p == n)) {
        if let Err(e) = fs::remove_dir_all(root.join(&name)) {
            eprintln!("Retiring semantic index piece {name}: {e}");
        }
    }
}

/// The bytes a removal would free and a stamp for detecting changes of the same size.
/// The caller supplies the owned roots in a stable order. A build can retire a temporary
/// file while Settings lists it. No vector content is read.
pub(crate) fn inventory(roots: impl IntoIterator<Item = std::path::PathBuf>) -> Result<(u64, u64)> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut bytes = 0;
    let mut signature = DefaultHasher::new();
    for path in roots {
        for entry in walkdir::WalkDir::new(path).follow_root_links(false).sort_by_file_name() {
            let (entry, meta) = match entry.and_then(|e| e.metadata().map(|m| (e, m))) {
                Ok(pair) => pair,
                Err(e)
                    if e.io_error().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
                {
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            entry.path().hash(&mut signature);
            meta.modified()?.hash(&mut signature);
            meta.len().hash(&mut signature);
            if meta.is_file() {
                bytes += meta.len();
            }
        }
    }
    Ok((bytes, signature.finish()))
}
