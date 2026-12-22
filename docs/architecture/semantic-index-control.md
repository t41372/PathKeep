# Semantic index control

`WORK-AI-INDEX-CONTROL` backend contract for the semantic index of browsing history: which index
serves, how builds are queued, what is on disk, how a build brings an index up to date, and what
each archive operation does with it. Since v0.6.0 the index holds one vector per page text and
reads only the pages that changed; [the trade-off](semantic-index-incremental-tradeoff.md) says
why it replaced the per-visit index of v0.5 and earlier. The text each vector reads is in
[embedding-text.md](embedding-text.md).

## Which index serves

The chosen index is the configured embedding provider ID and its default model. `semantic_index`
reads readiness from the ledger (`ai_index_ledger`) primary key, completed indexes through
provider-ID prefixes, and active jobs through the existing state index. It never counts archive
visits or index files during status polling.

The serving index is the chosen one when it is complete, otherwise the latest complete index of a
provider that is still configured, otherwise the chosen one, partial or empty. A ledger row is
complete when its state is `ready` and its version is `semantic-pages-v1`; a `ready` row of
version `semantic-sidecar-v1` is a v0.5 index this version has not moved yet (below). Worker
context resolves the serving pair with the provider's current address and secret and the pair's
model, and resolves nothing while AI or semantic search is off (the reads then use words alone).
History and MCP use that runtime; Ask gives it to both search tools and run_code for the turn.

`AiIndexStatus` counts the chosen index for Settings: its pages, its vectors, and the bytes of
every model's index files. Its `ready` and `serving` (provider, model, pages, last update, whether
it is the chosen one) are the serving index's, so History names the index that answered and its
numbers, and says it is stale only when that is the chosen one. `ready` needs vectors and an index
read from this archive. Pages with no vector mean the embedding service returned nothing for their
texts (`IndexVectorsMissing`). History keeps semantic results per serving index (provider, model,
last update), so a newly published one asks again instead of labelling the old rows with it.
Ranked search adds `previousModel` only after reading the semantic plane of a pair that differs
from the chosen one; blank queries, date sorting, empty indexes and drift fallbacks do not.

The in-app sentinel uses the same static engine for query and build, with the current vault's
model paths. One process-wide strong `Arc` per canonical model directory retains the engine
between requests. Directory, verified-marker and model-file size/mtime changes invalidate it;
cache misses reverify hashes before loading. Query embedding and drift validation share the
selected engine. This retains model memory until replacement or removal instead of rereading and
converting the weights for every search.

## The queue

Queue payload JSON carries an optional model snapshot and the build's progress. Existing columns
keep their meaning: stop 1 cancels, stop 2 pauses, and `error_code` distinguishes user, service
and queue pauses. Queue resume only touches NULL pause reasons. A stop wins over a concurrent
success or failure in the same Intelligence transaction; readiness checks the persisted stop flag
in its final transaction too. Legacy payloads without a recorded model cannot run: startup cancels
every active such job. A build started again goes on from what its index files hold, not from the
payload; the payload's progress is for the screens, and jobs written before it start at
`Planning`.

User enqueue and automatic enqueue decide inside the owner write transaction:

- A user request reuses the pair's active build (replaying it if paused) and cancels other writers,
  including clear jobs. An explicit reset ends every index job (`clear_index_jobs`) and queues a
  rebuild.
- An automatic request (after a backup, or at open) needs the chosen pair's ledger to be complete
  or still moving from v0.5, and no active job of that pair. It is not queued when the index has
  nothing to read: its manifest is complete and the change feeds and Insights keyword searches
  are where it last read them (`page_vectors::has_work`), so a backup that brought nothing costs
  nothing.

Turning semantic search or AI off ends every build (`cancel_index_builds`, called when the
settings are saved): one that waits or is paused is cancelled, a running one is told to stop, and a
rebuild's files go. A job that only clears an index goes on. A claimed build that finds semantic
search off, after a restart, a restore or a late backup, cancels itself before it reads a page, and
playing a cancelled one again is refused (`semantic-index-disabled`). What was published stays on
disk, so turning it on again goes on from there.

