# Removing the content copy from the Agent read model — design

> **Status: working design, rewritten 2026-11-24.** Codex (gpt-6.2-astra) wrote the first version on 2026-11-23 and Claude reviewed it. Sessions 1–4 followed it. For the rest, two independent reviews (a fresh Codex session and Opus) and Claude's own reading of the code found that about half of it already existed in the code or wasn't needed. Claude rewrote §0–§4, §6, §7, §10 and §11 to the smaller plan. The user agreed to the two choices it raised: the labels and the tables that stay, both in §2. What the user accepted is the [trade-off](../../agent-archive-size-tradeoff.md). Each implementation step reports where it departs from this design, and the departure is recorded here. Plan: `WORK-AH-ARCHIVE-SIZE` in `docs/plan/STATUS.md`.

## 0. Decisions that hold across steps

1. **Order.** The evidence side came first (sessions 1–3), then the fresh read-model baseline (session 4). Steps A–E follow (§7). Each step ends with something the app does that an E2E or Rust test checks.
2. **Baseline and refusal (user, 2026-11-24).** The user reversed the decision to replace R on open: 「只要真實用戶不會遇到這個狀況，我們程序上就不用做任何措施。」 PathKeep 0.5 had no conversation reader. New installations and upgrades from 0.5 create the current baseline. The only development data folder never completed onboarding and can be recreated through setup.
   - Until release, each R schema change bumps the baseline. An older baseline is refused on open. Browsing stays available while the conversation group is refused, and "Rebuild the lists" in repair rebuilds R from evidence.
   - Once v0.6.0 ships, freeze the baseline and append registered migrations for later R changes.
3. **Evidence at open.** The owner applies registered E migrations on admission and reports their committed steps on the schema update channel.
4. **No `state_key`, and marks follow a one-to-one ID change.** This work changes no conversation ID derivation. Rebuild compares source, revision and digest instead of requiring the old parsed ID. Marks whose conversation is no longer recognized stay in evidence.
   - **One-to-one copy (user, 2026-11-23: copy, never delete).** When a later reading of the same retained source gives its one conversation a different ID, rebuild copies the old ID's marks to the new ID. The marks are star, put away, trash and the person's title. It copies only when the new ID has no marks of its own. The old marks stay in evidence unchanged.
   - E records each copy, so rebuilding the same E again neither repeats it nor undoes a later edit of the new ID.
   - Many-to-one and one-to-many changes copy nothing and are recorded in BACKLOG `WORK-AH-ARCHIVE-SIZE-EDGES`.
5. **Budgets are provisional.** §8's own Codex arithmetic leaves under 5 MiB of read-model headroom and assumes 1.2 % authored text. A budget can change only with a measurement, recorded here.
6. **Shell commands are the agent's words (user, 2026-11-23).** The classifier (§6) also admits the command line of each harness's own shell tool as `agent`:
   - Claude Code `Bash` `input.command`;
   - the Codex shell and exec call command;
   - the pi bash tool call;
   - the DeepSeek shell dispatch command.

   Only the command string qualifies. The tool's other arguments, every other tool's input, and all output stay cold. A command the person ran themselves is the person's words, `user`: pi's `bashExecution.command` and the text inside Claude Code's `<bash-input>`. Their output (`bashExecution.output`, `<bash-stdout>`, `<bash-stderr>`) stays cold.

7. **MCP reading one conversation returns its full content (user, 2026-11-23).** Tool inputs and outputs are read from evidence on demand, under the existing MCP grant and visibility checks. MCP _search_ follows the index scope.
8. **Every implementation step:**
   - deletes no test without naming its successor, and its report lists each removed test with its replacement;
   - runs one cargo build at a time;
   - never reads real conversation data.

## 1. Summary

`ah_events` keeps a copy of every native record, its JSON and its flattened text, and it is two thirds of the archive. Remove it.

What replaces it is small, because most of what reads it has another path already:

- **The window.** The reader's window already replays evidence (E) for ordinary conversations. It reads pre-built pages only for a version whose single compressed frame is larger than 32 MiB (`REPLAY_LIMIT`). Those pages, the `RENDERED` family, hold full rendered rows today, tool content included.
- **Publication.** Attempts, dependencies, retirement and search dirtiness already exist: `projection/write.rs::publish_staged`, `catalog.rs::recover_reader_heads`, `ah_projection_work`, `ah_reader_dependency` and `ah_reader_route`, `ah_reader_retired`, `ah_outbox`, `ah_search_dirty`. They hold no content, and they stay.
- **Titles.** They are already indexed as their own documents.

The change:

1. **Authored-text pages.** The `RENDERED` family becomes a family that holds, per record, only the text the classifier (§6) admits. Every other display part becomes a stub. Long text is split into continuation entries, never cut. Step A builds them for giant-frame versions; step B builds them for every version.
2. **Expansion from evidence.** A stub opens by reading its rows from E, through the path the window already uses for ordinary conversations.
3. **Index v4** is built from those pages. It is v3 without the `text`, `tool` and `event_id` fields.
4. **The other readers of `ah_events`** move to the pages, to typed facts, or to E. Then the table goes.

## 2. Read model after the change

### What R may hold

