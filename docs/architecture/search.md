# Search ownership and wire contract

Search uses `vault-search` and canonical Turso reads. `Vault` owns one indexer and a session registry. App Lock retains the Vault; closing it cancels jobs, drops every reader, joins the indexer and lets the index writer go before closing the store. Letting a writer go waits for the merges Tantivy started in the background: a merge keeps writing segment files and `.managed.json` into the folder, and whoever closed the archive may copy, move or replace the folder next. A writer only dropped never commits its merge either, which leaves files no commit names. Until 2026-12-14 closing left the writer to the Vault's last owner and merges ran on after it; copying a just-closed archive folder could lose a file as a merge renamed it. Rebuilds and repairs let the old generation's writer go the same way before they retire it. The index lives under `derived/search-index/`, with the archive's encryption mode and a derived search key.

The indexer reads ordered outbox prefixes, loads current page documents and profile memberships, commits the highest sequence with `SearchIndex::apply`, then removes acknowledged rows with a Batch write. It prunes after each applied batch, and once at its first poll after opening, for rows a crash left between publishing and pruning; a poll that finds nothing new writes nothing. Until 2026-11-13 every poll deleted from the outbox, ten times a second, and even a delete of no rows makes the archive writer checkpoint, hold readers back and empty their page caches. Reopen resumes from the durable index sequence. Reapplying a page replaces it. Missing, incompatible and corrupt generations rebuild from canonical page IDs. Healthy rebuilds publish a new generation only after its source scan and outbox tail are complete. Existing sessions retain their old reader until released. Initial builds publish increasing prefixes; every response identifies incomplete coverage.

The two indexes share ICU NFKC, OpenCC dictionary assets, query lexing and date parsing through `vault-search-text`. Browser policy stays in `vault-core`. Its quote set, script variants, accent folding, aliases, compact text and Han segmentation remain unchanged. Agent search has its own ordered units, identifier endings, role fields and occurrence counts. Visible titles from different profiles retain phrase boundaries. Date/profile/browser predicates apply to the same canonical visit. Selective dates use the visible time indexes; other searches resolve posting batches through page→URL→visible-visit indexes. Membership and hydration compare the archive watermark with the pinned index sequence in their visit transaction. Only a lagging reader consults per-page stamps. It checks the current searchable text of pages stamped after its sequence and pages missing a stamp. Fuzzy candidates retain their text verifier. Hydration always checks current visible visits in scope, so revoked visits and text never reach a result. Writes during a session never restart it: an earlier version restarted membership and counting on every canonical change, and a steady stream of writes (a backup, link previews, page-text fetching) then kept a search from ever finishing.

A session pins the complete committed visit-ID prefix as well as its index reader. It takes the reader first: the archive holds every write the reader does, so a page written between the two is one the reader is behind on, and the session reads it from the archive. Taken the other way round, a backup landing between them left a reader newer than the pinned visits, whose summaries ranked and counted visits the session never shows (2026-12-12). The sequence the session compares is that reader's own, never the index's newest commit, which is on disk before new sessions get its reader. New backup visits cannot move an old page across a cursor; current revocations still exclude data. A compact delivered-page bitset prevents repeats when revocation changes a shared page’s representative visit. One lookahead hit determines continuation independently of the count. This is snapshot isolation, not a fixed-size retrieval window.

Ranking covers every eligible posting and retains only the requested top-k: score descending, newest eligible visit descending, page ID descending. Explicit newest/oldest orders remain available. Newest goes by each page's newest eligible visit and its row shows that visit; oldest goes by the page's first eligible visit and shows that one (2026-10-13: it used to sort by the newest visit too, so a page visited over several years never came up for "when did I first…"). Both times are those of the archive's visits in scope; the session keeps the first visits only for an oldest-first search. Most visited (`visits`, 2026-10-25) goes by how many of the page's visible visits fall inside the search's scope (dates, browser and profile, domain, `after:`/`before:` and every other visibility rule), most first; ties go by the newest of those visits, then page ID, both descending. The row shows that newest visit and its `visitCount` is the same count, so the list never looks out of order. The counts come from the session's membership, which holds every in-scope visit of each page it resolves, so this order costs no extra query and no extra memory, and the bounded top-k stays exact because a page's count is final when it is collected. Like the shown visit, `visitCount` is read from current visibility at hydration: a visit revoked after the session started can make a row's count lower than the one it was ranked by, until the History screen starts a new session. Counting has an independent posting walk.

