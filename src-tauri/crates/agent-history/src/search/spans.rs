//! Assemble one searchable record at a time from a pinned version's sparse spans.
//! Candidate selection and matching belong to the caller.
use super::{Role, expression::Part, schema::EventDocument};
use crate::{
    Archive, Result,
    adapters::interpretation::AuthoredClass,
    read_model::{JobControl, PartKind},
};

impl Archive {
    pub(super) fn visit_search_records(
        &self,
        owner: &str,
        wanted: Option<&[i64]>,
        job: &JobControl,
        mut visit: impl FnMut(EventDocument) -> Result<()>,
    ) -> Result<()> {
        let mut record = EventDocument { ordinal: -1, native_id: None, parts: vec![] };
        self.visit_authored_spans(owner, wanted, job, |span| {
            let role = match span.class {
                AuthoredClass::User => Role::User,
                AuthoredClass::Agent => Role::Agent,
                AuthoredClass::Thinking => Role::Thinking,
                _ => return Err(crate::Error::ReaderRebuildRequired),
            };
            let n = span.ordinal as i64;
            if record.ordinal != n && !record.parts.is_empty() {
                visit(std::mem::replace(
                    &mut record,
                    EventDocument { ordinal: n, native_id: None, parts: vec![] },
                ))?;
            }
            record.ordinal = n;
            record.parts.push(Part {
                role: Some(role),
                kind: if role == Role::Thinking { PartKind::Thinking } else { PartKind::Text },
                text: span.text,
            });
            Ok(())
        })?;
        if !record.parts.is_empty() {
            visit(record)?
        }
        Ok(())
    }
}