- Text the classifier admits (§6): the person's prompts, the agent's replies, thinking, and shell command lines.
- Everything R holds today that isn't a copy of record content: summaries, outlines, locators, ordinals, typed facts (tool names, status, durations, tokens, edit paths and counts), membership, lines, mark mirrors, project and insight tables.
- **Labels (user, 2026-11-24).** These three short labels from tool input stay, and they are the only tool-input bytes in R:
  - a subagent's title taken from the assignment that launched it, at most 160 characters. It stays searchable as a title.
  - a subagent's launch description;
  - in a giant-frame page, the one-line argument of a call. That is the first string, or array of strings, under `file_path`, `path`, `command`, `cmd`, `pattern`, `query`, `url`, `description` or `prompt`, with whitespace folded and at most 200 characters. Two calls keep that one argument without its key and are labelled the same way: a command Codex ran keeps its script (what `command` holds elsewhere), a tool search keeps its text (what `query` holds). When none of these is present, there is no label; any other raw input is never used.

  The content-exclusion test lists these three as its only exceptions.

R must not hold tool inputs or outputs beyond those labels. It must also not hold:

- injected text: system, developer, hook, environment;
- attachments, images and signatures;
- encrypted reasoning, request logs and native JSON.

This covers pages, scratch rows and retired generations in R.

Step C removes two existing copies:

- `ah_chat_turn.facts.prompt` and `ah_chat_prompt.preview` take their text from the classifier's text for that prompt.
- `ah_chat_operation.facts` keeps edit paths and counts and drops the diff. The ordinary window computes the excerpt during evidence replay. A giant-frame page carries the counts and paths. Its excerpt arrives on a window read with `fromEvidence: true`. Export moves in step D.

### Tables that stay (user, 2026-11-24)

`ah_sessions` and the legacy metadata tables beside it stay as they are:

- `ah_event_references` and `ah_reference_outcomes`;
- `ah_attachment_counts` and `ah_attachment_generations`;
- `ah_projection_gaps` and `ah_coverage`;
- `ah_projection_work` and `ah_projection_retired`;
- `ah_outbox` and `ah_search_dirty`.

They record which files exist, which copy is current, how far each was read, and attachment counts. They hold no record content. §8 already charges them in full. Folding them into the reader's tables is recorded in BACKLOG `WORK-AH-ARCHIVE-SIZE-EDGES`; before release it would be a baseline bump, after release a migration.

### Authored-text pages

Replace the `RENDERED` family (`read_model/publication/{build,pages,window}.rs`) with an authored family. It uses the same page machinery: authenticated owner, family and rank binding, compressed content-addressed pieces, encryption and GC.

**Entries.** One entry per physical record, with rank equal to ordinal. Bump `RENDERER` and the R baseline. Old pages are refused, never read.

**Display parts.**

- Every display part that `parts::render` produces keeps its position, so part indexes match the row read from E. Find tokens and the UI use those indexes (`row-model.ts`).
- `DisplayRow::from_event` drops parts with empty text; a stub must not be dropped.
- A display part keeps its text only when that text is exactly the classifier's eligible text for the same part of the record. Otherwise it is a stub: kind, byte length, and for a call input the label above.

**The page invariant.** Every text byte in a page comes from a classifier span of class User, Agent or Thinking. `parts::render` contributes kinds, sizes and labels only. When the two walks disagree, the part becomes a stub, never stored text. A fixture test asserts that the prompts, replies and reasoning of each harness's fixtures come out with their text, so a disagreement shows up as a failure rather than as folded text.

**Storage of the text (step B).** Every version has an ordinal-ordered sparse span family. Each entry has its class, native block number, span position, text prefix and continuation range. The giant-frame display duplicates only the shown prefix and carries no index spans. Ordinary windows replay E.

**Continuations.** `Buffer::push` serializes a whole entry before cutting it into 256 KiB pieces, so one 5 MB reply in one entry would make every read of it decode 5 MB. Split a long span into continuation entries of at most 256 KiB, at a UTF-8 boundary, before serialization. Nothing is cut in the pages. The window still delivers at most 256 KiB per row, as today.

**One pass.** The classifier runs in the same scan as the page build, so a giant frame gets no extra pass. Its output must arrive in ordinal order: the queued-prompt matcher reclassifies earlier parts and has a `finish`.

**A shell command** is an eligible span inside a `CallInput` display part. In a giant-frame row the call shows its label, which for a shell call is the command on one line. The full command comes with the row on expansion. The span stays in the page for the index.

### Reading

- **Ordinary versions:** unchanged. The window replays E.
- **Giant-frame versions:** the window reads the pages. Eligible text shows. A tool call shows its name, status, duration and label. Any other stub shows its kind and size.
- **Expanding a stub** reads the full rows for the requested ordinals from E in one decoder pass and under one decoder permit. This is the evidence branch of `Window::read`: `selected_outline` → `read_window_admitted` → `DisplayRow::from_event`.
  - The UI swaps the stubbed rows for them. Expanding a group of many calls is one read.
  - At the middle or tail of a 264 MB single frame this takes about 0.35–0.57 s ([window measurements](window-at-target-size.md)). The UI shows progress at once.