**Where a page's visits come from (2026-12-10, user approved option C of [search-rank-from-index-tradeoff.md](search-rank-from-index-tradeoff.md)).** Resolving every matching page against its visits made a common word at 14.4M visits wait 17 s and more before the first page was ranked, counted and could go to the next one: 35 of 39 s went into reading all 14.4M visits. The index now stores each page's visible visits per profile, a count, the newest time and the first time, and a search whose scope only selects visibility, profile or browser takes an unchanged page's numbers from there, oldest first included (2026-12-11, the extension the user agreed to the same day). These are the numbers the session would have read, for the same reason the index's text is: the writers that change a page's visits recount its summary (`search_document_profiles`) and queue the page in the same transaction, and the index applies the queue in order. The archive keeps no first visit per page; the indexer looks each URL's up when it applies the page, one seek at the oldest end of the URL's visible visits (`idx_visits_visible_url_time` read backwards costs what its newest end costs, measured on a URL with 200,000 visits). A page changed after the session's pinned index (the per-page stamps above), and a page whose numbers did not fit in the index (a profile ID past 2^24, 2^40 visits, a first visit more than 35 years before the page's newest), still reads its visits; so does every page of a search with a site, tag, note, file type, title or URL word, excluded word or star condition, because no summary holds those, and every page a typo search cannot prove (below). A date range (2026-12-11) is answered from the same summaries: a profile's visits lie between its first and newest, so a profile with all of them inside the range counts them all and one with all of them outside counts none; a page with a profile on both sides of an end reads its visits, which `idx_visits_visible_url_time` finds by URL and time. Such a search no longer reads every visit in the range before the first result (the half-archive range at 14.4M read 7M visits, 4–16 s). When the index holds every write the session counts, the walk also leaves out pages whose newest visit is before the start, so a recent range walks the recent pages only; with the index behind, a page's newest visit there could be older than the archive's, and nothing is left out. A site or domain condition is a condition on the URL, which no summary holds either, but the index can rule pages out before their visits are read: a URL that holds the value (`instr(lower(p.url),…)`) holds its letters and digits in a row in the page's compact text, which the trigram field indexes with positions, so a page without that run is not read (2026-12-11; a common word plus `site:` at 14.4M read all 2.9M pages for 145 matches). Only ASCII values get this check, because then the part of the URL they matched is ASCII and lowers the same way in both; the value's last character is left out, as Unicode normalization folds a combining mark that follows it in the URL into it; a value with `|` gets none, since `|` splits the compact text. Changed pages are read whatever the index says. `search::summary_tests` compares it with reading every page, with capitals, a folded mark and the value in a query string. Rows, `visitCount` and the shown visit are still read from the archive at hydration. A full rebuild does not copy the archive's summaries: it counts each page's visits itself and recounts, in the archive, any page whose stored summary differs, because an older version's summaries were never checked against the visits and a wrong one would otherwise come back into the index with the page's next change. Equivalence is tested page by page, order, rows and totals against the same search reading every visit (`search::summary_tests`), across sorts, profile and browser filters, a lagging index and writes after the search began.

Short fuzzy targets whose allowed edits can destroy every trigram also walk the complement of the trigram query. The pair filter below rules out nominees for every target, not only those (2026-12-11: a long target nominates every page sharing one trigram, which at 14.4M visits was nearly every page, and a misspelled rare word took 22–30 s). History index revision 3 also stores distinct letter-containing ASCII bigrams from the verifier’s folded title, URL, search terms and compact runs. For a complement walk a separate unscored posting cursor nominates candidates. In each of the two disjoint pairings, at least the number of distinct usable pairs minus the edit allowance must survive. If any typo alternative has no such proof, the session retains the original walk. An empty filter on every segment proves an exact zero when the archive watermark has not advanced beyond the reader. On a lagging reader, even a page rejected by this filter receives canonical verification at first resolution if its stamp is missing or newer than the reader. The original query supplies scores. The existing full-text edit predicate validates every nominee on first resolution, including exact/CJK alternatives. Longer targets keep their existing trigram rule.

**Typo matches the index can prove (2026-12-11).** Validating every nominee read each one's text and visits from the archive: one wrong letter in a word on every page (`archve`) took 57–63 s at 14.4M visits, and a search with no exact match retries with typos on its own. The index now settles a nominee whose match it can see. For a target within two edits, a page holds it when a word of its normalized URL, title or search terms is within the edits (the predicate's word test on the same text), or a word starts with an ASCII prefix of four letters or more within them (the compact text holds those letters in a row, so the predicate's window test accepts that stretch). The index keeps every word as written up to 128 bytes and every such prefix as its own term (`=r…`, `^r…`), so a Levenshtein automaton over the term dictionary finds them (`vault-search` `Ast::Near`, distance ≤ 2 because larger automata take seconds to build). Exact parts of a typo query are proven by their own postings, an alternative by any of its parts, all words by each of them. A proven page that is unchanged since the session's index needs neither its text nor its visits read, so its summary counts as in other searches; a page the proof does not hold (it matches only through a tag, notes, words run together, or not at all), and every changed page, is read and checked as before. Its text is checked before its visits are read, and only a page that passes reads them (2026-12-13): a long target has no proof, a rare one leaves about 800,000 nominees at 14.4M visits, and reading each one's visits before turning nearly all of them down was a quarter of the search. The check reads only the text columns its query reads and does not tokenize an empty one. For a page unchanged since the session's index, the index also answers each exact part of a typo query (2026-12-13, `SearchSession::with_evidence_filters`: one bit per part on each candidate, up to 64 parts), so the check looks only for the misspelled words and reads only the fields a misspelling is looked for in: the normalized URL, title and search terms, and the compact text. Before, the exact part read every field, so all ten were read and tokenized for every nominee, most of which match nothing. A changed page, a query with more than 64 exact parts and a requery without the answers are checked whole, as before. `search::typo_tests` compares this with the full walk for exact words found only in a tag, a note or a two-letter tag, for a note or tag written after the session pinned the index, and for a query past the limit, and checks that an unchanged nominee's check reads none of the other text columns. With these and the ASCII shortcut in the OpenCC conversion (an ASCII text comes back unchanged, since no dictionary key is ASCII only), a misspelled rare word's first page went from 22–33 s to 9–13 s, and the index's answers took it to 6.4–9.5 s (14.4M visits, encrypted, 4 cores; old and new in turn three times, the same counts). A misspelled common word (`archve`, every page) got slower with them, 1.13 → 1.45 s on a warm session and 1.50 → 1.69 s in a new process; why is not profiled yet (`WORK-SEARCH-TYPO-RARE-WORD`). `search::summary_tests` compares this with reading every page across sorts and profiles, with the index behind and caught up, and `vault-search` `tests/near.rs` pins which terms prove: never a prefix for a whole word, a non-ASCII prefix, a hashed long word or a word only in notes.

Regex with a mandatory literal of three or more ASCII characters reads only the candidate pages: those whose indexed text contains the literal in a pinned index snapshot, plus every page in the search outbox after that snapshot (the indexer prunes the outbox only after publishing a newer snapshot, so a pruned gap means pinning again). For each batch of candidates it reads one row per URL with a visible visit in scope (`GROUP BY u.id`), matches the URL and title once, and adds that URL's visits; the work follows the matches, not the archive's size. A regex without such a literal walks every eligible visit newest first in 512-visit chunks, seeking with `visit_time_ms<=?` (Turso does not seek on the plain OR of the two cursor cases); oldest first walks the other way with `>=?`, so the first visit it meets of a page is the page's first. Most visited needs each page's complete count. A candidate read already has it, since it reads every URL of its pages at once, so it ranks as it goes, in memory proportional to the page size. A walk can't know a page's count until it has read every visit, so it keeps a tally (count, newest visit, the visit to show) for every matching page not yet returned, and ranks them against the cursor once the walk is complete; until then each step re-ranks only the pages its last chunk counted, so provisional rows can change. That tally is the only cost of this order that grows with the matches: about 40 bytes for each matching page, plus the hash table's slack (up to about 170 MB if a pattern matched all 2.9M pages of a 14.4M-visit archive). It lasts only while the walk runs: when the walk ends, the scan keeps the keys it needs for the next pages and gives the rest of that memory back (2026-11-08; before, it dropped the tallies but kept their memory until the search session ended). A regex's later pages follow from its first page, which reads every match to count them; no later page reads every visit again (2026-11-08; before, each one did). A candidate read, in every order, and a walk in most-visited order keep the keys of a hundred pages, the one shown and those after it: about a megabyte at History's 100 rows a page. A later page ranks from them and reads nothing. When they run out before the matches do, the next page reads its source again as the first page did, leaves out every page already shown, and keeps the keys of the hundred pages from there. The keys kept bound the memory, never the results: every match stays reachable. A walk in time order keeps nothing. A later page walks on from the cursor's time and reads that time again, since pages with equal times rank by page ID while the walk meets them by visit ID; it ends once the walk is past the page's last key, and one query on the page's URLs then counts each row's visits, which the walk stopped before meeting. The totals stay as the first page counted them, as the session pins the visits it reads. A page that reads its source again does the first page's work. Not measured at 14.4M: how long a later page of a walk in time order takes. AI fusion ranks complete lexical and vector streams before using the same engine collector and cursors. Model message size, SQL batch size and step budgets never truncate the matching universe.

Keyword `OR` joins the word or quoted phrase right before it with the one right
after it, as in Google: `rust tokio OR tauri` is rust, and tokio or tauri;
`a OR b OR c` is one choice of three. Everything else is AND. Words outside any
`OR` are still searched as one run, so compact recall finds them written as one
word. An `OR` with no word or phrase on one side (at either end, doubled, or next
to an operator or exclusion) joins nothing: `OR` never reaches past an operator to
a word further away. Field, exclusion and metadata constraints apply to every
result (2026-10-25, user decision: until then `OR` split the whole run of words
into groups, so `rust tokio OR tauri` also found tauri pages without rust, and a
quoted phrase was required even beside an `OR`; now a phrase can be one side of an
`OR`). Title/URL constraints
retain canonical substring semantics; index prefixes/compact fragments are only
complete candidate prefilters for them. Phrases use actual text fields, not the
arbitrary order of a gram set or concatenated normalization variants. Quoting a
short alias keeps it literal. Regex syntax is enabled only by `regex: true`; its
slashes and operator-looking text remain literal parts of the Rust regex pattern.

## Desktop, worker and dev IPC

History owns its streamed search subscription in a React layout effect. Changing
or clearing the request closes the previous subscription during commit, before
its next animation frame. Queued state updaters also check that ownership when
React applies them. A cleared search cannot return as the next search's dimmed
placeholder; replacing a search directly retains settled rows until the new
search delivers a step or an error (the session's first event, the indexer
state, replaces nothing). Transport startup stays asynchronous.

A session starts only when the person asks: Enter or the search button, never
a keystroke (`ux-principles.md`「搜尋什麼時候開始」). Once rows are on screen the
session is never replaced by itself. After every archive write the window
knows of (backup, import, note, tag, star: the `search-revision` query) and
while the indexer is busy, History reads `search_indexer_state` and compares
its `appliedSeq` with the first step's `snapshotSeq`; when the index has
passed it, the screen offers "Search again". A failed `next_search_page`
keeps the loaded pages and puts the error at the list's end.

Tauri commands:

```ts
start_search({ request: SearchRequest, onEvent: Channel<SearchEvent> }): Promise<SearchStarted>
next_search_page({ sessionId: string, cursor: string }): Promise<void>
cancel_search({ sessionId: string }): Promise<void>
search_indexer_state(): Promise<IndexerState>
```

The worker exports these same operations with a Rust event callback. The dev bridge uses `POST /commands/{command}` with the same argument object (omit `onEvent`), and `GET /searches/{sessionId}/events` supplies SSE `data: <SearchEvent JSON>`. Dropping the SSE connection cancels its session. Slow SSE readers receive the latest provisional step; terminal events clear retained result data. A final page does not close a session while continuation is possible. Call cancel when leaving a search. Vault close invalidates all session IDs and cursors.

```ts
type SearchRequest = {
  query?: string // default ""
  pageSize?: number // default 100, positive
  sort?: 'relevance' | 'newest' | 'oldest' | 'visits' | null // anything else ranks by relevance
  profileId?: string | null
  browserKind?: string | null
  domain?: string | null
  startTimeMs?: number | null
  endTimeMs?: number | null
  regex?: boolean // default false
  fuzzy?: boolean // default false
  starred?: boolean // default false
}
type IndexerState = {
  phase:
    | 'building'
    | 'updating'
    | 'ready'
    | 'rebuilding'
    | 'cancelled'
    | 'failed'
    | 'closed'
  documentsProcessed: number // rebuild documents; then cumulative applied replacements
  documentsTotal: number // build target; update progress uses appliedSeq/targetSeq
  appliedSeq: number
  targetSeq: number
  error: string | null
}
type SearchStarted = { sessionId: string; indexer: IndexerState }
type SearchCount = { value: number; exact: boolean }
type SearchProgress = {
  documentsProcessed: number
  segmentsCompleted: number
  segmentsTotal: number
  statisticsFieldsProcessed: number
  statisticsFieldsTotal: number
}
type SearchCoverage = {
  indexer: IndexerState
  snapshotSeq: number
  coverageComplete: boolean
}
type AiSearchNote =
  | {
      code:
        | 'lexicalFallbackNoProvider'
        | 'emptySemanticIndex'
        | 'semanticMatchesFilteredOut'
        | 'configDriftDimension'
        | 'configDriftFingerprint'
        | 'similarSpellings'
    }
  | { code: 'stale'; reason: 'watermark' | 'enrichment' | 'textFormat' }
  | { code: 'providerResolutionFailed'; reason: string }
  | { code: 'previousModel'; model: string }
type SearchStep = SearchCoverage & {
  page: number // starts at 1; unchanged by count-only progress
  items: Array<{
    pageId: number
    score: number
    visit: HistoryEntry
    reason?: string
  }>
  provisional: boolean
  progress: SearchProgress
  count: SearchCount // matching pages
  visits: SearchCount // matching visible visits
  countProgress: SearchProgress
  cursor: string | null
  searchNotes?: AiSearchNote[]
  similarSpellings?: boolean // the exact words matched no page; these are typo matches
}
type SearchEvent =
  | { type: 'indexer'; data: IndexerState }
  | { type: 'step'; data: SearchStep }
  | { type: 'error'; data: string }
  | { type: 'cancelled' }
type HistoryEntry = {
  id: number
  profileId: string
  url: string
  title: string | null
  domain: string
  favicon: null
  visitedAt: string
  visitTime: number
  durationMs: number | null
  transition: number | null
  sourceVisitId: number
  appId: string | null
  enrichmentExcerpt: string | null
  visitCount?: number
}
```

`provisional` concerns ranking; `count.exact` concerns the independent count. Both must finish before a page is entirely settled and a continuation cursor is published. Replace the provisional contents of the identified page on each step; do not append every step as a new page. `exact` means exact for the session's pinned snapshot (its index reader and visit-ID prefix); a page revoked since then (or that lost the matching text) is dropped at hydration but may still be in the count until a new session, which the History screen starts when the person asks (it says when the index holds changes the session doesn't); `coverageComplete` separately states whether that reader includes the current archive prefix. An empty step during an initial build is never an assertion that the archive contains no matches. Start a new session to include subsequently indexed data. `search_indexer_state` and every step report the indexer's state measured against the archive's latest search write (`target_seq` is at least the outbox watermark, and `ready` turns into `updating` while writes wait), because the indexer itself learns of writes only when it cycles. Cursors are opaque, session-bound and valid for one next-page request; changing query, filters or page size requires a new search.

