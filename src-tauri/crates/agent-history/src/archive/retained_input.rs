//! Responsibilities: distinguish retained-storage failures from native decoder limitations.
//! Not responsible for: interpreting the native transport or authorizing source reads.
use crate::{Archive, Result, read_model::JobControl};
use std::{
    cell::RefCell,
    io::{self, Read},
    rc::Rc,
};

/// A capture can supply the checked source bytes or the key from its parse.
/// A different revision always opens its own retained evidence.
#[derive(Clone, Copy)]
pub(crate) struct RevisionInput<'a> {
    pub id: i64,
    pub key: Option<&'a crate::adapters::identity::ConversationKey>,
    pub verified: Option<&'a [u8]>,
    pub committed: Option<&'a (super::RevisionInfo, super::SourceInfo)>,
}
impl From<i64> for RevisionInput<'_> {
    fn from(id: i64) -> Self {
        Self { id, key: None, verified: None, committed: None }
    }
}
impl<'a> RevisionInput<'a> {
    pub fn for_revision(self, id: i64) -> Self {
        if self.id == id { self } else { id.into() }
    }
    pub fn revision(self, archive: &Archive) -> Result<super::RevisionInfo> {
        match self.committed {
            Some((info, _)) => Ok(info.clone()),
            None => archive.revision(self.id),
        }
    }

    pub fn source(self, archive: &Archive, id: &str) -> Result<super::SourceInfo> {
        match self.committed {
            Some((_, source)) if source.id == id => Ok(source.clone()),
            _ => archive.source(id),
        }
    }

    pub fn open(self, archive: &Archive, job: Option<&JobControl>) -> Result<Box<dyn Read + 'a>> {
        if let Some(bytes) = self.verified {
            return Ok(Box::new(io::Cursor::new(bytes)));
        }
        let raw = archive.raw_reader(self.id)?;
        Ok(Box::new(if let Some(job) = job { raw.with_scan_control(job) } else { raw }))
    }
}

pub(crate) struct RetainedInput<R> {
    pub reader: R,
    pub error: Rc<RefCell<Option<io::Error>>>,
}

impl<R: Read> Read for RetainedInput<R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        match self.reader.read(output) {
            Ok(size) => Ok(size),
            Err(error) => {
                *self.error.borrow_mut() = Some(error);
                Err(io::Error::other("archive evidence read failed"))
            }
        }
    }
}