- **Find hits.** Stubs keep their positions, so a find hit inside a tool output in a giant frame scrolls to the row, loads it from E and highlights the match.

### Decoding and permits

`DECODER_SLOTS = 2` (`archive/lifetime.rs`), and `enter_window` is not reentrant.

- One operation takes one permit and never asks for a second while it holds one.
- A page build inside an already admitted job uses an admitted scan. `scan_interpreted_revision` enters the scan gate itself, so it needs an admitted variant.

## 3. Publication

The publication flow is unchanged. Pages are built in the existing version build (`build.rs`) and published through the existing flow. There are two changes:

- **Step C:** the outline scan writes two version-owned page families. Record facts describe observations that cannot be recovered from the outline, including structured operations, usage, launch labels, inline image descriptors and the span range for a prompt. The second family holds cumulative Codex usage samples. Both are ordered by physical ordinal and omit records without an observation.
- Publication walks the immutable facts and outline in R. A Codex continuation takes its meter baseline from the last sample strictly inside the inherited prefix. Claude forks compare native IDs at matching physical ordinals in their origin. DeepSeek seed boundaries and Pi reply ancestry select the records charged to the conversation.
- The interpreter reduces these inputs outside the R writer. Private publication rows are inserted in bounded batches. A selected Pi leaf stages its own turns, prompt directory and extra ranks under the existing publication lifetime protection. One transaction installs the rows and the readiness marker.
- **Step B:** a version whose pages are still being built counts as index lag, like a dirty search entry today. Search reports itself incomplete for it rather than silently missing it.

The three callback boundaries (`raw_committed`, `projection_staged`, `projection_published`) and their fault injection stay.

## 4. Read-model admission and archive compatibility

R starts with one registered initializer at the current baseline. Fresh creation requires an authorized empty role. Preflight checks the ledger, reader marker and required tables before conversation workers can write. Historical ledgers 1–191 and older baselines use the existing reader refusal. A newer ledger uses the newer-schema refusal. On an established desktop archive, browsing stays available and the conversation group stays closed.

Standalone open, rejoin, staged move import and repair from a selected E/R pair require a current reader. Keep the original integrity and pair proofs for selected copies. Explicit list repair keeps its verified-evidence path and restores the person's choices from E.

## 5. Format-change safety

### Positive authority for latest-only retention

Separate **discovery kind** from **permission to expire revisions**. Broad Claude metadata directories, an unfamiliar `.json` file, and a reference discovered while parsing another file currently can all enter a metadata path. `ArtifactKind::Metadata` cannot authorize deletion.

Make the adapter identify a known state format by its owned layout and recognized format. Examples are the recognized Codex `state_<digits>.sqlite` logical snapshot and documented root prompt-history/session-index formats with their expected envelopes. A matching suffix, parse success on a single arbitrary JSON object, or placement under `tasks/` is insufficient. `thread_history_N.sqlite` retains its existing discovery exclusion. Transcript, attachment, Cowork audit and uncertain files retain their revisions. Existing verified byte-prefix sharing remains valid for append histories.

Append **E migration 73** for retention proof on revisions, for example nullable `state_format` on `ah_revisions`. Null means this revision has no expiry proof. Preserve historical data; the migration grants no new deletion permission and claims no recovery of bytes already expired. `capture/writer.rs` passes the validated proof and completeness into `commit_revision`. `archive/retention.rs` may retire an earlier manifest only when **both revisions** are positively identified snapshots of the same state format and the successor is complete and verified. Keep a revision's bytes while a reference binding names it, so an attachment still opens after a newer snapshot. An uncertain or partial capture cannot clear a prior revision's bytes. A later recognized state capture cannot retroactively dispose of an intervening uncertain revision. Use explicit column lists in move/copy/salvage SQL and preserve null on older imports.

### Record interpretation

Give each adapter the same output contract: physical locator and context, interpretation outcome, ordered part descriptors, optional native identity facts and typed accounting facts. The adapter classifies records/blocks; the common builder owns counts and pages.

| Outcome          | Persisted and visible result                                                                                                                                                                                                                      |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Understood       | Save permitted fields and parts. A recognized tool result is understood even though its content is cold and excluded from the index.                                                                                                              |
| Known ignorable  | Preserve physical/raw access; record the recognized classification. It contributes no unread count. A known blank or explicitly ignorable native event falls here.                                                                                |
| Opaque           | A valid object or block has an unrecognized required kind, format or provenance. Preserve the physical address, count the affected record once and show its unread status. Known sibling parts remain usable when their meaning is independent.   |
| Malformed        | Preserve the framed bytes and ordinal. Record the reason and count it once. Never repair/truncate the source to make it parse.                                                                                                                    |
| Resource-limited | Preserve the bytes. A framed oversized record has an ordinal and counts once. If decoding stops before the remaining records can be framed, record an unknown suffix and the last proven boundary. Do not invent a record count for unread bytes. |

`adapters/common.rs`, `read_model/framing.rs` and the adapters must preserve the distinction between authenticated bytes the native decoder cannot interpret and failures reading/authenticating E. The latter continue through existing store-damage handling. Store actual counts separately from the bounded sample of diagnostic details. A hundred omitted diagnostic examples still represent a hundred affected records.