A search whose exact words match no page retries with typos on its own (`RunningSession::fallback`). The retry is its own search, so the screen would otherwise show its rows as exact matches and, while it looked, an empty step read as "nothing found". Every step from the retry's first one carries `similarSpellings: true`, before any of its rows exist, and so does every later page; `query_history` says it on the response and the AI search adds the note code `similarSpellings` (the word matches it fuses are typo matches). A regex never retries. Debug builds can hold a retry before it reads anything (`Indexer::hold_similar_spellings_for_tests`, bridge command `debug_hold_similar_spellings`), because on an E2E archive it ends in milliseconds and the screen's stop button could not be reached. `search::fuzzy_tests` and `ai::tests` check each path says it, on every page, and that an exact match never does.

Existing history/AI responses include `searchState: SearchCoverage | null`. Their synchronous adapters finish the same engine page. Their serialized cursors include the session ID; no numeric offset or archive window is accepted. `query_history` keeps its session open for `nextCursor` only when the request says `continuation: true` (today only tests that page through it, or hand a screen cursor to `export_history`); otherwise it cancels the session once it has the page and returns `nextCursor: null`, with `hasNext` still saying whether more match. A caller that reads one page (⌘K) would otherwise leave a session thread waiting for a cursor that never comes, holding an index reader.

