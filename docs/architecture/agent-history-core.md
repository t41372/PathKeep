# Agent history core

Status: implementation contract, 2026-11-11; identity, what a run observes,
retention, user state and optional encryption were added 2026-11-13, for the
reasons in [agent-history-product-design.md](agent-history-product-design.md).
This document records the independently usable library requested by the user;
product UI, onboarding, scheduling and IPC integration remain outside this work.

## Scope and evidence

Required adapters: Claude Code (including locally retained desktop/Cowork records),
Codex CLI/desktop, pi, and `deepseek-ai/deepseek-harness`. Additional formats require
source evidence. Cloud-only history is not silently fetched. Resume and source
migration are research only. Source files are never modified.

Research lives in [research/agent-history](research/agent-history/). Each report
records upstream revisions, exact storage behavior, differences between raw backup
and searchable projections, and limitations. Local private examples stay outside
Git; checked-in fixtures contain synthetic content in verified native formats.

## Boundaries

The `agent-history` Rust crate owns discovery, capture, retained revisions,
normalization, queries, exports and capability reports. Its standalone
`pathkeep-agent-history` CLI is the real E2E entry point. It has no Tauri, UI,
provider credentials, cloud service or model dependency. It must not confuse
imported agent history with PathKeep's own assistant `derived/agent.db`.

Adapters describe source layouts and interpret native evidence. They do not own
archive writes, retention, project merging or UI labels. The capture engine
handles streaming I/O, source stability, cancellation and raw byte preservation.
The archive handles bounded transactions and publication. Queries use stable
identifiers and bounded pages. Source-specific data remains available alongside
the common model instead of being forced through a lossy message-only schema.

A **source** is one file. A **conversation** is what a person would call one: it
has one or more sources, an id derived from native evidence (never from a path, a
counter or capture order), links to a parent or to the conversation it was forked
from that are resolved when read, and user state (star, put away, trash, title)
that is stored with the evidence and survives reparsing, rebuilding the index, a
moved file and a second root. Each adapter states its own identity rule beside
the reason for it.

A scheduled request joins its own Agent producer after browsing releases its locks. Each kind records its outcome, saved or confirmed work, omissions, reason and run reference in the attempt JSON.

Capture queues a changed source until the end of its root. Its one retry uses a fresh inspection and the approved directory identity. Dependent references wait for the same verified bytes.

The absence pass examines unseen paths beneath the same admitted directory after enumeration. Only a missing entry on a pinned metadata lookup establishes absence.

On Windows, discovery also probes the Claude and Anthropic package families under LocalAppData. Each existing Desktop data directory receives its own ordinary directory grant.

Windows grant matching treats ordinary and verbatim drive prefixes alike and compares path components by ordinal case-insensitive name. The saved canonical root still supplies its identity and anchors the open.

When a genuinely new revision has a verified prefix predecessor, the sealing transaction copies the latest binding for each reference key with its target revision and original observation time.

Codex reports carry the SHA-256 of the decoded stream only after verified EOF. Membership checks the raw digest and, for Codex, its decoded alias before recording them together. A novel digest protects an imported conversation from undo even when maintenance or an unchanged recapture first publishes a previously committed head.

Open-time maintenance scans retained heads by harness and source ID in batches of 128. Each batch checks the published reader membership and current parser, then keeps the producer lease through reconciliation and search synchronization. A backup preempts the batch. The same archive resumes after a temporary pause. A published unreadable generation at the retained head is current. For a head the parser cannot publish, the reader store remembers the revision and parser limits tried until the head or parser changes.

The reader and the evidence are separate databases, so a publication can move a conversation to a new ID before the evidence records it. A manual reparse that is stopped after publication still records the membership first; only search and cleanup stop. A backup stopped between a source's publication and the end of its membership batch, or a crash at that point, leaves the evidence behind. For an unchanged revision, open-time maintenance therefore compares the two IDs as well. When the complete set of sources has moved to a previously vacant ID, it replays the ordinary membership observation for the group, including sources on later pages. A split or merge waits for the next capture or reparse of those sources. Until the two agree, Undo of a move import withholds every conversation of the receipt on which they disagree, under either ID, in the preview and in the undo itself: the reader's family under the new ID can hold another import's or this computer's sources, so undoing it could move them to Trash too.