Use `coverage.complete/reason`, `unparsedRecords`, raw outline rows, backup source notes/counts and the existing format notice. Add the unread-row label and unknown-suffix wording to `en`, `zh-CN` and `zh-TW`. On a first capture without defensible identity, count the physical source in backup diagnostics and expose its retained revision through the raw-access action. It gets no invented History ID. Keep a prior readable identity reachable with its actual revision and partial status. Preserve the established current-generation rule for a recognized DeepSeek group. Raw access is physical-source authorized even when no conversation exists.

For a whole file in an unsupported format, E74 records the first notifying desktop run on its file note. A completed or partial desktop run raises one dismissible notice per tool with newly claimed files. A CLI observation or an interrupted desktop run leaves the note available for a future notice.

### Changed conversation ID

A backup or offline interpretation can assign a new conversation ID to the same retained source. E75 records a mark copy in `ah_identity_copies(from_id,to_id)`. Marks remain keyed directly by conversation ID. A cleared row at the destination is a local decision and takes precedence.

Compare memberships at the end of the producer's batch. Every source formerly in X must now be in Y, Y must have had no sources, and Y must have exactly those sources. Each source must have the same revision bytes or a verified byte-prefix continuation. The capture producer, explicit reparse and cold rebuild use the same reconciliation. A split, a merge, a replacement or a vanished identity leaves the old marks in evidence. On a proven one-to-one change, copy the star, put away flag, trash timestamp and title only if Y has no state row and the pair has no copy receipt.

Carry the known digests to Y. In the same evidence transaction, permanently withdraw Undo for the earlier receipts naming source-less Y, then transfer each X receipt to Y with its existing eligibility. If one import had entries for both IDs, X supplies that import's eligibility for the conversation it brought. The earlier import of Y stays in history with Y counted as ineligible. A previously seen digest contributes no update. A locally captured novel continuation has the ordinary updated-root outcome and the ordinary import-eligibility rule. Historical run receipts keep the ID recorded at the time. The pending mark queue makes the new row visible in R. Project choices refer to projects and folders, and Insights preferences belong to the archive.

Rebuild verifies retained evidence, uses the recorded source and published revision as its input, then installs the membership of the resulting interpretation. A revision yielding no conversation keeps its raw bytes. Owner repair transfers the reconciled evidence facts out of the private parser workspace before installing the pair. Salvage recovers readable canonical marks and limits mirror fallback to recovered identities or proven predecessors. An incomplete original membership inventory cannot authorize a copy. Start Fresh salvage recovers marks and mark-copy records. The displaced archive retains its old import receipts, so the fresh archive offers no Undo actions for those imports.

Undo saves an independent safety copy and moves the eligible conversations to Trash with their marks and copy records. The reconciliation transaction reads and updates `ah_identity_changes` alongside memberships, digests and import eligibility in E. Scratch writes require a separate writer, so these staging rows stay in E. The transaction clears them on completion, and the next batch discards interrupted work.

## 6. Search

### Classify authored parts once

The classifier runs before persisted text, Tantivy documents, semantic passages or MCP chunks are constructed. It takes harness, supported native format, producing record, source/turn context and native block position. Return `user`, `agent`, `thinking`, `cold`, or `unread`, plus the **native block number** it came from (`AuthoredPart.number`). A mixed block can give several spans with the same number; their order tells them apart. Removing an ineligible part must not renumber the remaining parts. Never use the legacy flattened `event.text`, recursive object-value extraction, or “everything else is agent text.”

| Harness          | Eligible native fields                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | Exclusions and provenance                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Claude Code      | A genuine `type:"user"` prompt in `message.content`, as a string or `type:"text"` block's `text`. An actual `type:"assistant"` message's `text` blocks and `type:"thinking"` blocks' `thinking`. Check `message.role` when present.                                                                                                                                                                                                                                                                                                                                                                                                                    | Exclude `isMeta`, synthetic interruption/compaction messages, recognized hook/system/command envelopes and injected reminder spans, `tool_use.input`, `tool_result.content`, `toolUseResult`, attachments, images, `signature`, redacted thinking and request logs. A subagent launch assignment is not a human prompt. In mixed content classify each block independently.                                                                                                                                                                                |
| Codex            | `event_msg.user_message.payload.message` in the native sense of outer `type:"event_msg"`, inner `payload.type:"user_message"`; `payload.item.content[].text` on completed `UserMessage`; genuine human `response_item` message content with `role:"user"` and `input_text`. For replies, assistant `response_item` message `output_text`, `event_msg.agent_message` message text, and completed `AgentMessage` text blocks, including native `Text`. For thinking, plaintext `reasoning.summary[].text`, recognized `reasoning_text` content, `agent_reasoning`/`agent_reasoning_raw_content` text and completed `Reasoning` summary/plaintext fields. | Give native user-input events authority for distinguishing a user prompt from model-input context. Recognize structured environment/instruction/permission/hook envelopes in user-role response items. Exclude `developer`/`system`, injected context, seed/compaction payloads, `encrypted_content`, tool names/arguments/input/output, execution/MCP results and attached media. Prefer a proven corresponding native message over its UI mirror and retain the existing source/branch routing. A shared term in two genuine prompts is two occurrences. |
| pi               | In supported `type:"message"` entries, `message.role:"user"` with string or text-block content, and `message.role:"assistant"` with `text.text` or `thinking.thinking` blocks under `message.content`. Use the versioned Pi header/context and native branch identity.                                                                                                                                                                                                                                                                                                                                                                                 | Exclude `toolCall.arguments`, `toolResult`, `bashExecution.command/output`, custom/hook messages, context edits and compaction summaries, image data, tool/text/thinking signatures and extension metadata.                                                                                                                                                                                                                                                                                                                                                |
| DeepSeek harness | For supported layouts, `type:"user/message"`, `data.role:"user"` and `data.source.kind:"user"` admit `data.content[]` text blocks. `type:"assistant/message"`, `data.message.role:"assistant"` and recognized model provenance admit `data.message.content[]` blocks of type `text` or `reasoning`, field `text`.                                                                                                                                                                                                                                                                                                                                      | Exclude `system/message`, `developer/message`, nonhuman user-role input, tool call/dispatch/result, old user-wrapped tool results, `data.stream`, attempts, request headers, media and opaque provider fields. A future unsupported format stays unread until its adapter understands it.                                                                                                                                                                                                                                                                  |