Claims allow one index writer; the worker owns a waiting admission token from claim through
cleanup, so a new claim never waits behind cleanup with an aging lease. No mutex stays locked
during the work. The worker loads configuration again inside that guard and builds with it, so a
service added or changed while the archive is open is seen. Explicit run-now uses a nonblocking
lock attempt and returns status when another build owns it. Build status excludes clear-only jobs
and prefers a running build over other matching work.

Only progress that saved a piece renews retry attempts. Typed embedding-service errors survive
added context. Exhausted retries pause the build. A drain stays alive while a queued retry
waits for its `available_at`, without depending on UI polling: it sleeps until the earliest due
time, capped at 30 seconds, and exits when paused or no queued index job remains. Local database,
configuration and consistency errors remain failures.

When a job's success is recorded, the same Intelligence transaction asks whether either change
feed moved past what the build read (`feeds::moved_on`). With automatic indexing on for the
still-chosen pair, a change committed while the build ran gets an update of its own; a stopped
job or a clear creates none. At the start of every index job and after each one that succeeds,
the index of every model other than the chosen one and the one searches read is removed, ledger
row and files. Saving a model choice alone leaves the old files in place. Once the chosen
model's index is complete, cleanup removes the previous one. A person who never builds the
new index can remove the old one in Settings at any time.

### Service pauses