Publication and attachment reads use the same ordered native media slots. Top-level images retain their inline-N keys. Newly supported slots have a separate inline-nested-N sequence and carry their producing tool call when applicable.

DeepSeek object references are verified against the sealed revision digest before a binding is created. A damaged observation can coexist with a readable earlier binding.

Codex accepts a tool home with only config.toml, auth.json or its log directory, as well as either named history subtree. Pi presents a linked sessions child to the no-follow walker before considering a fallback root.

## Preservation contract

- Preserve every captured byte, including unknown event types, malformed records,
  incomplete tails, older source generations and compressed streams. A parser
  limitation must not turn a successful raw capture into discarded evidence.
- Do not identify a file solely by a session ID. Codex lineage can reference a
  physical rollout ID; DeepSeek generations belong to one logical session. A
  Codex rollout that continues another names it with two numbers that count
  differently: the byte offset is a position in the named rollout's own file,
  the ordinal counts along that rollout's whole history (what it inherits plus
  its own records before the offset). The line of a conversation is read through
  the whole chain. If a continuation repeats a physical source, traversal stops
  at its first repetition. Each affected current line remains readable and
  incomplete, with a path-scoped `lineage_unresolved` diagnostic whose detail is
  `cycle`. An undecodable native prefix also leaves the continuation unresolved.
- Preserve native event identity, parent relationships, source locator, record
  ordinal, timestamps, origin hints and native payload. Unknown origin stays
  unknown. Folder slugs are not reliable project paths.
- Report discovery failures, missing lineage/attachments, unstable sources,
  unknown versions and normalization limits explicitly. Raw coverage and query
  coverage are separate facts. A partial run cannot report complete coverage.
- Retain previous successful versions when a source is rewritten, truncated,
  disappears, becomes inaccessible, or parsing fails. Never mirror deletions. A
  revision that is a byte prefix of its successor keeps its record and shares
  the successor's bytes; a snapshot of a tool's state database keeps only its
  latest verified copy. A source's retention never moves to a kind that keeps
  less once it has revisions.
- Every run records which known sources it saw and which it did not, for the
  roots it could read. A root that cannot be read says nothing about its files.
- Attachments are captured only through known adapter locations or explicit
  references within approved roots. Conversation text cannot authorize arbitrary
  filesystem reads. No network fetching of referenced URLs. An attachment that
  was not kept is counted on its conversation and reported with its class, never
  its target; it does not make the conversation incomplete. Offline reparse
  reports `missing` when a binding identifies a revision whose bytes expired.
- One bounded read beyond the tools' folders: the git facts (top level, common
  directory, branch, remote URLs without credentials) of a folder that a session
  record names in its structured working-directory field. Only `.git`, `HEAD`,
  `commondir`, `gitdir` and `config` are read, each capped, no link below `.git`
  is followed, `git` is never run, and `backup --no-git` reads nothing.
  The facts are extra: a `.git` that can't be read is a note on the folder
  (`git_not_permitted` when the system refused it, which on a Mac means iCloud
  Drive or Documents without Full Disk Access; `git_unreadable` otherwise),
  never something the backup didn't save. It is met again in every backup, one
  per folder, and once made dozens of runs "incomplete" (user 2026-12-19).
- A capture is a validated file snapshot, not a claim that all harness processes
  stopped at the same instant. SQLite needs an actual consistent read/snapshot;
  copying its database/WAL files independently is not a consistency proof.

## Storage decisions

Follow ADR-012: new relational storage uses Turso, full-text search uses Tantivy.
Archive, projection and search files follow the archive's encryption choice,
which may be none (`init --no-encryption`); temporary spill files are encrypted
either way. Reuse `vault-store` and `vault-crypto`, including the password
envelope; do not introduce another crypto format or plaintext staging directory. The standalone archive owns its root, envelope and format marker.

In the desktop app, blocking callers obtain an `Arc<agent_history::Archive>` from
`Vault::agent_history()`. All clones of one open vault share the first successful
attachment. The library checks both conversation roles and their encryption mode,
then runs the same recovery as standalone open. The vault supplies the dedicated
search directory and its derived subkey in encrypted mode. Opening or attaching
does not discover sources. A failed attachment can be retried.