Keep supported legacy spellings in the adapter, with literal native fixtures for each. In particular, a response-item-only Codex fixture and a rollout with both a UI user event and injected model input must both pass. Use structural producer/container evidence where available. A text match on words such as “instructions” is not evidence of injection. When a format supplies no way to establish authorship for an ambiguous field, keep that field cold, count the interpretation limitation and retain the exact bytes for a later adapter.

### Index v4

- **Fields.** v3 without `text`, the `tool` role field and `event_id`. Keep `projection_id`, `session_id`, `harness`, `project`, `ordinal`, `title`, `card_id`, and the `user`, `agent` and `thinking` fields. Bump `search/schema.rs::VERSION` to 4 so an existing v3 index is rebuilt.
- **Documents.** One per record with eligible text, built from the authored pages. They are never built from `ah_events.text` or from a recursive walk of native JSON. Title documents are unchanged.
- **Hits.** The index resolves a hit through `projection_id` and `ordinal`. The step B CLI wire names the physical source and ordinal. Ask adds the matched record-local chunk to this physical address.
- **Records.** Hit checks (terms, phrases, regex, occurrence counts and snippets) read the pages instead of `ah_events`. Records search loses its "tool output" choice.
- **CLI.** Each query word must match at least one of the three role fields in a record. The result identifies the physical source and ordinal. Records and CLI excerpts read the sparse spans. Reader find reports display-part positions from E. Ask resolves the matched chunk from that same source projection.

### Find in one conversation

- **Decision (2026-11-24).** Find first walks the sparse authored spans in R, then scans the same conversation and its descendants in E. The first pass also searches subagent titles. Both passes use one decoder permit, the same publication, mirror mask and Pi walk.
- **Coordinates.** The version build binds a span to its native block’s display part and UTF-8 offset when it can locate the text unambiguously. The part kind, native user role and complete part length let find check its display role and snippet. The first pass uses the same CommonMark renderer as the evidence scan for whole agent text parts.
- **Soundness.** A first-pass result must have exactly the address, byte range, snippet, highlight and fold of its evidence counterpart. Mixed parts can supply lexical hits when the whole snippet is available. A regex that needs the surrounding part, a conjunction that needs cold text, or a span with unproved coordinates waits for E.
- **Delivery.** Progress is immediate. A progress frame with `pass: 1` ends the authored pass. The scan then emits every occurrence, including repeats. Sort numeric `position` keys lexicographically and deduplicate equal keys. The scan supplies exact final totals.
- **Measurement.** On the four-core Linux gate, the original evidence scan gave progress within 5 µs and reached a start, middle and end word in 83 ms, 1.7–1.9 s and 3.4–3.5 s respectively for 264 MB decoded (about 75 MB/s). The ignored release test measures the first authored match and the end of that pass, then the first evidence match and the end of the scan for words at three positions on both transports.

### Semantic, Ask and MCP (step D)

Semantic indexing and Ask use the eligible authored spans in native order. Split each span into chunks of up to 1,024 Unicode scalars. A vector address contains the physical projection, ordinal and record-local chunk. The existing provider/index signature distinguishes this representation from the old one and requests a fresh build.

Ask carries the chunk containing the first matching term through retrieval, the citation URL and the saved citation target. The journal uses a run-local negative key for each distinct conversation citation URL. MCP search returns these authored passages under the MCP grant. Reading an individual conversation or continuing a displayed record uses the pinned evidence and includes tool input and output.

### Versions and crashes

Keep today's generation metadata, search-switch lock and replay. The lexical schema version and the classifier version are part of a lexical generation's identity. A mismatch rebuilds the index rather than serving it.

## 7. Steps

### Done

