//! Responsibilities: where the browsing semantic index stands in the two change feeds it
//! follows: the archive's page changes (a page's address, a title, its visits) and
//! Intelligence's enrichment changes (a page's readable title, summary, text); which pages
//! changed after a position; and each feed's origin, the database its numbers count in.
//! Not responsible for: reading the texts of those pages (`super::texts`), or the writes that
//! number a change (`archive::search_documents`, `enrichment::record_enrichment_change`).
//! Failure modes: a position is read in the snapshot its changes are read in, so a change
//! committed meanwhile is after the position, never between; numbers of another database (an
//! archive restored or moved in, an Intelligence database made again) are never compared, so
//! another origin means every page is read again.
use anyhow::Result;
use serde::{Deserialize, Serialize};
use vault_store::Db;
use vault_store::params_owned as params;

/// A place in one feed: the database's origin and the last number read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Position {
    pub origin: String,
    pub seq: i64,
}
/// A place in both feeds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Positions {
    pub archive: Position,
    pub intelligence: Position,
}
impl Positions {
    /// Both feeds are in the databases `other` read.
    pub(crate) fn same_origins(&self, other: &Positions) -> bool {
        self.archive.origin == other.archive.origin
            && self.intelligence.origin == other.intelligence.origin
    }
}

const ARCHIVE_ORIGIN: &str =
    "SELECT COALESCE((SELECT value FROM archive_meta WHERE name='runOrigin'),'')";
const ARCHIVE_HEAD: &str = "SELECT COALESCE(MAX(last_seq),0) FROM search_page_changes";
/// The same two, read in an Intelligence session, which has the archive attached.
const ATTACHED_ARCHIVE_ORIGIN: &str =
    "SELECT COALESCE((SELECT value FROM archive.archive_meta WHERE name='runOrigin'),'')";
const ATTACHED_ARCHIVE_HEAD: &str =
    "SELECT COALESCE(MAX(last_seq),0) FROM archive.search_page_changes";
const INTELLIGENCE_ORIGIN: &str = "SELECT COALESCE((SELECT origin FROM enrichment_feed),'')";
const INTELLIGENCE_HEAD: &str = "SELECT COALESCE(MAX(last_seq),0) FROM enrichment_changes";

fn archive_position(s: &vault_store::Session<'_>) -> vault_store::Result<Position> {
    Ok(Position {
        origin: s.query_one(ARCHIVE_ORIGIN, (), |r| Ok(r.get::<String>(0)?))?,
        seq: s.query_one(ARCHIVE_HEAD, (), |r| Ok(r.get::<i64>(0)?))?,
    })
}
fn intelligence_position(s: &vault_store::Session<'_>) -> vault_store::Result<Position> {
    Ok(Position {
        origin: s.query_one(INTELLIGENCE_ORIGIN, (), |r| Ok(r.get::<String>(0)?))?,
        seq: s.query_one(INTELLIGENCE_HEAD, (), |r| Ok(r.get::<i64>(0)?))?,
    })
}

/// The database the archive's page changes count in now: searches compare it with the one an
/// index read, since url row numbers of another archive name other pages.
pub(crate) fn archive_origin(vault: &crate::Vault) -> Result<String> {
    vault.read(Db::Archive, |s| Ok(s.query_one(ARCHIVE_ORIGIN, (), |r| Ok(r.get::<String>(0)?))?))
}

/// Whether either feed moved past `read`, asked in an Intelligence session, which has the
/// archive attached: the writer that records a finished build asks, so a change committed
/// while the build ran gets a build of its own.
pub(crate) fn moved_on(
    s: &vault_store::Session<'_>,
    read: &Positions,
) -> vault_store::Result<bool> {
    let archive = Position {
        origin: s.query_one(ATTACHED_ARCHIVE_ORIGIN, (), |r| Ok(r.get::<String>(0)?))?,
        seq: s.query_one(ATTACHED_ARCHIVE_HEAD, (), |r| Ok(r.get::<i64>(0)?))?,
    };
    Ok(archive != read.archive || intelligence_position(s)? != read.intelligence)
}

/// Where both feeds are now.
pub(crate) fn heads(vault: &crate::Vault) -> Result<Positions> {
    Ok(Positions {
        archive: vault.read(Db::Archive, |s| Ok(archive_position(s)?))?,
        intelligence: vault.read(Db::Intelligence, |s| Ok(intelligence_position(s)?))?,
    })
}

/// The pages whose text may have changed after `after`, ascending, and where both feeds stood
/// when they were read. `None` when a feed is in another database than `after` read: then any
/// page may have changed.
pub(crate) fn changed(
    vault: &crate::Vault,
    after: &Positions,
) -> Result<Option<(Positions, Vec<i64>)>> {
    let since = after.intelligence.clone();
    let (intelligence, canonicals) = vault.read(Db::Intelligence, move |s| {
        let now = intelligence_position(s)?;
        if now.origin != since.origin {
            return Ok((now, None));
        }
        let changed = s.query(
            "SELECT canonical_url FROM enrichment_changes INDEXED BY idx_enrichment_changes_seq
             WHERE last_seq>?1",
            params![since.seq],
            |r| Ok(r.get::<String>(0)?),
        )?;
        Ok((now, Some(changed)))
    })?;
    let Some(canonicals) = canonicals else { return Ok(None) };
    let since = after.archive.clone();
    let (archive, pages) = vault.read(Db::Archive, move |s| {
        let now = archive_position(s)?;
        if now.origin != since.origin {
            return Ok((now, None));
        }
        let mut pages = s.query(
            "SELECT page_id FROM search_page_changes INDEXED BY idx_search_page_changes_seq
             WHERE last_seq>?1",
            params![since.seq],
            |r| Ok(r.get::<i64>(0)?),
        )?;
        for batch in canonicals.chunks(crate::ai::SQLITE_BATCH_SIZE) {
            let placeholders = vec!["?"; batch.len()].join(",");
            pages.extend(s.query(
                &format!(
                    "SELECT id FROM pages INDEXED BY idx_pages_canonical_url
                     WHERE canonical_url IN ({placeholders})"
                ),
                vault_store::params_from_iter(batch.iter().cloned()),
                |r| Ok(r.get::<i64>(0)?),
            )?);
        }
        Ok((now, Some(pages)))
    })?;
    let Some(mut pages) = pages else { return Ok(None) };
    pages.sort_unstable();
    pages.dedup();
    Ok(Some((Positions { archive, intelligence }, pages)))
}