The desktop runs capture on a blocking coordinator. Reparse, search and export
also use blocking callers. A Claude or Codex root with fresh transcripts gets
preparation lanes: one fewer than the available CPUs, at least one and at most 16. The lanes share one byte allowance of 32 MiB per lane, at least 128 MiB.
Each lane reads a file once under its grant, then hashes, slices and parses it
from those bytes. Lanes write nothing. Decoder permits cover reads from the
archive, not the parsing of freshly read source bytes.

The coordinator takes results in discovery order and checks the file's
identity against the inspection. A file whose change time was less than two
seconds old when it was read is read again in full before it joins a group,
because on a coarse filesystem a same-size rewrite in place keeps the identity.
A file rewritten after its read is saved as it was read, complete and
consistent; the next backup saves the newer bytes.

Adjacent files share transactions. A group closes at 32 MiB of evidence data,
32 MiB of reader-model data, 8,192 statements or 128 files, whichever comes
first. A window holds up to eight groups and 32 MiB of prepared bytes. A large
file spreads its slices over several transactions, and only the last one
switches its head. A crash or power loss loses only groups that hadn't
committed. The next backup redoes them; no file is left half saved. Progress
follows committed groups, not single files. A publication worker starts
publishing eligible heads within about 350 ms, even while the next group is
being written.

Each group is first sealed privately in evidence. At most three sealed groups
wait to become public. On an evidence read connection, a verifier reads every
sealed manifest back through EOF and checks each chunk, the offsets and the whole
digest against the digest the lane computed from the source. Only a verified
revision can complete. Completion runs in group order: the conservative coverage
write precedes the evidence head switch. An ordered installer follows with the
reader model, with at most two installs pending, so completion can run up to two
groups ahead of the reader model. The source projection switch precedes the
membership receipt, and a window is released only by install and membership
receipts.

A readback failure affects only its file. The run still saves every other file
and root. When a stored chunk fails its own checks, the run retries that file
once, encoding its slices fresh, and replaces the chunk's data only with source
bytes of the same SHA-256. Older revisions that share the chunk become readable
again. If the retry fails too, the file keeps its preceding head and gets a
`damaged` warning, and the run ends partial. Store errors, I/O errors and
cancellation still end the run. Recaptured content that matches an existing
complete revision reuses it only if that revision reads back in full; otherwise
the new verified revision becomes the head.

For a Claude subagent, an inventoried `.meta.json` keeps the child pending
until capture has processed its launch metadata as well as its transcript.
Root completion, run completion and cancellation drain eligible heads. Interrupted
runs recover from the source transactions’ durable tickets.

Admission registers the source, records the sighting and tallies the visit in
evidence. Native zstd input retains its codec. A reusable hash is checked again
in the writer transaction; if reclaimed, the producer supplies the missing
encoded payload before retrying.

A native file can skip its content read when its filesystem identity, size,
modification time and change time match the evidence for its latest saved revision.
Unix supplies the device, inode and timestamps with nanosecond fields. The
device number is recorded but not compared with a later backup, because a restart
can change it. The same goes for the marks kept with Devin's last census. Windows
supplies the volume serial number, file index and timestamps in 100-nanosecond
ticks. The evidence database keeps one local observation per source in
`ah_file_facts`. An older archive starts with an empty table. A safety copy keeps
the observations. A move export leaves the table empty.

A complete read establishes these facts only when the named file and the open
handle agree before and after reading, the digest matches the saved bytes, and
the file's change time was already two seconds old at the start of the read.
This leaves a full timestamp tick between a qualifying write and the read on
coarse filesystems. A changed, unavailable or deferred input needs another read.
The digest still decides whether the archive saves a revision. SQLite retains
its logical snapshot procedure.

On Windows, capture shares read, write and delete access to the source. The
metadata handle closes as soon as the probe has its facts. Windows can defer
timestamp updates until the last writing handle closes. A same-size write can
therefore pass unseen during that backup. Once the writer closes and the new
timestamp is visible, the next backup reads the file and saves the changed
bytes. A program with write-attributes access can explicitly restore both
LastWriteTime and ChangeTime. If it rewrites the same file in place at the same
size and restores both times, the four facts still match and capture skips
the content read.