- **Session 1, retention authority (E73).** Only a positively identified state snapshot can retire an earlier revision, and only while no attachment binding names it.
- **Sessions 2–2e, interpretation.** Five outcomes, unread records counted and shown, and the authored-part classifier for four harnesses. Also a format-catalogue fixture and the unsupported-format notice.
- **Session 3, state identity (E75).** Rebuild compares source, revision and digest, and the one-to-one mark copy.
- **Session 4, fresh R.** Baseline 1000 and older baselines refused, with browsing still available.

### Steps A–E

Backend work goes to Codex, one step per session. Claude does the reader, Records and any other screen work.

**A. Giant frames: authored pages and expansion from evidence**

- **Backend:**
  - The authored family replaces `RENDERED` for giant-frame versions (§2): stubs keep their positions, calls get their labels, long text goes into continuation entries.
  - The classifier runs in the same scan, through an admitted path. Bump `RENDERER` and the baseline.
  - A command, with its typed client, returns full rows from E for a batch of ordinals of one version under one permit.
- **Frontend:** stubbed rows, expansion, and a find jump that loads the row and then highlights, with copy in three locales.
- **Size report:** the size test starts reporting R without `ah_events`, per role.
- **Acceptance:**
  - E2E: back up a synthetic Codex rollout whose single frame is over 32 MiB and open its tail. Replies and a call's label show. Expanding the call shows its output. ⌘F for a word inside a tool output jumps, loads and highlights.
  - Rust: decode every page of that version and find no tool or injected sentinel. The fixture's prompts, replies and reasoning come out with their text.
  - Report the time to open the tail window from the pages.

**B. Every version, index v4, find**

- **Change:**
  - Renderer 6 builds the outline and sparse spans in one scan. Complete capture passes the maximum frame extent measured by its parser. During a repair or low-level build without that measurement, compressed records can have private display pages until the final extent is known. An ordinary version discards those pages and their unreferenced pieces before publication.
  - Index v4 and Records hit checks read those spans. A deferred or building publication counts toward lag. When a published source still awaits pages, the sync serves the available spans and leaves its prior complete watermark in place. The existing outbox then replays that source after repair.
  - Find reads authored spans first and completes the search with an evidence scan. CLI search returns source and ordinal.
  - Records loses its "tool output" choice (Claude does the screen).
  - Report the find measurements (§6).
- **Acceptance:**
  - The red search-scope test turns green, and `agent-chats-4-search` and `agent-chats-5-find` pass.
  - The target measurement is `cargo test --manifest-path src-tauri/Cargo.toml -p agent-history --release --test size_budget find_latency_at_target_size -- --ignored --nocapture`. It reports both passes for said-text and tool-only queries near the start, middle and end of single-frame and multi-frame conversations. In the B2 release run on the development Mac, all six said-text queries completed their first pass in 25.7–35.1 ms. The four-core B2 measurement is pending.

**C. Facts and copies**

- **Change:**
  - Decoding moves outside the R writer.
  - Typed facts replace what readers take from `ah_events` payloads, such as Codex usage checkpoints at an inherited cut and subagent launch details.
  - Desktop and CLI use the same published first-prompt fallback. Prompt previews take up to two lines and 240 characters of classified User text. Across all four tools, a user message opens a turn when the classifier finds the person’s text or identifies a message containing only their images, audio or files. A media-only prompt has an empty preview. Claude Code’s `<bash-input>` contributes the command as the person’s text. Slash-command envelopes, command output, task notifications and injected context do not open turns.
  - Window diff excerpts and inline attachment bytes come from the selected evidence revision. The retained attachment reference and outcome tables continue to supply external bindings.
  - The content-exclusion test lists the three label exceptions.
- **Acceptance:**
  - `chat_screens`, `project_screens`, `insights_screen`, and the agent-chats and agent-insights E2Es pass.
  - Decoded facts hold no tool body.

**D. Remaining readers**

- **Change:**
  - Physical event pages seek authenticated outline locators and replay their native objects from E. Normalized exports stream each selected segment through its exclusive cut. Markdown and HTML use evidence rows, including the full parts of clipped rows. Originals stream the retained files.
  - Generation gaps check the previous published outline for an object. Verification keeps separate database, retained-byte, coverage and search checks. Folder observations use the structured project paths in `ah_sessions`.
  - Salvage compares the ordered source, revision digest and exclusive cut in the original and recovered publications. A replacement source must be a member with the same digest in the old conversation. An unreadable original line leaves the count unknown. A changed recovered digest or cut cannot prove a whole conversation.
  - Semantic, Ask and MCP search use the spans described in §6. MCP conversation reads use E. Baseline 1005 removes the remaining writer and its cleanup.
- **Acceptance:**
  - `cli_e2e`, `query_export`, `line_export`, `export_stream`, `verification` and `conversation_embeddings` pass.
  - `read_parity` passes; its document adapters keep a path to E.
  - The agent-ai and repair E2Es pass.
  - A granted MCP read of one conversation includes tool output.

**E. Removal**

Baseline 1005 omits the event table, its indexes and its writer. Capture inventories the approved files, keeps pending source and native names in memory, and publishes settled conversation heads after each file. Claude Code supplies its name from the owned layout. A new header-identified JSONL source supplies up to 64 KiB of its first record for planning. A header that cannot be identified leaves the tool’s membership open until that file is processed. Previously saved sources use their published identities. Only capture of the verified revision establishes membership. An unresolved member keeps its durable R ticket. At run completion or cancellation the finalizer settles the remaining tickets using the normal orphan rules. Reopen recovers committed tickets without the capture inventory.

