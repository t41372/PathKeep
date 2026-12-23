//! One pinned Records search. Activity order streams directly. Relevance
//! needs every root's best proof before the first card, and a retry must
//! establish which replacements are safe to name before showing a result.
use super::{
    candidates::{self, Candidates},
    catalog::Catalog,
    delivery::{Delivery, Sink},
    expression::Expression,
    index::Opened,
    rank::{Proof, Rank},
    spelling::Retries,
    stream::{Order, Scan, ScreenQuery},
};
use crate::{Archive, Result};
use tantivy::Searcher;
use vault_store::CancelToken;

#[derive(Default)]
pub(super) struct Ranking {
    pub roots: Vec<(Rank, String)>,
    pub proof: Proof,
}

pub(super) struct Records<'a> {
    pub archive: &'a Archive,
    pub q: &'a ScreenQuery,
    pub cancel: &'a CancelToken,
    pub opened: &'a Opened,
    pub searcher: &'a Searcher,
    pub catalog: &'a Catalog,
}

impl Records<'_> {
    pub fn run(&self, expr: &Expression, send: &mut Sink<'_>) -> Result<()> {
        let mut delivery = Delivery::new(false, self.catalog.total, send);
        self.attempt(expr, &mut delivery)?;
        if delivery.conversations == 0
            && let Some(mut retries) = Retries::new(self.archive, expr)?
        {
            delivery.begin_retry()?;
            for distance in 1..=2 {
                let Some(changes) =
                    retries.expand(self.opened, self.searcher, &self.q.roles, distance, || {
                        self.cancel.check()?;
                        delivery.matching()
                    })?
                else {
                    continue;
                };
                let retry = Expression::parse(&self.q.query, changes)?;
                self.attempt(&retry, &mut delivery)?;
                if delivery.conversations > 0 {
                    break;
                }
            }
        }
        let filtered = self.q.filtered()
            || expr.understood.after.is_some()
            || expr.understood.before.is_some();
        if self.catalog.lag > 0 {
            return delivery.end(filtered, self.catalog.lag, false, (0, 0));
        }
        let (conversations, folders, unlisted) = self.archive.partly_read_in(self.catalog)?;
        let complete = conversations == 0 && folders == 0 && !unlisted;
        delivery.end(filtered, 0, complete, (conversations, folders))
    }

    fn attempt(&self, expr: &Expression, out: &mut Delivery<'_>) -> Result<()> {
        let mut catalog = self.catalog.clone();
        let candidates = candidates::select(
            self.opened,
            self.searcher,
            &expr.body,
            &self.q.roles,
            self.cancel,
            || out.matching(),
        )?;
        let title_matcher = if expr.title.empty() { &expr.body } else { &expr.title };
        if let Candidates::Counted(map) = &candidates
            && map.len() <= 128
            && let Some(titles) =
                candidates::titles(self.searcher, self.opened, title_matcher, self.cancel)?
        {
            catalog.restrict(self.archive, map.keys().copied().collect(), titles)?;
        }
        let scan = Scan { archive: self.archive, expr, roles: &self.q.roles, cancel: self.cancel };
        let relevance = self.q.order == Order::Relevance;
        if relevance || out.retry {
            out.ranking = Some(Ranking::default());
        }
        while let Some(batch) = catalog.next(self.archive)? {
            for root in &batch.roots {
                scan.group(root, &batch, &candidates, false, None, out)?;
            }
        }
        let Some(mut ranked) = out.ranking.take() else {
            return Ok(());
        };
        if ranked.roots.is_empty() {
            return Ok(());
        }
        if out.retry {
            out.spellings(&ranked.proof.changes())?;
        }
        if relevance {
            // Stable sort retains the catalog's activity order within ties.
            ranked.roots.sort_by_key(|(rank, _)| std::cmp::Reverse(*rank));
        }
        for chunk in ranked.roots.chunks(96) {
            self.cancel.check()?;
            let ids = chunk.iter().map(|(_, id)| id.clone()).collect::<Vec<_>>();
            let batch = catalog.page(self.archive, &ids)?;
            for root in &batch.roots {
                scan.group(root, &batch, &candidates, false, None, out)?;
            }
        }
        Ok(())
    }
}
