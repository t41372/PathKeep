//! Responsibilities: distinguish retained-storage failures from native decoder limitations.
//! Not responsible for: interpreting the native transport or authorizing source reads.
use crate::{Archive, Result, read_model::JobControl};
use std::{
    cell::RefCell,
    io::{self, Read},
    rc::Rc,
};

/// The capture coordinator may replay the bytes authenticated by the sealing
/// pass until this file is published. All other readers use archive evidence.
#[derive(Clone, Copy)]
pub(crate) struct RevisionInput<'a> {
    pub id: i64,
    pub verified: Option<&'a [u8]>,
}
impl From<i64> for RevisionInput<'_> {
    fn from(id: i64) -> Self {
        Self { id, verified: None }
    }
}
impl<'a> RevisionInput<'a> {
    pub fn for_revision(self, id: i64) -> Self {
        if self.id == id { self } else { id.into() }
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