The first-backup preview uses the measured role growth in §8. Reader, search, export, semantic and repair consumers use retained evidence and derived facts as described above.

- **Acceptance:**
  - The size budget and content-exclusion tests turn green in both archive modes.
  - `spaces-agent-preview`, `onboarding-agent` and `agent-sources-1-size` pass, and the full Linux E2E suite passes.

**Deletion condition.** Stop writing `ah_events` only when R passes all of these without the table:

- a backup from the natural entry point, and a second backup;
- reparse, the reader, the list, find and export;
- global search, semantic search and MCP;
- verify, repair, move, and a rebuild from evidence alone.

Keep the fault injection at `raw_committed`, `projection_staged` and `projection_published`, and keep `bun run check` as each step's gate.

## 8. Expected sizes

Use closed-role growth after subtracting the initialized baseline. The denominator for Codex is **150.4 MiB on disk**; its decoded size is **311.1 MiB**. The following is a planning calculation, not a measured result. It deliberately charges the existing non-event remainder in full, although some old derived pages and excerpts will disappear.

| Role                            |                                                                                                                                                      Claude-shaped, 667.5 MiB native |                                                                                                                                                                                               Codex-shaped, 150.4 MiB native |
| ------------------------------- | -----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------: | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------: |
| Evidence, measured sample basis |                                                                                                                         **176.2 MiB**, `0.264×`; ceiling `667.5 × 0.35 = 233.63 MiB` | **96.3 MiB**, `0.640×` for the measured sample. Unique native frames can cost about their native size. Allowing 5% file overhead gives **157.92 MiB** for a unique-frame planning case. Ceiling `150.4 × 1.15 = 172.96 MiB`. |
| R                               | Charge 124.8 MiB remainder + `667.5 × 0.012 = 8.01 MiB` authored text before compression + 8 MiB new directories/facts allowance = **140.81 MiB**, `0.211×`. Ceiling **160.20 MiB**. |                                            Charge 42.6 MiB remainder + `311.1 × 0.012 = 3.73 MiB` authored text before compression + 6 MiB new directories/facts allowance = **52.33 MiB**, `0.348×`. Ceiling **57.15 MiB**. |
| Lexical search                  |                                        At one byte of postings per authored input byte plus 2 MiB for document and segment overhead: **10.01 MiB**, `0.015×`. Ceiling **26.70 MiB**. |                                                                                                                                               With the same planning factors: **5.73 MiB**, `0.038×`. Ceiling **12.03 MiB**. |
| Total                           |                                                                                                            **327.02 MiB**, about **0.49×**. Sum of ceilings **420.53 MiB**, `0.63×`. |                                                       **154.36 MiB**, about **1.03×**, on the measured evidence basis. With unique-frame evidence, **215.98 MiB**, about **1.44×**. Sum of ceilings **242.14 MiB**, `1.61×`. |

The Codex R allowance has less than 5 MiB headroom in this calculation. Measure **bytes per eligible record** as well as bytes per text byte. Repeating long source IDs in every small part, leaving old owners pinned, or writing one text page for each empty/cold record can exhaust that headroom even with correct compression.

The committed generator must measure emitted category bytes and produce independent expected hit locations, occurrence totals and raw digests. Include 1–2% conversation text, distinct tool and injected sentinels, realistic repeated tool outputs/request echoes, seeded high-entropy images and signatures, subagents, single- and multiframe native zstd, and appends crossing slice/page boundaries. Verify the original backup, unchanged run, append, closed reopen and cold rebuild. Fail each role separately. Inspect decoded R pages and typed fact fields, and probe real Tantivy term dictionaries/postings for prohibited sentinel tokens. Looking for a plaintext substring in an encrypted file cannot establish exclusion. Measure optional vectors separately with their grant enabled.

Calibrate ordinary and native-zstd files separately in each protection mode. Measure the charged growth of the first backup on a fresh, initialized archive. Pool the training runs and calculate each coefficient as `ceil(1000 × total role growth / total on-disk source bytes)`. Compare the predicted and measured roles on a held-out seed, then rerun the release measurement on the Linux gate. The discovery-only preview applies the four arrays with wide-integer arithmetic and reports the versioned method in `estimateBasis`. The estimate excludes transient index-build and migration space.

Keeping the legacy metadata tables (§2) doesn't change this calculation, because it already charges them.

### Step E measurements

The 124.8 MiB Claude read-model remainder was measured in a file with almost no free pages. The role ceiling therefore applies to **live growth**. For E and R, subtract the initialized live bytes from `(page_count − freelist_count) × page_size` after a checkpointed close. For search, every byte in the directory is live. The denominator is the native input on disk. **Charged growth** includes the files and their companions and subtracts the initialized footprint.

After each backup the file must fit within its live bytes plus the largest number of bytes released in any one backup so far. The tests observe changes in the writer’s freelist and discard samples from rolled-back transactions. Summing observed increases gives a lower bound on releases. This checks allocation separately from the content budget. Subsequent appends reuse pages under the normal storage settings.

