//! Responsibilities: prove how long a paged search waits for its next page.
//! Not responsible for: what a page holds (`ported_grouped.rs`, `coverage_tests.rs`).
//! Failure modes, each a test here unless noted:
//! - a new History search leaves the one the screen was paging waiting, so every Enter keeps
//!   another search's arrays until the archive closes;
//! - a slow earlier History search answers after a newer one and takes the screen's place,
//!   also when the newer one had a single page and left nothing waiting;
//! - tool searches (Ask, code mode, MCP) wait without bound, or the one ended is not the one
//!   used least recently;
//! - an ended search's cursor hangs or reports something other than [`super::SEARCH_ENDED`];
//! - the screen leaving ends a tool's search, or the search a remount has just asked for;
//! - a caller that reads its pages within one call (`history`) takes a tool's place;
//! - a cursor sent with other arguments drops its search from the waiting list, so nothing
//!   ends it any more;
//! - a search being paged is ended halfway by another one waiting: not tested, `resume`
//!   stops it waiting in the step that checks it still waits.
use super::fixture::{Archive, CHROME};
use super::{Holder, SEARCH_ENDED, SearchRequest, SearchStep, TOOL_SEARCHES};
use crate::HistoryQuery;

fn archive() -> Archive {
    let archive = Archive::new();
    for id in 1..=4 {
        archive.url(id, CHROME, &format!("https://{id}.test/tokio"), "tokio page", &[id * 1_000]);
    }
    archive.url(9, CHROME, "https://single.test/", "lonely page", &[9_000]);
    archive.index();
    archive
}
fn request(query: &str) -> SearchRequest {
    SearchRequest { query: query.into(), page_size: 1, ..Default::default() }
}
fn first(archive: &Archive, query: &str, holder: Holder) -> anyhow::Result<SearchStep> {
    super::page(&archive.vault, request(query), None, holder)
}
/// A cursor's search keeps the holder it started with; the one passed here is not used.
fn next(archive: &Archive, query: &str, cursor: &str) -> anyhow::Result<SearchStep> {
    super::page(&archive.vault, request(query), Some(cursor), Holder::Tool)
}
fn cursor(step: &SearchStep) -> String {
    step.cursor.clone().expect("more pages match")
}
fn ended(result: anyhow::Result<SearchStep>) -> bool {
    matches!(result, Err(error) if error.to_string() == SEARCH_ENDED)
}

#[test]
fn a_new_history_search_ends_the_one_the_screen_was_paging() {
    let archive = archive();
    let sessions = archive.vault.search_sessions();
    let earlier = cursor(&first(&archive, "tokio", sessions.screen_search()).unwrap());
    let paged = cursor(&next(&archive, "tokio", &earlier).unwrap());
    assert_eq!(sessions.open_count(), 1);
    let holder = sessions.screen_search();
    assert_eq!(sessions.open_count(), 0, "the earlier search ends when the new one arrives");
    let newer = cursor(&first(&archive, "tokio", holder).unwrap());
    assert!(ended(next(&archive, "tokio", &paged)));
    assert_eq!(next(&archive, "tokio", &newer).unwrap().items.len(), 1);
    assert_eq!(sessions.open_count(), 1);
}

#[test]
fn an_earlier_history_search_that_answers_late_is_refused() {
    let archive = archive();
    let sessions = archive.vault.search_sessions();
    let earlier = sessions.screen_search();
    let newer = sessions.screen_search();
    assert_eq!(first(&archive, "lonely", newer).unwrap().cursor, None, "one page, nothing waits");
    let late = first(&archive, "tokio", earlier).unwrap_err();
    assert_eq!(late.to_string(), "a newer search on this screen replaced this one");
    assert_eq!(sessions.open_count(), 0);
}

#[test]
fn tool_searches_keep_the_ones_used_last() {
    let archive = archive();
    let sessions = archive.vault.search_sessions();
    let mut cursors: Vec<String> = (0..TOOL_SEARCHES)
        .map(|_| cursor(&first(&archive, "tokio", Holder::Tool).unwrap()))
        .collect();
    assert_eq!(sessions.open_count(), TOOL_SEARCHES);
    // Paging the oldest makes it the one used last: the second oldest goes when a fifth waits.
    cursors[0] = cursor(&next(&archive, "tokio", &cursors[0]).unwrap());
    let fifth = cursor(&first(&archive, "tokio", Holder::Tool).unwrap());
    assert_eq!(sessions.open_count(), TOOL_SEARCHES);
    assert!(ended(next(&archive, "tokio", &cursors[1])));
    for cursor in [&cursors[0], &cursors[2], &cursors[3], &fifth] {
        assert_eq!(next(&archive, "tokio", cursor).unwrap().items.len(), 1);
    }
}

#[test]
fn the_screen_leaving_ends_only_its_waiting_search() {
    let archive = archive();
    let sessions = archive.vault.search_sessions();
    let screen = cursor(&first(&archive, "tokio", sessions.screen_search()).unwrap());
    let tool = cursor(&first(&archive, "tokio", Holder::Tool).unwrap());
    sessions.end_screen_search();
    assert_eq!(sessions.open_count(), 1);
    assert!(ended(next(&archive, "tokio", &screen)));
    assert_eq!(next(&archive, "tokio", &tool).unwrap().items.len(), 1);
    // A remount: the screen leaves and comes back while its new search is still answering.
    let asked = sessions.screen_search();
    sessions.end_screen_search();
    let answer = cursor(&first(&archive, "tokio", asked).unwrap());
    assert_eq!(next(&archive, "tokio", &answer).unwrap().items.len(), 1);
}

#[test]
fn a_search_read_within_one_call_takes_no_tools_place() {
    let archive = archive();
    let sessions = archive.vault.search_sessions();
    let cursors: Vec<String> = (0..TOOL_SEARCHES)
        .map(|_| cursor(&first(&archive, "tokio", Holder::Tool).unwrap()))
        .collect();
    let query = HistoryQuery {
        q: Some("tokio".into()),
        limit: Some(1),
        page: Some(3),
        ..Default::default()
    };
    assert!(archive.search(query).has_next);
    assert_eq!(sessions.open_count(), TOOL_SEARCHES);
    for cursor in &cursors {
        assert_eq!(next(&archive, "tokio", cursor).unwrap().items.len(), 1);
    }
}

#[test]
fn a_cursor_sent_with_other_arguments_keeps_its_search_waiting() {
    let archive = archive();
    let sessions = archive.vault.search_sessions();
    let kept = cursor(&first(&archive, "tokio", Holder::Tool).unwrap());
    let other = SearchRequest { page_size: 2, ..request("tokio") };
    let refused = super::page(&archive.vault, other, Some(&kept), Holder::Tool).unwrap_err();
    assert!(refused.to_string().contains("other arguments"), "{refused}");
    assert_eq!(next(&archive, "tokio", &kept).unwrap().items.len(), 1, "still waiting");
    assert_eq!(sessions.open_count(), 1);
}