Complete root listings advance the last sighting for present sources. A disappearance
freezes that time and starts a missing interval. Seeing the file again ends the
interval. An imported source keeps the exporting computer’s last sighting until it
is observed locally. An incomplete listing preserves just the sightings that
its root timestamp cannot account for. Unchanged files contribute to the run totals without another individual
sighting or file receipt. Earlier receipts remain readable. An unchanged native
revision can still need interpretation, reference checks or publication from its
saved copy.

During verification the coordinator may keep up to 16 MiB of authenticated
bytes for the newly committed transcript. Readiness, parsing, reader-page
construction and identity can borrow this buffer for that exact revision.
These reads bypass `RawReader` admission under the existing backup lease.
Large files, an earlier duplicate selected at commit, and recovery use retained
readers. A retained reader checks admission even for a buffered slice.

A maintenance lease stops admission and drains active file users before freezing
the store. Close permanently revokes them, releases the search key and closes
the store. A capture or reparse has its own cancellation token. The coordinator
checks cancellation while waiting for a lane and signals the lanes' stop token,
including waiters for the scan slot. Leaving the root cancels and joins the
lanes. Stop drains every group whose completion was acknowledged through its
install and memberships before returning; a group that hadn't crossed its
coverage fence keeps its preceding state. Pause applies to the lexical index update after those joins. Progress
callbacks must return for draining to complete.

When the worker receives a terminal result it logs one counts-only summary.
It times discovery, capture, indexing and finishing before UI throttling.
Overlapping native intervals show raw work or cached checks, projection, source
publication, membership and work between files, including rollups until indexing. Source bytes count reads from native file
handles, including headers, retries and lookahead. SQLite's internal pager I/O
is outside this figure. Found counts announced root artifacts. Visited counts distinct admitted files,
including references. Deferred counts visits without a captured or unchanged
raw outcome. If an error also makes the receipt unavailable, the log uses the
available progress counts and marks unknown counts with -1.

Raw bytes are split into 4 MiB slices, compressed with zstd and addressed by the
SHA-256 of their uncompressed bytes, inside the canonical database. Files the
tool already compressed are stored as they are. This gives atomic deduplication and avoids a second durability
protocol for object files. A revision publishes only after its complete chunk
manifest and source validation are committed. Incomplete attempts cannot replace
the current revision. Old raw revisions remain available for byte-exact export.

Retention queues unreferenced slices in the publication transaction and attempts
collection after commit. Backup checks the queue again after publishing the
search index. If collection still fails, the backup returns a partial run with
`slice_reclamation_deferred`. The next backup or archive open retries the queue.

A mark returns the state committed to the evidence database. If its catalog
mirror fails, the existing pending edit survives. Session reads, listing and
search retry the mirror before exposing user state and propagate a continuing
mirror failure. Opening the archive also replays pending edits.

Normalized projections are rebuildable. Publication keeps the last complete
generation visible until a replacement is ready. Bounded transactions and
streaming record parsing avoid whole-corpus materialization. Any resource limit
has an explicit diagnostic; there is no silent truncation for indexing.

Conversation search keeps one committed Tantivy searcher available throughout a backup. If the index directory is missing, the backup creates and commits the index at the current publication before capturing the first file. During the first save of a new archive, searches read that empty index and report how many published conversations are waiting for the final index update. The writer limits queued document bytes and commits complete replacements. The serving epoch in R selects the matching source projections and root summaries. Existing readers keep their epoch through delivery. The CLI retains its bounded top-results contract and strict currency check.

Records streams root cards by activity by default. Relevance first collects the rank and ID of every matching root. A record or title qualifies as exact when it satisfies every required group with a whole-word match. Exact roots come first, then title matches within each tier. Stable sorting preserves activity order among ties. Delivery fetches those IDs in batches and reads only records that could still contribute a preview. The paged API uses the same tiers, last activity and then descending message ordinal. Repetition changes the count only.

Before decoding postings, the search checks which paths in each field have all their terms. A required group with no surviving alternative across the selected fields rules out that segment. Otherwise the evaluator checks the surviving postings for order and adjacency. A record must satisfy every required unit across the selected roles. Each unit stands in one part at consecutive positions. The index leaves a gap between parts of the same field. One evaluator consumes either Tantivy positions or positions reconstructed from authored text, including for CLI, Ask and MCP. Each start counts once, even when several alternatives match there. Separate starts can overlap. The collector counts every matching record and retains the best three records per source for previews. The index supplies the total directly. Reading a preview checks the count in debug builds and supplies its original UTF-8 ranges.