The real samples (2026-11-23 copies of PathKeep project chats; totals only), backed up once into a fresh unencrypted archive with a release CLI that publishes as described in step E:

| Sample                 |           Native |          Evidence |                 R | R free pages |  Search | Total | Backup |
| ---------------------- | ---------------: | ----------------: | ----------------: | -----------: | ------: | ----: | -----: |
| Claude Code, 977 files |         699.9 MB | 184.7 MB (0.264×) | 133.3 MB (0.190×) | 274 (1.1 MB) | 10.0 MB | 0.47× |   70 s |
| Codex, 40 rollouts     | 157.7 MB on disk |  97.1 MB (0.615×) |  41.0 MB (0.260×) |            0 |  1.6 MB | 0.89× |   15 s |

Before step E the same samples came to 2.18× and 4.59×. With step E's first version, which published a conversation again whenever a later file in the same run changed its membership (a Claude subagent found before its parent), the Claude backup took 100 s and left 236.8 MB R, 42% of it free pages. Publishing each conversation once per run removed them. Holding every head until the whole root was captured took 55 s but left the list empty for the whole first backup, so step E publishes each conversation as soon as its membership is settled instead.

An append republishes the conversation it changes, so the next backup reuses about one large conversation's R pages. The sample's largest parent is 51.7 MB native; at 0.19× that is about 10 MB, estimated from file sizes, not measured.

The synthetic Linux release runs (the four-core gate machine) use seed `0x5eed0a4c41ce2026` and three backups. Claude Code has 24,222,039 native bytes and 5,656 physical records. Codex has 12,672,201 native bytes and 6,859 records. Pi and DeepSeek have 1,379,845 native bytes and 2,199 records combined.

| Cohort          | Mode        | Role       | Charged growth | Live growth | Free bytes | Live/native |
| --------------- | ----------- | ---------- | -------------: | ----------: | ---------: | ----------: |
| Claude Code     | unencrypted | evidence   |      6,307,840 |   5,840,896 |    466,944 |     0.2411× |
| Claude Code     | unencrypted | read model |      7,446,528 |   5,632,000 |  1,814,528 |     0.2325× |
| Claude Code     | unencrypted | search     |        346,309 |     346,309 |          0 |     0.0143× |
| Codex           | unencrypted | evidence   |     12,705,792 |  12,705,792 |          0 |     1.0027× |
| Codex           | unencrypted | read model |      3,133,440 |   3,129,344 |      4,096 |     0.2469× |
| Codex           | unencrypted | search     |        157,481 |     157,481 |          0 |     0.0124× |
| pi and DeepSeek | unencrypted | evidence   |        655,360 |     638,976 |     16,384 |     0.4631× |
| pi and DeepSeek | unencrypted | read model |      1,785,856 |   1,716,224 |     69,632 |     1.2438× |
| pi and DeepSeek | unencrypted | search     |        299,889 |     299,889 |          0 |     0.2173× |
| Claude Code     | encrypted   | evidence   |      6,352,896 |   5,885,952 |    466,944 |     0.2430× |
| Claude Code     | encrypted   | read model |      7,487,488 |   5,701,632 |  1,785,856 |     0.2354× |
| Claude Code     | encrypted   | search     |        347,171 |     347,171 |          0 |     0.0143× |
| Codex           | encrypted   | evidence   |     12,787,712 |  12,787,712 |          0 |     1.0091× |
| Codex           | encrypted   | read model |      3,166,208 |   3,162,112 |      4,096 |     0.2495× |
| Codex           | encrypted   | search     |        157,765 |     157,765 |          0 |     0.0124× |
| pi and DeepSeek | encrypted   | evidence   |        655,360 |     638,976 |     16,384 |     0.4631× |
| pi and DeepSeek | encrypted   | read model |      1,794,048 |   1,703,936 |     90,112 |     1.2349× |
| pi and DeepSeek | encrypted   | search     |        300,576 |     300,576 |          0 |     0.2178× |

The preview measures charged growth from the first backup to a fresh initialized archive. Its coefficients and independent held-out results are in [preview-growth.md](preview-growth.md).

## 9. Record-only edge cases

Recorded in BACKLOG `WORK-AH-ARCHIVE-SIZE-EDGES`:

- a budget for a whole window response;
- MCP paging through a giant single frame;
- reading a part beyond 256 KiB, which is today's limit for every conversation;
- folding the legacy metadata tables into the reader's tables.

## 10. Not verified

These still need the named acceptance runs:

- the window latency from authored pages at target size;
- the find scan time;
- peak disk and RSS;
- role growth on the Linux gate for this publication schedule.

The Codex compressor writes one zstd frame per rollout, and all 36 checked rollouts were single-frame. The measured window timings establish the replay cost. They don't establish the latency of the new pages.

## 11. Assumptions

- The size calculation assumes 1.2 % authored text in the synthetic Codex cohort. The measured 0.4 % is assistant replies alone.
- In practice, giant frames are compressed Codex rollouts. The other harnesses write plain JSONL.
- The single-source, one-to-one changed-ID case is the required mark-preservation case. Other cases stay recorded.
