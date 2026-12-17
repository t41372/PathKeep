//! Pair a conversation's replies with the person's next message across its owned sources.
//! Global message clusters and calendar clipping belong to the report.
use super::{
    clock::{Cluster, PRESENCE_GAP_MS},
    facts::Brief,
};
use crate::{chats::facts::Turn, query::operation};
use vault_store::params;

// Physical sources use hexadecimal IDs. These pages belong to the entire publication.
pub(super) const PAGE_SOURCE: &str = "reading";

/// Owned members can be published out of time order. Merge only their dated messages
/// and native settles to pair each settle with the next message in this conversation.
#[derive(Default)]
pub(crate) struct ReadingTimes {
    messages: Vec<i64>,
    settles: Vec<i64>,
}

impl ReadingTimes {
    pub(super) fn observe(&mut self, t: &Turn) {
        self.messages.extend(t.work.messages.iter().filter_map(|m| m.at));
        self.settles.extend(&t.work.settles);
    }

    pub fn publish(
        mut self,
        publication: &str,
        s: &mut crate::chats::inserts::Inserts<'_, '_>,
    ) -> vault_store::Result<()> {
        self.messages.sort_unstable();
        self.settles.sort_unstable();
        let mut settles = self.settles.into_iter().peekable();
        let mut intervals = Vec::new();
        for end in self.messages {
            let mut first = None;
            while let Some(start) = settles.next_if(|start| *start <= end) {
                if start >= end.saturating_sub(PRESENCE_GAP_MS) {
                    first.get_or_insert(start);
                }
            }
            if let Some(start) = first
                && start < end
            {
                intervals.push((start, end));
            }
        }
        for (page, spans) in intervals.chunks(512).enumerate() {
            // These intervals are already paired within one conversation. Reading pages
            // participate only in the presence union, including when a range cuts them.
            let summary = Brief {
                presence: spans
                    .iter()
                    .map(|&(start, end)| Cluster::new(start, Some(end)))
                    .collect(),
                ..Default::default()
            };
            // No events: an empty list, so a report that cuts this page reads nothing from it.
            s.execute(
                "INSERT INTO ah_insight_detail(publication,source,page,detail) VALUES(?1,?2,?3,x'00')",
                params![publication, PAGE_SOURCE, page as i64],
            )?;
            s.execute(
                "INSERT INTO ah_insight_page(publication,source,page,lo,hi,undated,brief)
                VALUES(?1,?2,?3,?4,?5,0,?6)",
                params![
                    publication,
                    PAGE_SOURCE,
                    page as i64,
                    spans[0].0,
                    spans[spans.len() - 1].1,
                    postcard::to_allocvec(&summary).map_err(operation)?
                ],
            )?;
        }
        Ok(())
    }
}