Index version 6 stores folded whole words and identifier endings in separate namespaces at the same position. Words over 128 bytes retain a readable beginning and a hash, without identifier endings. Prefix lookups walk the term dictionary without a limit on expansions. Prefixes beyond the retained beginning and regular expressions read complete authored parts. Reader Find reads the current conversation publication and includes descendant titles, calls, results and reasoning. It defers negative clauses to the evidence pass because tool text can disqualify an early match. [Desktop command surface](desktop-command-surface.md#records-search-and-reader-find)

An empty eligible result triggers a retry for unquoted Latin words. Levenshtein automata walk the pinned whole-word dictionaries and check live title overrides. The first distance that yields a visible result wins. Only substitutions proven by qualifying records and titles reach the caller. Find only replays supplied changes. It numbers authored occurrences before tool-only matches within a record, while display positions still determine navigation order.

On visibility the owner recognizes the version 4 and 5 role fields as well as earlier supported schemas. It checks the index each time an archive becomes readable, whether or not folders are approved for backup, and starts nothing when the index is current. An index that is only behind because the person paused a backup's last step stays as it is; one that cannot be used is rebuilt whole. A new backup waits for the build before it captures, and can be stopped while it waits. It records an unfinished build in the reader database before retiring lexical files. Reopening resumes from retained spans. Search waits cancellably for preparation while the reader, lists and semantic directory remain available. The derived index keeps its existing encryption and lifecycle policies.

The list, counts, Records and semantic results distinguish Cowork by the elected Claude session's saved origin. All readers use the elected session directly. A missing Cowork folder descriptor does not change the tool. Projects and Insights still group by native harness.

The Linux release fixture seeds 120,000 root summaries and 120 normalized records per root before timing. It times a complete index build, consumes both search streams to their exact totals, then backs up a native Pi file and times the incremental sync at the backup's index phase. First-result time ends at the first nonempty card batch. Run `AH_SEARCH_ROOTS=120000 cargo test --locked --release -p agent-history --test screen_search_scale -- --ignored --nocapture` from `src-tauri`. [Measurements](research/agent-history/validation/conversation-search-linux.jsonl)

## Validation order

The user requires tests before implementation and test execution at the end.
First write failure scenarios and native-format fixtures, then CLI E2E and
targeted integrity tests, then production code. Run no test/build loops during
development. At the final verification phase, execute the core E2E, real local
read-only capture into an isolated archive, and `bun run check`. Fix observed
failures and rerun affected checks. Record actual platforms and missing evidence.

Required failure scenarios: live append and incomplete last record; same-size
rewrite; truncation/rotation; unknown events; corrupt compressed frame; absent
and escaping attachments; missing lineage; duplicate native IDs across roots;
multi-generation sessions; parser failures after successful raw capture; wrong
password; tampered encrypted state; interrupted writes and restart; index lag;
source permissions/disappearance; stable pagination; exact raw export; and
bounded processing of a large conversation. Every E2E leaves a repeatable report.

## Implementation and evidence

The [backup speed measurements](research/agent-history/backup-speed.md) compare first capture, unchanged files and large appends.

The [implementation notes](research/agent-history/implementation-notes.md) and
[capability matrix](../features/agent-history.md) record the shipped API,
supported formats, limits and remaining gaps. The [verification record](research/agent-history/validation/README.md)
contains macOS/Linux results and the 14.4M synthetic run under enforced 4 CPU /
8 GiB limits. Native replay, UI integration and Windows runtime validation remain
outside those results; an adapter name alone is not a completeness claim.

### Physical reads beside the native projection

A retained revision can be scanned into physical locators and per-record interpreter contexts.
JSONL spans include BOM and line endings; native arrays use the element span. A zstd locator
also identifies the independently decodable frame containing the record's first byte.
Archive scans bind locators to the source, revision ID, digest and transport. An authenticated outline page inherits that binding from its published source version. Standalone scans and deserialized locators carry coordinates only. A window reuses each authenticated slice across gaps and seeks directly when the next record falls outside it. A full
scan through EOF also verifies the revision digest. A short or damaged native frame has its
own error code. A malformed JSON row retains its exact bytes and reports framing coverage.

The `agent_history::read_model` API streams at most 200 selected records per window.
Callers keep the locator and context together. Each row carries a bounded exact-byte page;
a complete object also supplies native fields and typed text, reasoning, call-input and
call-result parts. When an object's raw page continues, the reader interprets the complete framed object and returns bounded typed display parts alongside the raw continuation. A comma in place of an expected array element has its own ordinal and a zero-byte malformed span. A trailing comma produces a document diagnostic. An empty array has zero physical records.
Private reader-page builders group encoded pieces by file, bounded by 512 KiB
or 32 pieces per transaction. They flush before dependent lookup/navigation
reads and before counting pieces and sealing the ready version. Selective
display, lookup spill/merge and navigation keep their own write boundaries.
Scan and window callbacks run outside store transactions. Two decoder permits
per archive cover evidence, published pages and row assembly. At most one runs a background scan. Two maximum 64 MiB native decoder windows use 128 MiB before archive slice decoding, interpreted rows and storage-engine allocations, leaving headroom on the 8 GiB machine. Callers enter the decoder queue in arrival order and can cancel while the other workers are busy. A prepared version can publish while the scan slot is occupied. Maintenance signals their cancellation token before draining active reads. A callback waiting
on downstream capacity must observe that token. A window uses its revision as of the start of the read. It can finish from authenticated bytes already fetched, or report expiry. Callers discard provisional rows on error.

The [removal matrix](research/agent-history/read-model-removal.md) tracks the existing SQL,
CLI and fault-injection contracts through cutover. The [measurement commands and oracles](research/agent-history/read-model-measurements.md)
cover both archive modes, native framing, source-order windows and outline rank seeks.

### Versioned conversation reads

A source publication is staged from its retained revision. The source projection commits a dirty ticket for every affected conversation. Private metadata batches resolve copy election, native base boundaries, alternative rollouts, recorded Pi leaves, child links, coverage and prefix-scoped attachment counts. The final ticket comparison and head switch run in one read-model transaction. A superseded reader gets a stale cursor. Interrupted work leaves a recoverable preceding head.

A conversation's per-record rows (turns, responses, operations, prompts, calls, attachments, notices, variants, mirrors, extras, activity hours) are shared between its versions instead of copied into each publication (`read_model/publication/versioned.rs`). Each row carries the conversation's `chain` number and the versions it is valid for, `born` up to but not including `died`. A new publication compares what it produces with the rows still current and writes only those that differ, ending the ones they replace; a version that became the head is marked served. Collecting a retired version deletes the rows it reads that the nearest served version on either side does not; a version that never served is undone. The per-conversation rows (summary, members, lines) stay one set per publication.

The child's head owns its parent link. A later exact-path match moves the child between parent listings when its head switches. Child pagination reads the current child index, so a parent's unchanged publication ID can span a change to its list of children. A source whose raw head changed retains its last readable text with partial coverage. An unreadable DeepSeek generation that has itself been published is current and incomplete. A healthy rebuild and a redundant ticket preserve the publication ID. A changed source attempt or repaired page generation can supersede it.

Use `reader_header` to pin a publication. `reader_sources` pages its member descriptors. `reader_outline` and `reader_window` address physical records on either the selected line or an earlier member branch. `reader_visible_window` uses ranked display bitmaps and the latest recorded Pi continuation. `reader_leaves` and `reader_leaf_window` expose alternatives. `reader_lookup` returns exact native-ID occurrences, `reader_children` pages resolved children, and `reader_record_bytes` expands exact evidence within the authorized member or inherited prefix.

Pi resolves each reference among definitions preceding the referring entry. A later reuse of an ID can be a separate leaf. Two eligible definitions leave that reference unresolved. The default selection follows proven parents from the latest recorded tip, including a readable tip whose own ID is missing. A missing or ambiguous parent produces an `unresolved_parent` divider followed by the proven suffix. Physical reads can still open every earlier ordinal. The root header is the recognized first object, including when blanks precede it. Explicit leaf requests cache reverse-ranked runs under the immutable source version.

Native interpreters identify structural boundaries independently of text. A compaction divider can therefore carry text, have no text, or expose a recorded pre-compaction token count. The Cline and Roo task-array adapters publish a typed divider for a summary entry. The rank directory indexes only blocks with visible records, so a seek across hidden records reads the endpoint masks. A sparse window gathers requested ordinals by version, shares authenticated outline pages and uses one decoded-work budget across all evidence runs. A hole in authenticated navigation returns `reader_rebuild_required`. A request whose publication moved returns `stale_cursor`.

A source receives rendered pages if any independently decoded native frame exceeds 32 MiB. Transport suffix and total source length alone do not establish that condition. Rendered reads bind the source digest and renderer version. Fallback reinterprets the evidence, using the original parser budgets if the outline itself needs recovery. Large display rows carry a truncation flag and their physical address. Native exports and raw download continue to use evidence.

`rebuild_reader_catalog` regenerates the reader tables from retained bytes and existing native session membership with live roots absent. It preserves the legacy event projection, runs, user marks and search index. Complete regeneration of those other subsystems from a blank pair of derived stores is the later full-rebuild step. Repair compares the immutable candidate outside the publication lock, then revalidates the serving version before switching. Both no-op decisions verify the serving rows and page inventory.

If recovery encounters a damaged publication, it parks that conversation’s ticket for rebuild and finishes healthy tickets. Its reads report `reader_rebuild_required`. Capture saves the versioned parse report before building reader pages. A parked dependent leaves discovery free to capture later files and roots. A source whose own page build fails keeps its native interpretation and an explicit member awaiting reader rebuild. An unchanged capture reuses the saved interpretation.

Collection skips a retired owner it cannot delete and retries on a later pass. Attach and Retry can serve healthy conversations while retired data awaits collection. Backup reports the finalization error even when capture also failed. Owner shutdown can interrupt recovery or backup finalization between batches. Durable tickets are finalized on resume or reopen. A waiting backup keeps priority for the next scan slot while interactive reads can use the other decoder. The [stored values and lifecycle table](archive-compatibility.md#agent-conversation-reader-publications-revision-1) identifies the owner of every new table.

### Conversation screen summaries and turns

A reader publication stages a screen summary, original turn and response facts, tool/result links and an indexed prompt directory. Its head switch makes the matching summary visible to lists. The switch starts from the staged conversations. For a child with a saved launch call ID, it looks up the live parent by conversation ID, then the Task or Agent call by parent publication and call ID. The description supplies the title unless the tool already named the child. The requested agent type fills an empty type. One root can have several physical branches. Copied and seeded prefixes remain readable; their contributions stay with their origin. Codex counters start from the predecessor at the retained cut. A child's tokens and work roll up to the root. The conversation clock is the union of the root’s and its descendants’ work intervals. The split sum adds their individual work times. The reader also exposes the root’s own time. Opening a subagent shows its own work.

An opening prompt starts a turn. A further Codex message in the same explicitly started task stays in that turn until its first end marker. Claude Code records a message sent during work as a `queued_command` attachment with `commandMode: prompt` and a human or absent origin. The reader shows the message at its send position. Delivery of the same queued text contributes no second prompt or message. Within a Claude Code, Codex or Pi turn, work can stop and resume several times. The first stretch opens at the prompt. After the agent settles, the next reply, tool call, identified tool result or usage sample opens a stretch at the latest input it answers, or at the work record itself when there is no input. An unanswered input contributes no time. At the next prompt an unfinished stretch ends at its last work record. Mid-turn messages leave the running stretch and its recorded duration intact.

Claude Code settles on an assistant reply with `stop_reason` of `end_turn`, `stop_sequence` or `refusal`, a `turn_duration` record, or an interruption. Further records of the closing message continue its stretch. A synthetic closing reply uses the last work timestamp. If work has started and every tool call has returned, a later task notification, coordinator or peer message, interrupt, meta row or scheduled fire settles the stretch at its last work record. Subsequent work can start a new stretch at the wake-up. A notification queued before the last work record leaves the stretch open. Compaction boundaries, compaction summaries and human input keep their usual timing. The clock pauses from an `AskUserQuestion`, `ExitPlanMode`, `Write`, `Edit`, `MultiEdit` or `NotebookEdit` call until its matching result. A `turn_duration` times the open or just-closed loop once. Its `durationMs` fills the unpaused pieces from their start, up to their total length. When the marker follows a wake-up before any new work, the recorded loop can extend up to the wake-up.

Codex closes a stretch on `task_complete`, `turn_complete` or `turn_aborted`. When the first stretch opens at the task’s prompt or `task_started`, its recorded interval ends at `completed_at` and begins `duration_ms` earlier. A later stretch of that task runs from its own opener to completion. A marker missing either field, or with a completion second before the opener’s second, ends the stretch at the marker’s record time. Such a marker is a copy that kept its origin’s times. When copy detection has found the copies, Insights and own totals leave them out, and the reader shows the copied turn with the time its origin recorded. Later samples can contribute tokens after the clock stops. A new task can contribute its own stretch before the next prompt. A Codex subagent has one turn containing its individual task stretches. Parent instructions supply input to the child.

Pi settles on a completed assistant reply, including a terminal `stopReason` with empty content. DeepSeek uses its native turn boundaries. Continue, Cline and Roo Code retain their prompt and reply boundaries.

The reader footer sums the pieces of its own turn. The turn has recorded time when all timed stretches are recorded, derived time when any is derived, and unknown time when none can be timed. Insights publishes each piece at its own timestamps. The first piece carries the turn count. The clock takes the union across all agents. Hour, day and week buckets, the year calendar and project insights use the same intervals. The split sum counts each subagent as a separate worker even when its work overlaps the parent or a sibling. The longest-conversations card ranks roots by their family clock in the selected range.

Each opening or mid-turn message from the person supplies one presence point. Across conversations, consecutive points at most 15 minutes apart form a cluster. Its tail runs from the last message to the end of its stretch, capped at 15 minutes. Within each conversation, a settled stretch followed by the person’s next message within 15 minutes also contributes the intervening reading time. Insights takes the union of reading intervals and clusters and clips it at range and local calendar boundaries.

In Claude Code, the entrypoint on each prompt or queued attachment identifies its sender. A row with `entrypoint: sdk-cli` is program input. Other entrypoints and rows without an entrypoint count as human input under the ordinary prompt and queue rules. In Codex, a `session_meta.payload.originator` of `codex_exec` or `Claude Code` identifies program input for that rollout. A resumed rollout uses its own header. A Cowork session with `sessionType: scheduled` supplies program input throughout its transcript. Program input contributes zero human messages and presence points. Its conversation, turns, work intervals, usage and charges still count.

The reader publishes the message count’s sender classification on each row. For a user-role message, `sender` is `person` for a counted human message, `program` for program input (a subagent's task included: the agent that sent it wrote it), and `tool` for runtime input such as injected context, meta messages and notifications. Tool results and other roles have a null sender.

The prompt directory has one entry per turn the person opened on the selected line, including media-only prompts. Its rank supplies the one-based turn number and its length supplies the header’s prompt count. A mid-turn message keeps its sender and the enclosing turn’s number. A program-opened turn has a null turn number throughout, including when the person sends a follow-up.

Cowork’s host folder choices come from `userSelectedFolders` in the archived `local_<id>.json` beside the transcript’s session directory. The join uses the saved source root and relative path. A single selection follows ordinary project grouping. For several selections the unique folder inside a known Git repository takes precedence, with the first selection as fallback. An empty selection or unavailable metadata places the conversation in loose folders. The `coworkSelectedFolders` suggestion carries the distinct session count in `evidence.sessionCount`. Project edits and saved suggestion answers continue to apply.

Opening an archive rebuilds older renderer pages from retained revisions. Each successful replacement queues its conversation for a new summary in the same transaction. A failed replacement leaves the previous pages in place, and the other conversations continue upgrading. After cancellation or interruption, the next open retries stale pages and publishes outstanding summaries. This also resolves Cowork selections from saved metadata when the live transcript and metadata files are gone.

The list seeks an indexed sort-value/ID key. Day counts use the same filtered view as the page and are reusable across pages until membership or user marks change. An integer hour with its first and last observation answers the observation part of whole-local-day filters; turn intervals cover work in progress across midnight. The reader uses the existing outline, rank/select, rendered pages and evidence decoder. Sparse screen ranks collapse adjacent Codex message mirrors and include image-only prompts and lifecycle notices. An alternate Pi leaf gets branch-specific turns and prompt ranks. [Screen contracts](desktop-command-surface.md#conversation-list-and-reader)
