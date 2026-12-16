//! Verify dirty candidate selection and the public results of a pinned reader.
use super::{SearchRequest, SearchSession, eligibility::changed_pages, tests::seed};
use crate::Vault;
use vault_store::{Db, Priority};

fn rare(vault: &Vault) -> Vec<i64> {
    let request = SearchRequest { query: "rare".into(), ..Default::default() };
    let result = SearchSession::start(vault, request).unwrap().finish_page().unwrap();
    assert!(result.count.exact);
    let mut ids: Vec<_> = result.items.into_iter().map(|item| item.page_id).collect();
    ids.sort_unstable();
    ids
}

#[test]
fn lagging_reader_rechecks_only_changed_candidates() {
    let vault = Vault::open_temp().unwrap();
    seed(&vault, 24);
    let paused = vault.search().pause();
    let indexed = crate::test_support::search_sequence(&vault) as u64;
    let selected = || {
        vault
            .store()
            .read(Db::Archive, move |s| changed_pages(s, vec![1, 4, 9, 14, 19, 24], indexed))
            .unwrap()
    };
    // A missing stamp is ambiguous once an event postdates this reader.
    vault
        .write(Db::Archive, Priority::Interactive, |s| {
            s.execute("DELETE FROM search_page_changes WHERE page_id=14", ())?;
            Ok(())
        })
        .unwrap();
    assert!(selected().is_empty(), "reader covers the archive watermark");
    vault.write(Db::Archive, Priority::Interactive, |s| {
        s.execute("UPDATE urls SET title='replacement' WHERE page_id=4", ())?;
        s.execute("UPDATE urls SET title='new rare' WHERE page_id=1", ())?;
        s.execute("UPDATE visits SET reverted_at='now' WHERE url_id IN (SELECT id FROM urls WHERE page_id=9)", ())?;
        for id in [1, 4, 9] {
            crate::archive::search_documents::refresh(s, id)?;
        }
        Ok(())
    }).unwrap();
    let mut dirty = selected();
    dirty.sort_unstable();
    assert_eq!(dirty, [1, 4, 9, 14]);
    assert_eq!(rare(&vault), [14, 19, 24]);

    drop(paused);
    vault.search().cycle().unwrap();
    let fuzzy = SearchRequest { query: "rarx".into(), fuzzy: true, ..Default::default() };
    let result = SearchSession::start(&vault, fuzzy).unwrap().finish_page().unwrap();
    assert_eq!(result.count.value, 4);
}
