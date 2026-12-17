//! Verify that storing an enrichment gives its canonical URL a number above every earlier one
//! in the same transaction, whichever source wrote it, so an index that read up to a number
//! finds every page whose text changed after it.
use super::{EnrichmentResult, store_enrichment_with_cache};
use crate::Vault;
use vault_store::{Db, Priority};

fn feed(vault: &Vault) -> Vec<(String, i64)> {
    vault
        .read(Db::Intelligence, |s| {
            Ok(s.query(
                "SELECT canonical_url,last_seq FROM enrichment_changes ORDER BY last_seq",
                (),
                |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?)),
            )?)
        })
        .unwrap()
}
fn stored(vault: &Vault, canonical: &'static str) -> i64 {
    vault
        .read(Db::Intelligence, move |s| {
            Ok(s.query_one(
                "SELECT COUNT(*) FROM page_content_enrichments WHERE canonical_url=?1",
                [canonical],
                |r| Ok(r.get::<i64>(0)?),
            )?)
        })
        .unwrap()
}
fn enrichment(summary: &str) -> EnrichmentResult {
    EnrichmentResult {
        status: "success".to_string(),
        readable_title: Some(format!("{summary} title")),
        enrichment_summary: Some(summary.to_string()),
        extractor_version: Some(1),
        ..EnrichmentResult::default()
    }
}

#[test]
fn every_stored_enrichment_moves_its_page_past_the_feed() {
    let vault = Vault::open_temp().unwrap();
    let write = |canonical: &'static str, source: &'static str, summary: &'static str| {
        let paths = vault.paths().clone();
        vault
            .write(Db::Intelligence, Priority::Interactive, move |s| {
                store_enrichment_with_cache(
                    &paths,
                    s,
                    canonical,
                    source,
                    &enrichment(summary),
                    None,
                )?;
                Ok(())
            })
            .unwrap();
    };
    let mut highest = 0;
    let mut moved = |vault: &Vault, canonical: &str, why: &str| {
        let feed = feed(vault);
        let (_, number) = feed.iter().find(|(url, _)| url == canonical).cloned().unwrap();
        assert!(number > highest, "{why}: {canonical} at {number}, the feed was at {highest}");
        assert_eq!(feed.last().unwrap().1, number, "{why}: the newest number");
        highest = number;
    };
    write("https://a.example/", "html", "first");
    moved(&vault, "https://a.example/", "a new page");
    write("https://b.example/", "html", "other");
    moved(&vault, "https://b.example/", "another page");
    write("https://a.example/", "html", "refetched");
    moved(&vault, "https://a.example/", "the same source again");
    write("https://a.example/", "github-repo", "second source");
    moved(&vault, "https://a.example/", "another source of the same page");
    assert_eq!(feed(&vault).len(), 2, "one entry per canonical URL");

    // A transaction that fails keeps neither the enrichment nor its number.
    let before = feed(&vault);
    let paths = vault.paths().clone();
    let failed = vault.write(Db::Intelligence, Priority::Interactive, move |s| {
        store_enrichment_with_cache(
            &paths,
            s,
            "https://c.example/",
            "html",
            &enrichment("lost"),
            None,
        )?;
        Err::<(), _>(anyhow::anyhow!("abandoned"))
    });
    assert!(failed.is_err());
    assert_eq!(feed(&vault), before);
    assert_eq!(stored(&vault, "https://c.example/"), 0);
}