The [provider check](desktop-command-surface.md#ai-provider-checks) and a refused batch use the
same LM Studio model diagnosis. A batch with `bad-model` or `not-embedding-model` from the model
list pauses the build on that attempt, with no backoff or automatic retry. A refusal without a
model diagnosis keeps the existing retry budget. A regular build makes up to three attempts,
waiting 30 seconds before the second and 60 seconds before the third.

When the build pauses, `semanticIndex.build` and the corresponding `AiQueueJob` in `recentJobs` and `list_ai_jobs`
both carry `pausedBy: "service"`. The job keeps its queue `errorCode: "service-unavailable"`.
The service's own text appears in `pauseMessage` on the build and `errorMessage` on the job.
A transport failure retains its diagnostic chain.

```json
{
  "jobId": 1,
  "state": "paused",
  "pausedBy": "service",
  "pauseMessage": "No models loaded. Please load a model in the developer page or use the 'lms load' command.",
  "modelError": {
    "errorCode": "not-embedding-model",
    "model": "qwen3-embedding-0.6b-dwq",
    "modelKind": "chat"
  },
  "progress": { "phase": "pages", "done": 0, "total": 1, "made": 0 },
  "done": 0,
  "total": 1
}
```

Both objects use the same optional `modelError`. For an absent ID its value is
`{"errorCode":"bad-model","model":"text-embedding-qwen3-embedding-0.6b"}`. Omit the field
without a list diagnosis and on all other states, including a queued retry.

The queue saves `modelError` in `ai_jobs.payload_json` in the same transaction as the pause and
message. Each later service failure replaces it with its own answer, or removes it. Reads return
it only while the build is paused by the service, and new readers must keep that rule: a build
cancelled while paused keeps the old diagnosis in its payload, through a replay. Only its next
service failure replaces it. Replay resets the attempt count and, for a build paused by the
service, clears the diagnosis. If the model is still missing or still listed as chat, the first
attempt after replay pauses again.
Older jobs default to no diagnosis. The v0.5 reader ignores the extra member after handoff.
The field follows the Intelligence database through open, snapshot, restore, encryption changes
and wipe. Move exports omit that database. No index files or schema change. The worker test
`service_pause_keeps_the_model_verdict_in_settings_and_tasks_until_replay` checks the stored
reason through both reads and replay.

## Files on disk

Each model has a directory `derived/semantic-index/<stem>/`, where `<stem>` is
`ai_sidecar::provider_table_name(provider, model)`. It holds:

- `current`, the manifest searches read, and `building`, the manifest a rebuild or a check of
  every page fills beside it;
- piece directories (`generation-…`). A piece adds vectors (text keys and int8 codes, numbered
  after the pieces before it), lists url rows (ascending, each with the number of its text's
  vector, or why it has none), keeps its vectors' keys sorted for lookup, the texts the
  embedding service could not embed, and keyword-search vectors;
- while a build runs, `answers-<lineage>-<n>`: what an embedding service answered for the index
  of that lineage, one file a batch, kept until a published piece holds it (see "Stops,
  cancels, crashes").

A url row is a page as one browser profile has it: its address, that profile's title, the page's
best enrichment. A url row reads the entry of the last piece that lists it. Two url rows with the
same text share a vector, so a page visited again costs nothing and a text seen before is not
sent again.

A manifest records the generation (publication, lineage, provider, model, endpoint, text format,
dimension, pages, url rows, vectors, keyword searches, complete, built), the change-feed positions
it read, a first build's progress (`fill`: the last page read, the positions it started from,
and whether it copies vectors from another index), the Insights keyword-search stamp, and its
pieces. Every file is written through `SealedFiles`: zstd, then sealed with the
`BrowsingSemanticIndex` subkey of the archive's key when the archive is encrypted, written in
place by atomic replace otherwise. Answers files are written without a sync: one a batch would
cost more than the requests it saves, and one a crash damaged only costs its batch again. Pieces
are never changed once written. A manifest is replaced
only under the publication lock (`SWITCH`), and only over the manifest the build read, so two
builds never interleave their pieces; files no manifest names are swept under the same lock.

## How a build runs

**First build.** With no complete index, a build fills `current` itself. It publishes its
manifest, still empty, when it starts, so a build that ends before its first piece is gone on
with under the same lineage. It reads every page in id order, 512 at a time; a page is listed
in the piece once the service answered every text of it, in page order, after each embedding
batch. It publishes a piece every 65,536 url rows, so searches use what it has. Once every page
was read, it reads again the pages that changed meanwhile, then the keyword searches, and only
then is the index complete. The next build of an unfinished index goes on after the last page it
published.

**Update.** A complete index reads only the pages the change feeds name after the positions it
stored, writes one piece with the url rows whose text changed, and publishes it with the new
positions. Texts it already has a vector for are found by key and not sent again. Then the
keyword searches, when Insights has published a new generation or added searches to the one it has
(the stamp names each browser profile's generation and the newest visit it holds a search of), then
a merge when the plan says so. Insights runs after the backup that queued the update, so a search
first made since the last backup gets its vector at the next one.

**Rebuild.** One the person asks for fills `building` while `current` keeps serving, and takes
its place when complete; a rebuild that finished but stopped before that takes it at the next
build instead of starting over. A rebuild goes on only in its own job. Cancelling it removes what
it wrote at once (`discard_rebuild`): the index it would have replaced stays, and no later job
takes it up. One that could not be removed then is dropped by the next update, which never takes
up a rebuild.

**Check of every page.** An index read from another archive (restored or moved in: another
origin of either change feed) is not served, since its url row numbers name other pages here.
The next build fills `building` reading every page and copies the vectors `current` has for the
texts it reads, then takes its place. With updates after backups on, the archive asks for that
build as soon as it opens (`resume_index_work`, also after a restore or an import puts it in
place), so searches that say the index is being checked do not wait for the next backup. Unlike a rebuild, a check goes on in any job but a rebuild,
which replaces it. A piece read while the archive was replaced is not published; the build checks
every page again, three times at most before it gives up.

**Older text format.** An index made from an older text format takes updates like any other, the
pages read in the current format, and keeps its format and the note that only a rebuild updates
it. The rebuild makes every vector again, since its texts' keys differ.

**Stops, cancels, crashes.** A pause or cancel is seen before each embedding batch and while the
service works on one, every 250 ms, so a build never waits for a service that holds its answer.
A stop the person asks for, or a service that stops answering, publishes the piece read so far
first: what was listed, which is whole pages in page order, so the next build goes on after the
last of them. A first build keeps it in `current`; a rebuild that was paused goes on in its job,
and one that was cancelled is removed with all it wrote. A build stopped because the archive
closes, was replaced, or its job went to another worker publishes nothing.

What an embedding service answered is kept beside the index until a published piece holds it,
so a build killed, an app that quit or a computer that crashed sends none of it again: the next
build of the same lineage adds it to its first piece before it reads. The files of every other
lineage are removed when a build starts; a discarded rebuild, a cleared index and freeing the
index remove theirs. A file that does not read back whole (a hash closes it; an encrypted
archive's seal checks it too), or holds vectors of another dimension, is removed and its batch
sent again. An engine in PathKeep's own process makes a vector again faster than a build reads
one back, so nothing it answers is kept. Keyword-search vectors are few and not kept.

A crash leaves at most a piece no manifest names, swept by the next build, and the answers kept
so far. Nothing a build writes changes what searches read until its manifest is published.

## Change feeds

- **Archive:** `search_page_changes(page_id, last_seq)`, written in the same transaction as the
  change to a page's address, a title or its visits (Archive migrations 24 and 25, the second an
  index on `last_seq`). Its origin is `archive_meta.runOrigin`, drawn when the archive is made
  and again when a restore or a move file installs another one.
- **Intelligence:** `enrichment_changes(canonical_url, last_seq)`, written in the same
  transaction as an enrichment (Intelligence migration 5). Its origin is `enrichment_feed.origin`,
  drawn when the database is made and again when a restore installs a copy of one.

A build reads a position in the same snapshot as the changes after it, so a change committed
meanwhile is after the position, never between. Numbers of another origin are never compared:
another origin means every page is read again.

## What searches read

`score.rs` reads a published index: the vector each url row reads and the url rows that read a set
of vectors, every vector's score against a query vector, chosen vectors' values and keys, the score
above which two pages count as related, and the keyword searches' vectors and scores. Pages of
codes are read under the publication lock, so a publication never removes a piece a search is
reading. The url rows and keyword searches of a publication are read once and shared by every
search of it. A publication that changed which vectors exist or their numbers (new pieces, a merge)
makes every read of the one before fail as stale; one that only moved the feed positions keeps
serving. Visits are not in the index: a search reads them from the archive (the latest visible
visit of each url row), and date, profile and browser filters are checked there, as for words.
Related pages, period topics, similar searches and search groups read the same publication.

## Merging pieces

After an update, the plan merges every piece once the base is mostly entries and vectors no url
row reads any more, or once the pieces after it outgrow it. Otherwise it merges, among the pieces
after the base, from the first one that is not at least twice the size of those after it, or that
is mostly replaced, leaving out the piece the update just wrote. A merge of some pieces keeps every
vector at its number, so later pieces need no rewrite; a merge of every piece renumbers the
entries and leaves out unread vectors. So each byte is rewritten a few times over the index's
life, not once per update.

## Archive operations

| Operation                                | The index                                                                                                                                                                      |
| ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Backup, import, title or visit changes   | Each change numbers its page in the archive feed in the same transaction; the next update reads it.                                                                            |
| Undo or restore an import                | The same: the pages whose visits were hidden or shown again are numbered.                                                                                                      |
| Enrichment stored                        | Numbered in the Intelligence feed in the same transaction.                                                                                                                     |
| Take a safety copy                       | Not copied (rebuildable).                                                                                                                                                      |
| Restore a safety copy                    | Kept. The restore draws new origins for both feeds, so the index is not served until a check of every page takes its place; the check copies every vector whose text is there. |
| Import a move file                       | The whole `derived/` folder is replaced, so the index is replaced too, as in v0.5.                                                                                             |
| Turn encryption on or off                | Made again: its files are sealed with the archive's key.                                                                                                                       |
| Change password                          | Kept: the same data key is rewrapped.                                                                                                                                          |
| Export a move file                       | Not included.                                                                                                                                                                  |
| Delete all data                          | Removed with `derived/`.                                                                                                                                                       |
| Prepare the archive for PathKeep 0.5.0   | Removed (below).                                                                                                                                                               |
| Free the index while semantic search off | Removed after a review (below).                                                                                                                                                |

The [layout catalog](archive-layout.md) defines which files each path handles.

## Upgrading from v0.5

v0.5 kept a per-visit index under `derived/vectors/`. A `ready` ledger row of version
`semantic-sidecar-v1` means that index was complete and this version has not moved it yet. With
updates after backups on, opening the archive asks for one update at once (`resume_index_work`);
it is a first build that copies, for each url row's text, the vector v0.5 kept under the key v0.5
gave the same text (`page_vectors::visits`), so those texts are not sent to the embedding service
again. Vectors of another model or text format, a file whose header does not parse, a vector of
zeros or not finite are not copied. A usable v0.5 index is removed only once the new index is
complete, so a move that stops keeps them for the next one. While it moves, searches read what was
moved, like any first build. With updates after backups off, nothing moves until the person builds
the index, and Settings says that this version keeps the index a different way and that Build
index moves the old one over without sending its texts again (the in-app model sends nothing, so
its sentence stops before that). `SemanticIndexState::older_to_move` tells it: the chosen pair's
row is `ready` and of v0.5's version, and the header of the file it names says the move can copy
from it. Both differ from what the trade-off's §8 accepted; the user chose this in §9 there.

An index v0.5 made from an older version of the page text can't be moved, nor one whose file is
gone, nor a row handed to 0.5.0, which names no file until 0.5.0 builds again (below). It reads as
an index still to build: Settings says the model has no index yet and how many pages building one
reads. Like any first build that sends every page to the embedding service, so only the person
starts it. Neither opening the archive nor a backup does (`semantic_index::unmovable`).
At every build start, `visits::remove_others` keeps the visit folder of a retained model only
if `page_vectors::copies_visits` can read a compatible header through its lineage pointer.
Starting a build changes the ledger to the page version but keeps the pointer. The same check
therefore protects a usable source after a stopped move and discards an incompatible one even
if a previous build created the page folder.

Intelligence version 6 drops `ai_embeddings` and `ai_embedding_totals`, v0.5's per-visit rows; the
move reads v0.5's files, not them.

## Handing the archive to PathKeep 0.5.0

0.5.0 cannot read, count or free this version's index, and without its per-visit rows it cannot
keep a v0.5 index either. Preparing the archive for it makes those tables again, empty, rewrites
every ledger row as 0.5.0 writes an index with no files (version `semantic-sidecar-v1`, no
pointer), and once the archive is handed off removes `derived/semantic-index` and
`derived/vectors`, a v0.5 index that was still to be moved included; asked again after a stop,
the preparation finishes the removal. 0.5.0 then takes a `ready` row for a complete index and
updates it after its next backup, which builds its index from the beginning, as the trade-off's
§8 accepted. Back in this version, a `ready` row of that version is treated as after an upgrade:
moved, or left for the person to build when 0.5.0 never built its index.

## Reviewing and removing individual indexes

Settings can [review and delete selected indexes](desktop-command-surface.md#review-and-delete-semantic-indexes)
with semantic search on or off. A model can have two entries, one for its page folder and one
for `derived/vectors/<stem>/`, where v0.5 kept its visit index. Even an empty model folder
appears. Any files left under `sidecars/semantic-index/` count together as one unused
`legacy` entry. It has no model or ledger row.
The ledger version identifies which folder owns the pair's single row. A page manifest or
v0.5 header can identify a model without that row. The folder name alone can identify a known
provider and model. An unreadable identity leaves the entry available for removal.

The review uses the same choice of serving index as search. An incomplete chosen page index is
labelled `building` even between builds. It also serves if no complete index is available. An
older complete index can be removed while a new one is being built. The next search makes the
usual selection from the remaining rows, falling back to the chosen model's partial index.

A changed ledger row expires the review for that entry. For a selection that stops a build,
the ledger stamp still detects a start or finish, but the build can keep writing batches between
review and confirmation. Other selected entries must also match their reviewed file names,
lengths and modification times. Unselected indexes can change. The review reads manifest counts
and bounded v0.5 headers without scanning vectors. Linked index folders are refused. Links inside
them are never followed.

A browsing deletion excludes backups. The first Intelligence transaction checks every selected
row and requests cancellation of the chosen model's work when its pages or a reusable move
source are selected. A running writer may still save a last batch. A writer claimed just before
deletion can even restore a ready row when it starts. An automatic request from a backup that
already released its guard can then queue a late update.

Deletion waits for the running writer's execution permit without a database session or the
publication lock. With that permit held, a second Intelligence transaction cancels any late
update for the pair and repeats the page ledger change if the page folder was selected. A
subsequent automatic request finds no complete row. Only a manual build can start again.
Under the publication lock, deletion measures the regular files just before removing the
selected folders. The returned size includes batches written while the writer was stopping.

A reusable v0.5 source is labelled `older-to-move` both before and after the move starts.
Removing it stops a queued, running or paused move so resuming it cannot send the remaining
pages to the service. If the person keeps the partial pages, their files and page ledger stay.
If the person deletes only the pages, the retained visit lineage stays in an incomplete
`semantic-sidecar-v1` row for manual reuse. Deleting both removes the row.

Agent conversations have [their own publication and removal rules](desktop-command-surface.md#agent-conversation-ai-access).
Review reads the Agent files without starting recovery. An unavailable conversation store leaves
the browsing entries visible. For a mixed selection, deletion checks Agent permission and the
reviewed generation before touching browsing data. It releases the settings gate during browsing
deletion, then checks again under the gate before removing Agent files. If the second check fails,
the browsing deletion stands and the Agent files stay.

## Freeing the index while semantic search is off

Settings can free every model's index files, including v0.5's, while semantic search is off. The
review lists what is on disk; removal checks that nothing was written since (a file, an
Intelligence write), cancels a paused build and forgets the ledger in one commit, then removes the
files under the publication lock. A backup or an index build queued or running refuses both steps.
A folder linked outside the archive is refused, never followed.

## Progress

A build reports its phase (`Starting`, `Pages`, `Changes`, `Searches`, `Merging`), the pages
listed in it and, when it reads pages, how many it reads, and the vectors the service made so
far. It tells after each embedding batch, at most every 250 ms: a new phase or a published piece
at once, and what was not told yet while the service works, so the count never lags a batch.
The count covers only pages listed whole, so it never goes back after a stop. Both screens share
the formatter and phase labels; only the phases that read pages show how many of how many.

When the background drain finishes handling an index job (succeeded, failed, cancelled, paused by
the service, or waiting for a retry), the desktop shell emits `pathkeep://ai-index-job-ended` with
the job's id and state; the dev bridge forwards it. The app reads its snapshot again on it,
whichever screen is open, so History's semantic search and Settings learn about builds and
after-backup updates that end while they are not watching the queue.

## Proof

Feature acceptance belongs to reviewer E2E (`tests/e2e/semantic-index.spec.ts`: a first build
interrupted and continued, another model's index, an older text format updated and then rebuilt,
a rebuild that serves the old index until it is complete, a cancelled rebuild that leaves the
index as it was; `semantic-v05-move.spec.ts`: a planted v0.5 index met on the first open with
updates after backups off, Settings' sentence, and a build that sends only the text v0.5 lacked). Rust regressions in `ai/page_vectors/tests.rs` and `visits_tests.rs` cover
updates matching a build from nothing, the change feeds of every write path, stops and crashes
at each step, merges, another archive, the v0.5 move, and cancelled rebuilds;
`stops_tests.rs` covers a stop that keeps what the service answered, a pause while the service
holds a request, the count moving with each batch, a build killed while the service works (also
with a damaged kept file) that sends nothing again, and a killed rebuild's answers going with it;
`vault_lifecycle::group5` covers the handoff to 0.5.0.

## Saved Agent passages

The Agent switch adds a separately consented corpus. Its owner reuses the configured document/query embedding engines, role-specific prompts and int8 dot-product scoring. A generation deduplicates 1,024-scalar passages by SHA-256 and maps each record and chunk to its vector. The staged pages contain hashes, dimensions, quantized vectors and integer addresses. Passage text is read from the current, visible source interpretation when a result is delivered. Worker batches check the current grant before provider calls. Only the final generation switch makes a completed build visible. [Commands and progress units](desktop-command-surface.md#agent-conversation-ai-access)

A later pass reuses the quantized vectors of unchanged passages for the same provider selection, output width and model. It rebuilds the address map against visible current records and carries forward only referenced vectors. Opening an enabled archive checks for a missing or stale generation. A ready generation needs no provider key lookup for its Settings status.

[Linux conversation corpus, model and measurement method](research/agent-history/semantic-index.md)
