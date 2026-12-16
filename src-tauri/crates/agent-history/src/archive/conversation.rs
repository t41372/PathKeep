//! Responsibilities: bind a source publication to its own content-derived conversation key.
//! Not responsible for: reading live files, resolving foreign identities or user state.
use super::{Archive, RetainedInput};
use crate::{
    Result, SessionMetadata,
    adapters::{adapter, common, identity::ConversationKey},
};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    io::{BufRead, BufReader, Read},
    rc::Rc,
};

impl Archive {
    pub(crate) fn conversation_key(
        &self,
        source_id: &str,
        input: super::RevisionInput<'_>,
        metadata: &SessionMetadata,
    ) -> Result<ConversationKey> {
        if let Some(key) = input.key {
            return Ok(key.clone());
        }
        let source = input.source(self, source_id)?;
        let error = Rc::new(RefCell::new(None));
        let raw = RetainedInput { reader: input.open(self, None)?, error: error.clone() };
        let first = common::decoded_reader(Box::new(raw), &source.relative_path)
            .and_then(|reader| first_record(reader));
        if let Some(error) = error.borrow_mut().take() {
            return Err(error.into());
        }
        // Low-level producers may publish their own interpretation of an opaque
        // native transport. Identity must not discard otherwise retained evidence.
        // The normal capture path never publishes a failed decoder's interpretation.
        let (digest, first) = match first {
            Ok(first) => first,
            Err(_) => first_record(input.open(self, None)?)?,
        };
        let mut key = adapter(source.harness.parse()?).conversation_key(
            metadata,
            source_id,
            &source.relative_path,
            &digest,
            &first,
        );
        key.first_record_digest = digest;
        Ok(key)
    }
}

fn first_record(reader: Box<dyn Read + '_>) -> Result<(String, serde_json::Value)> {
    let mut reader = BufReader::new(reader);
    let mut first = FirstRecord::default();
    while !first.complete {
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            break;
        }
        let n = first.observe(bytes);
        reader.consume(n);
    }
    Ok(first.finish())
}

/// Accumulates precisely the decoded first line, including its terminator,
/// even when the decoder supplies it across buffer boundaries.
#[derive(Default)]
pub(crate) struct FirstRecord {
    digest: Sha256,
    bytes: Vec<u8>,
    oversized: bool,
    pub complete: bool,
}
impl FirstRecord {
    pub fn observe(&mut self, bytes: &[u8]) -> usize {
        if self.complete {
            return 0;
        }
        let n = bytes.iter().position(|b| *b == b'\n').map_or(bytes.len(), |i| i + 1);
        self.complete = bytes[..n].ends_with(b"\n");
        self.digest.update(&bytes[..n]);
        if !self.oversized && self.bytes.len() + n <= 16 << 20 {
            self.bytes.extend_from_slice(&bytes[..n]);
        } else {
            self.oversized = true;
            self.bytes.clear();
        }
        n
    }
    pub fn finish(self) -> (String, serde_json::Value) {
        (
            hex::encode(self.digest.finalize()),
            serde_json::from_slice(&self.bytes).unwrap_or_default(),
        )
    }
}