A paged answer's session waits for its next page only while its caller can still use it: a waiting session holds its thread, its membership arrays (tens of megabytes on a large archive) and the index generation it read. The History screen's semantic search (`search_ai_history`) keeps one. A new one ends the waiting one when it arrives; one that arrived earlier and is still ranking is refused when it finishes, even if the newer one had a single page; `end_ai_history_search` ends the waiting one when the screen stops showing semantic results, and leaves one still answering alone, so a remount keeps the search it just asked for. Ask's `search_history` tool, code mode and MCP `search-history` share four places, and `query_history` with `continuation: true` takes one too: a fifth session that waits ends the one used least recently. A session answering a page does not count and is never ended halfway; it waits again, as the one used last, when its page has more to come. The cursor of a session that no longer waits is refused with "this search has ended: …", and the caller searches again without a cursor. The tool descriptions say so; in code mode `query_history` throws that message, which no other refusal uses. The History screen never reuses an ended search's answer: going back to an earlier text or filter, or showing semantic results again, asks again.

MCP `search-history` accepts `{query, profileId?, domain?, limit?, cursor?}` and returns `{items, total, nextCursor, searchState, providerId, model, notes}`. Search exports wait for indexing through the canonical sequence captured at export start, then walk one reader to exhaustion with cancellation. Timeline exports retain their separate timeline reader.

