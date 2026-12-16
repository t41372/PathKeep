//! Responsibilities: when a build starts a new index (no index yet, one made for another list
//! of conversations, or one in the format before pieces), find the vectors of the index it
//! replaces by text, so a text already embedded with the same model is copied, not sent again.
//! Not responsible for: an index that is updated in place (`pass::Earlier::InPlace`).
//! Failure modes: a page cache holds one page, so copying never loads every vector into
//! memory; a key whose page is shorter than its record is refused.
use super::{Manifest, pieces};
use agent_history::search::SemanticFiles;
use anyhow::{Result, ensure};
use std::collections::HashMap;
use vault_store::CancelToken;

enum Source<'a> {
    None,
    /// Format 1: one directory whose `vectors-N` pages hold the key, scale and codes of each
    /// vector, a page ending at the first record past 1 MiB.
    Single {
        generation: String,
        stride: usize,
        slots: HashMap<[u8; 32], (u32, usize)>,
    },
    Pieces {
        vectors: pieces::Vectors<'a>,
        slots: HashMap<[u8; 32], u32>,
    },
}
pub(super) struct Previous<'a> {
    files: &'a SemanticFiles,
    dimension: usize,
    source: Source<'a>,
    cached: Option<(u32, Vec<u8>)>,
}
impl<'a> Previous<'a> {
    pub fn none(files: &'a SemanticFiles) -> Self {
        Self { files, dimension: 0, source: Source::None, cached: None }
    }
    /// The vectors of `index`, which the caller has checked was made with the same model.
    pub fn load(files: &'a SemanticFiles, index: &Manifest, cancel: &CancelToken) -> Result<Self> {
        let dimension = index.generation.dimension;
        let source = if index.format < super::FORMAT {
            let stride = dimension + 36;
            let mut slots = HashMap::new();
            for page in 0..index.vector_pages {
                cancel.check()?;
                let bytes =
                    files.read(Some(&index.generation.generation), &format!("vectors-{page}"))?;
                ensure!(bytes.len() % stride == 0, "incomplete serving vector page");
                for (i, record) in bytes.chunks_exact(stride).enumerate() {
                    slots.insert(record[..32].try_into()?, (page, i * stride));
                }
            }
            Source::Single { generation: index.generation.generation.clone(), stride, slots }
        } else {
            let mut slots = HashMap::new();
            let mut n = 0u32;
            for piece in &index.pieces {
                pieces::each_page(
                    files,
                    &piece.name,
                    pieces::KEYS,
                    u64::from(piece.vectors),
                    |data| {
                        cancel.check()?;
                        for key in data.chunks_exact(32) {
                            slots.entry(key.try_into()?).or_insert(n);
                            n += 1;
                        }
                        Ok(())
                    },
                )?;
            }
            Source::Pieces { vectors: pieces::vectors(files, &index.pieces, dimension), slots }
        };
        Ok(Self { files, dimension, source, cached: None })
    }
    /// The vectors' dimension, or 0 without vectors.
    pub fn dimension(&self) -> usize {
        self.dimension
    }
    pub fn contains(&self, key: &[u8; 32]) -> bool {
        match &self.source {
            Source::None => false,
            Source::Single { slots, .. } => slots.contains_key(key),
            Source::Pieces { slots, .. } => slots.contains_key(key),
        }
    }
    /// The scale and codes of the vector for `key`, as a piece stores them.
    pub fn codes(&mut self, key: &[u8; 32]) -> Result<Option<&[u8]>> {
        match &mut self.source {
            Source::None => Ok(None),
            Source::Single { generation, stride, slots } => {
                let Some(&(page, offset)) = slots.get(key) else { return Ok(None) };
                if self.cached.as_ref().is_none_or(|(p, _)| *p != page) {
                    let data = self.files.read(Some(generation), &format!("vectors-{page}"))?;
                    self.cached = Some((page, data));
                }
                let data = &self.cached.as_ref().unwrap().1;
                ensure!(data.len() >= offset + *stride, "incomplete serving vector page");
                Ok(Some(&data[offset + 32..offset + *stride]))
            }
            Source::Pieces { vectors, slots } => match slots.get(key) {
                Some(&n) => Ok(Some(vectors.codes(n)?)),
                None => Ok(None),
            },
        }
    }
}
