//! Responsibilities: AI search over the whole archive: word matches and meaning reach every
//! eligible page, never a pool or a date window, the similar-spellings note reaches every page,
//! and an index made with other service settings is never scored against a query.
//! Not responsible for: building the index (`page_vectors::tests`), model servers.
use super::search::{search_history_internal, semantic_matches};
use super::test_archive::{
    SeedVisit, build_index, embedding_provider, prepared_archive, prepared_archive_with_key,
    seed_visit, seed_visits, static_embedding_provider,
};
use super::*;
use tokio::runtime::Runtime;

#[test]
fn an_index_made_with_other_service_settings_is_not_scored() {
    let runtime = Runtime::new().expect("runtime");
    let (paths, config, connection) = prepared_archive();
    let vault = connection.vault.clone();
    let built = embedding_provider();
    seed_visit(&connection, 1, "chrome:Default", "https://example.com/docs", Some("Docs"), 1);
    build_index(&vault, &built);
    let request = AiSearchRequest { query: "docs".into(), limit: Some(5), ..Default::default() };
    let search = |provider: &AiProviderRuntime| {
        runtime
            .block_on(semantic_matches(&vault, &paths, &config, None, provider, &request))
            .expect("semantic matches")
    };
    assert!(!search(&built).hits.is_empty(), "the index answers the service that made it");
    // Same model and length, another service: the vectors line up, the meaning does not.
    let mut moved = built.clone();
    moved.config.base_url = Some("http://127.0.0.1:9/v1".into());
    let report = search(&moved);
    assert!(report.hits.is_empty(), "an index of another service scored a query");
    assert!(report.notes.contains(&AiSearchNote::ConfigDriftFingerprint), "{:?}", report.notes);
    let mut longer = built.clone();
    longer.config.dimensions = Some(4);
    let report = search(&longer);
    assert!(report.hits.is_empty(), "an index of another length scored a query");
    assert!(report.notes.contains(&AiSearchNote::ConfigDriftDimension), "{:?}", report.notes);
}

#[test]
fn lexical_ai_cursors_reach_beyond_every_former_pool_and_date_window() {
    let (paths, config, connection) = prepared_archive_with_key(Some([94; 32]));
    let vault = connection.vault.clone();
    seed_visits(
        &vault,
        (1..=1107)
            .map(|id| {
                SeedVisit::chrome(
                    id,
                    "chrome:Default",
                    &format!("https://all.test/{id}"),
                    Some("completepool"),
                    13_300_000_000_000_000 + id * 1000,
                )
            })
            .collect(),
    );
    let runtime = Runtime::new().unwrap();
    for sort in [None, Some("oldest".to_owned()), Some("newest".to_owned())] {
        let mut request = AiSearchRequest {
            query: "completepool".into(),
            limit: Some(73),
            sort,
            ..Default::default()
        };
        let mut ids = Vec::new();
        loop {
            let response = runtime
                .block_on(search_history_internal(&vault, &paths, &config, None, None, &request))
                .unwrap();
            assert_eq!(response.total, 1107);
            ids.extend(response.items.iter().map(|item| item.history_id));
            if response.next_cursor.is_none() {
                break;
            }
            request.cursor = response.next_cursor;
        }
        ids.sort_unstable();
        assert_eq!(ids, (1..=1107).collect::<Vec<_>>());
    }
}

/// The model hears when no page has the query's exact words and the word matches are similar
/// spellings, on every page, whether the words rank alone or fused with meaning. Failure modes,
/// written down before the code: a later page drops the note; the fused ranking, which takes over
/// the session's order, drops it; a query whose words match exactly gets it.
#[test]
fn ai_search_says_when_the_word_matches_are_similar_spellings() {
    let (paths, config, connection) = prepared_archive_with_key(Some([95; 32]));
    let vault = connection.vault.clone();
    seed_visits(
        &vault,
        (1..=3)
            .map(|id| {
                SeedVisit::chrome(
                    id,
                    "chrome:Default",
                    &format!("https://story.test/{id}"),
                    Some("story notes"),
                    13_300_000_000_000_000 + id * 1000,
                )
            })
            .collect(),
    );
    let runtime = Runtime::new().unwrap();
    let provider = embedding_provider();
    let pages = |query: &str, provider: Option<&AiProviderRuntime>| {
        let mut request =
            AiSearchRequest { query: query.into(), limit: Some(1), ..Default::default() };
        let mut notes = Vec::new();
        loop {
            let response = runtime
                .block_on(search_history_internal(
                    &vault, &paths, &config, None, provider, &request,
                ))
                .unwrap();
            assert_eq!(response.total, 3, "{query}");
            notes.push(response.note_codes.contains(&AiSearchNote::SimilarSpellings));
            let Some(cursor) = response.next_cursor else { break notes };
            request.cursor = Some(cursor);
        }
    };
    // No page has "storx"; one edit makes it "story".
    assert_eq!(pages("storx", None), [true; 3]);
    assert_eq!(pages("story", None), [false; 3]);
    build_index(&vault, &provider);
    assert_eq!(pages("storx", Some(&provider)), [true; 3]);
    assert_eq!(pages("story", Some(&provider)), [false; 3]);
}

/// The one page a filter keeps is found by meaning even when every other page is nearer the
/// query: meaning is scored over every vector, then filtered, never taken from a top few.
#[test]
fn semantic_facets_find_eligible_pages_beyond_every_former_recall_pool() {
    let (paths, config, connection) = prepared_archive_with_key(Some([108; 32]));
    let vault = connection.vault.clone();
    let provider = static_embedding_provider();
    let runtime = Runtime::new().unwrap();
    let mut visits = Vec::new();
    for id in 1..=1207 {
        visits.push(SeedVisit::chrome(
            id,
            if id == 1207 { "firefox:target" } else { "chrome:Default" },
            &format!("https://scope.test/page/{id}"),
            Some(if id == 1207 { "zq vx" } else { "candidatephrase" }),
            13_300_000_000_000_000 + id * 1000,
        ));
    }
    seed_visits(&vault, visits);
    build_index(&vault, &provider);
    let response = runtime
        .block_on(search_history_internal(
            &vault,
            &paths,
            &config,
            None,
            Some(&provider),
            &AiSearchRequest {
                query: "candidatephrase".into(),
                profile_id: Some("firefox:target".into()),
                limit: Some(1),
                ..Default::default()
            },
        ))
        .unwrap();
    assert_eq!(response.total, 1);
    assert_eq!(response.items[0].history_id, 1207);
}