## Dependency behavior reproduced locally

Tantivy 0.26's stock n-gram tokenizer assigns overlapping grams position zero. Treating those grams as phrase positions therefore cannot prove a literal substring. Minimal input: `abcdef` must contain the adjacent grams `abc`, `bcd`, `cde`, `def`; their positions must be 0, 1, 2, 3. The local positional tokenizer and substring contract tests cover this without a dependency patch.

Tantivy also discards terms exceeding its token byte limit. Rejecting a whole page would make it unreachable. The local analyzer encodes long exact/prefix terms with a separate length-and-SHA256 namespace; short terms use a raw namespace. Rolling hashes keep long-prefix generation linear in input bytes. The oversize contract test indexes and searches tokens beyond the engine limit, including their prefixes. Schema, analyzer and caller projection revisions all require a rebuild when incompatible. No changes to vault-crypto are needed.

Code-mode `query_history` returns `{rows, notes, total, hasMore, nextCursor,
searchState}`. `total` is the exact page count for that snapshot; a script must
check `searchState.coverageComplete` before asserting archive-wide absence or a
complete aggregate. Model-facing search summaries include `snapshot_total` and
serialized `search_state`, including for empty partial builds. Sandbox execution
limits remain explicit. Programs that stop before exhausting a search must return
their continuation and mark their aggregate incomplete.
