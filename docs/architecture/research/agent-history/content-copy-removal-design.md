# Removing the content copies from the Agent read model — design

> **Status: working design (2026-11-23).** Codex (gpt-6.2-astra) wrote §1–§11 from a read of the code and docs. Claude reviewed them and wrote §0, which overrides them where they differ. What the user accepted is the [trade-off](../../agent-archive-size-tradeoff.md). These tables are the implementer's starting point, not a binding decision. Each implementation session reports where it departs from this design, and the departure is recorded in §0. Plan: `WORK-AH-ARCHIVE-SIZE` in `docs/plan/STATUS.md`.

## 0. Review decisions

1. **Session order.** §7 built the new path on disposable fixtures through session 9 and switched the product over in session 10, so the E2E suite would prove nothing until the end. The order is:
   1. **Evidence side.** Retention authority (§7 session 1). Then the adapter output contract: the five outcomes and the authored-part classifier are defined once, together, taking the contract parts of §7 sessions 2 and 6. Then the rebuild change in item 3 below.
   2. **Fresh read model on.** The fresh R baseline (version 1000) and its replacement on open are switched on in the same session.
      - During the transition the baseline still contains the legacy projection tables, and the legacy writer keeps writing them.
      - Every later session that changes R's schema bumps the baseline (1001, 1002, …). The probe rebuilds any older baseline from evidence.
      - Every session therefore runs through the product's normal entry points and the full gate.
   3. **Consumers.** §7 sessions 5 to 9b, in that order. Each ticks its rows in `read-model-removal.md`.
   4. **Removal.** The last R session removes the legacy tables, the writer and the dual write, with a final baseline bump.
   5. **Size.** The size budget and the new estimate (§7 session 11).

   Rebuilding R instead of migrating it holds only before release. Once v0.6.0 ships, the baseline freezes and R changes append registered migrations again.
2. **§4 shrinks.** Opening the archive replaces an old R before anything else runs. So snapshot, encryption switch, rewrap, pause, off and wipe only ever see a current R and need no handling for a legacy one. The probe is needed only for read models that come from outside: a move file being imported, a safety copy used for repair, and a detached rollback pair being rejoined.
3. **No `state_key` (§5 "Changed conversation ID", E74 dropped).** This work does not change how any conversation ID is derived. Rebuild compares source, revision and digest instead of requiring the old parsed ID. Marks whose conversation is no longer recognized stay in evidence. Re-binding marks when a later parser changes an ID is recorded in BACKLOG `WORK-AH-ARCHIVE-SIZE-EDGES` and not built.
4. **Find.** Today find reads `ah_events` rows (`search_record_page`).
   - Matches in the conversation text are delivered from the hot pages without waiting for anything else.
   - Matches inside folded tool parts come from evidence and stream after them.
   - The total is final when both passes end.
   - Before §7 session 9a, measure on 4 cores / 8 GiB how long a single-frame Codex rollout takes to the first match and to the end of the scan. These rollouts are single-frame: every one of 36 checked was a single zstd frame.
5. **Search address.** Store the smallest value that resolves. The version key and the ordinal already resolve through the version dictionary. Keep the stored binary `address` field only if a measurement shows it is needed.
6. **Budgets are provisional.** §8's own Codex arithmetic leaves under 5 MiB of read-model headroom and assumes 1.2 % authored text. A budget can change only with a measurement, recorded here.
7. **Shell commands are the agent's words (user, 2026-11-23).** The classifier in §6 also admits the command line of each harness's own shell tool as `agent`. Examples are Claude Code `Bash` `input.command`, the Codex shell and exec call command, the pi bash tool call and `bashExecution.command`, and the DeepSeek shell dispatch command. Only the command string qualifies. The tool's other arguments, every other tool's input, and all output stay cold. The command text therefore lives in the hot pages like other eligible text.
8. **MCP reading one conversation returns its full content (user, 2026-11-23).** §6 "Semantic, Ask and MCP" limited MCP's long-row reads to eligible parts. That limit is dropped for reading a single conversation:
   - tool inputs and outputs are read from evidence on demand, as find reads them, under the existing MCP grant and visibility checks;
   - MCP *search* follows the index scope.
9. **Every implementation session:**
   - deletes no test without naming its successor, and its report lists each removed test with its replacement;
   - runs one cargo build at a time;
   - never reads real conversation data.

## 1. Summary

Evidence (`E`) owns retained native bytes and user state. The read model (`R`) can be built with the tool folders absent and the search directory empty.

Publish one immutable interpretation per physical source. A conversation publication selects versions of those sources, clips inherited lines, and publishes their summary, outline and turn facts together.

Use one hot read path for every harness. Store approved conversation text once in compressed pages. A folded tool call, image, injected message or raw record carries an evidence address for expansion.

Index human prompts, assistant replies and plaintext thinking. Match effective titles separately. Find in one conversation walks its evidence and can still find folded tool content.

Build a compact R beside the legacy R and switch after verification. A fresh-schema baseline above the legacy version range makes earlier development readers refuse the new database.

## 2. Read model after the change

### Storage boundary

The unit of evidence is a **physical source revision**. The unit of interpretation is a **source version**. The unit a reader pins is a **conversation publication**. One conversation can use several source versions. One version can contribute an inherited prefix to several publications. Its text pages belong to the source version and are shared across those uses.

R may contain these bytes:

- Human prompt text, assistant reply text and plaintext assistant thinking admitted by the classifier in section 6. Keep the native display string, including Markdown. Derive searchable CommonMark text and match coordinates with the existing renderer. Store no second normalized body.
- Physical locators, frame starts, ordinals, part numbers, byte lengths, native identifiers, roles, timestamps, version information, coverage codes, rank directories and branch relations.
- Typed product facts: effective-title inputs, project paths and labels, model and tool names, call/result links, status, durations, token/cost measurements, edit paths and counts, attachment names and types, and user-state mirrors. These have explicit schemas. A new native field cannot enter a `detail` or `facts` object merely because it is serializable.

R must exclude tool arguments and results, patch excerpts, injected instructions, system or hook bodies, parent-to-subagent assignments, request logs, native JSON, arbitrary native metadata objects, image/base64 data, signatures, encrypted reasoning and attachment bytes. This applies to private builds, compressed pages, scratch rows **in R**, search snippets, and retired generations. Serializing an old `NativeEvent` or `DisplayRow` and removing selected fields is too permissive. Construct the persisted types from permitted fields.

Two existing copies need explicit treatment. `ah_chat_turn.facts.prompt` and `ah_chat_prompt.preview` become references to the same hot prompt. `ah_chat_operation.facts` keeps edit addresses and counts; expansion and export reconstruct the diff from evidence. A genuine native session title and a user's rename are summary fields. Where the existing title is drawn from a launch argument or child assignment, keep its qualified field locator and the existing title precedence. Resolve that title when requested, including by the separate title matcher. A generic launch description must not become a route for copying tool arguments into R.

### Conversation pages

Replace the selective `RENDERED` family with a conversation-text family for **all** published sources. An outline entry describes the ordered display parts. Each part has a stable native part number, kind, and either a hot text range or a cold evidence selector. A cold selector identifies a field/block within the framed native object; it does not contain the field value. Cold-only records require no text page. Tool groups, notice rows and attachment placeholders can therefore render immediately.

Reuse `read_model/publication/pages.rs`: authenticated owner/family/rank bindings, compressed content-addressed pieces, existing encryption, admission and GC. Pack UTF-8 text into independently readable pages with a **256 KiB logical target**. Split a giant part at a UTF-8 boundary before serialization. Store its start and length in the source text stream; page-directory lookup maps a byte offset to the containing page. The reader fetches the visible preview and follows its continuation on request. Outline and rank families retain their smaller metadata pages. Neither a long reply nor an empty span of millions of cold records should require decoding the preceding text pages.

Codex's cold-rollout compressor opens one zstd encoder, copies the whole JSONL file through it and finishes it once. Files produced this way have **one frame per rollout**. A `.jsonl.zst` suffix alone does not establish frame count for a particular captured file. Keep detecting actual frame boundaries for evidence reads. On the measured 264 MB single-frame input, a cold 200-record evidence window took **349.79 ms p95 in the middle and 570.84 ms at the tail**. An ordinary conversation window must therefore avoid native-frame replay, even when all tool calls are folded. Exact raw expansion can pay that cost on demand, with progress and cancellation. [Codex rollout compression](https://github.com/openai/codex/blob/main/codex-rs/rollout/src/compression.rs) · [Window measurements](window-at-target-size.md)

### Schema

In the catalogue below, parentheses after **PK** give key order. Other tuples are secondary indexes in seek order. All table names carry their displayed `ah_` prefix. IDs keep their existing wire representation unless section 6 specifies an address. Counts and ordinals are checked nonnegative integers. Optional times, usage, costs, completion bounds and parent links retain their nullable meaning.

**Source publication and work**

| Table | Columns, keys and indexes | Writer → reader |
|---|---|---|
| `ah_reader_version` | Keep `token` PK, `attempt`, `source`, `revision`, `digest`, `byte_len`, `codec`, `renderer`, `records`, `state`, `record_limit`, `decoded_limit`, `max_frame`, `format_version`, `header_ordinal`, `rank_pages`, `lookup_pages`, `postings`, `visible_total`, `repair_generation`, `leaf_count`, `directory_pages`, `duplicate_ids`, `nonempty_blocks`, `ambiguous_edges`, `pieces`, `stamp`. Add `parser`, `rules`, `objects`, `authored_bytes`, `text_pages`, `descriptor`. Remove `selective`. Preserve indexes on `(attempt,state)`, `(state,attempt)`, `(source,state,revision)`. Add `(source,digest,rules)` for address resolution. | Interpreter writes the private version, page builder seals it. Head switch, reader, search, verification and GC read it. `token` names a particular build; deterministic addresses never embed that token. |
| `ah_source_attempt` | `source` PK, `attempt` UNIQUE, `version` UNIQUE, `revision`, `expected_head` nullable. The version row holds parser, limits and state. | Capture/reparse reserves one active attempt per source. Every staged batch and final switch checks ownership. |
| `ah_source_head` | `source` PK, `version`, `conversation` nullable, `state_key` nullable, `harness`, `root`, `path`, `native_id`, `rollout_id`, `base_native_id`, `generation_group`, `generation`, `updated_at`, `source_time`, `folder`, `copy_of`, `elected`, `current_only`. Index `(conversation,source)`, `(conversation,copy_of,generation DESC,updated_at DESC,source_time DESC,source DESC)`, `(harness,root,generation_group,generation DESC)`, `(harness,rollout_id,root)`, `(harness,base_native_id)`, `(harness,native_id,root,path)`, `(harness,root,folder)`, `(copy_of)` and `(version)`. | Source switch writes current selectors and election. Membership, dependency resolution, source receipts, project observations and recovery read them. Only indexed selectors are repeated from the immutable descriptor. |
| `ah_source_coverage` | `subject` PK, `subject_kind` (root/source), `observed_revision` nullable, `read_version` nullable, `raw_current`, `complete`, `affects_conversations`, `unread_records`, `unknown_suffix`, `reason`. Index `(affects_conversations,complete,subject)`. | Capture invalidates coverage ahead of raw publication. Interpretation/retirement updates it. Backup diagnostics, reader and verification can find failures with no History member. |
| `ah_source_occurrence` | `version,ordinal,reference_key` PK, `occurrences`, `display_kind`, `display_name`, `part`, `reason`. Index `(version,reference_key,ordinal)`. Keep every distinct occurrence count even when the resolver visits a target only once. | Adapter emits occurrences. Resolver reads E bindings/outcomes; private version finalization freezes the observed result. Attachment display and open authorization read it. |
| `ah_source_prefix` | `version,ordinal` PK, `unread_through`, `not_kept_through`. Sparse cumulative rows at positions where either count changes. An unpositioned gap or unknown suffix is separately recorded on the version descriptor with its first known boundary, if any. | Version builder writes in ordinal order. Line construction seeks the last ordinal strictly below an exclusive cut. |
| `ah_lineage_validation` | Keep `revision_id,end_ordinal,byte_len` PK, `valid`, `prefix_digest`, `own_ordinal`. | Existing boundary verifier reads retained bytes and writes the proof. Line resolver uses the proof and indexed source candidates. |
| `ah_source_change` | `seq INTEGER PRIMARY KEY AUTOINCREMENT`, `conversation`, `publication` nullable. Index `(conversation,seq)`. Null publication is a searchable-conversation tombstone. | Conversation head switch emits changes. Search drains a fixed sequence interval. This is the durable searchable change feed; source dirtiness before the conversation switch belongs to `ah_reader_dirty`. |
| `ah_meta` | `key` PK, `value`. Explicit keys for R instance, next source attempt, search target/serving watermark, search epoch/root count, initial search pending and project epoch. | The respective owner updates its keys in the same transaction as its state. No per-event identity counter. |

The version `descriptor` is a typed structure holding physical provenance, native identity/origin mark, installed harness version, native format version, native title or title selector, project, model, start/end, native parent/fork/base declarations, first-record digest, generation, object and coverage totals. It also identifies the source-fact and text-page extents. The distinction between installed harness version and native format version matters for resume and DeepSeek interpretation.

Use a further **source-facts page family**, through the same page table, for ordered typed inputs needed across conversation publications. It carries prompt/response boundaries, ownership and mirror evidence, sparse cumulative usage samples, time intervals, seed boundaries, launch/call facts, attachment descriptors and edit counts. Record the physical ordinal and address of any value needed only on expansion. This supplies alternate Pi leaf facts and inherited Codex counter baselines without rebuilding a table of native events. Put sparse checkpoint ordinals in the page directory so a predecessor seek does not walk backwards through a rollout.

**Physical pages and conversation publication**

| Table | Columns, keys and indexes | Writer → reader |
|---|---|---|
| `ah_reader_page` | PK `(owner,family,first_rank,part)`, `nbytes,hash,binding`; index `(hash)`. A family's directory defines whether rank means physical ordinal, visible rank, or text-stream byte position. | Page builder → reader, search resolver, verifier, GC. |
| `ah_reader_blob` | `hash` PK, `data`. | Page codec → authenticated page decoder and last-reference GC. |
| `ah_reader_sort` | PK `(owner,level,run,page)`, `data` containing sorted locator/ID records only. | Bounded lookup builder → merge or abandonment cleanup. |
| `ah_reader_ambiguous_stage` | PK `(owner,ordinal)`. | Pi lookup builder → ambiguity pages and cleanup. |
| `ah_reader_leaf` | `owner` PK, `total,latest,selected_visible,unresolved_at,stamp`. | Leaf builder → outline and branch selection. |
| `ah_reader_walk` | PK `(owner,leaf)`, `depth,stamp`. | Branch walker → resume and validate branch work. |
| `ah_reader_walk_run` | PK `(owner,leaf,reverse_rank)`, `first_ordinal,count,stamp`; index `(owner,leaf,first_ordinal)`. | Branch walker → selected branch windows and facts. |
| `ah_reader_head` | `conversation` PK, `publication` UNIQUE, `current_source,input_digest,parent,parent_status,awaiting_rebuild,manifest,stamp,members`; index `(parent,conversation)`. | Conversation switch → reader header and child listing. |
| `ah_reader_member` | PK `(publication,source)`, `version,descriptor,records,complete,attachments,reason,visible,stamp`; indexes `(source,publication)`, `(version)`, `(publication) WHERE version=''`. | Membership builder → reader, export, line and repair. Retain the awaiting-rebuild representation. |
| `ah_reader_line` | PK `(publication,branch,first_rank)`, `version,source,records,first_visible,visible,stamp`; indexes `(publication,branch,first_visible)`, `(version)`. | Line builder → inherited physical/visible windows, export and find. |
| `ah_reader_dependency` | PK `(target,publication)`; indexes `(publication)` and `(publication,target)` as in the current catalogue. | Membership builder → source-change invalidation. |
| `ah_reader_route` | PK `(publication,target)`; index `(target,publication)`. | Membership builder → existing independent invalidation/verification path. |
| `ah_reader_serving` | `conversation` PK, `publication,parent,stamp`; index `(parent,conversation)`. | Head switch → validated serving/child lookup. |
| `ah_reader_dirty`, `ah_reader_parked` | Each has `conversation` PK, `ticket`. | Invalidation/recovery → builder and isolated reader repair. |
| `ah_reader_build` | `publication` PK, `conversation` UNIQUE, `ticket,current_source,input_digest,manifest,stamp,members`. | Private conversation builder → checked head switch. |
| `ah_reader_verified` | `conversation` PK, `ticket,publication`. | Verification of unchanged or parked work → checked switch. |
| `ah_reader_retired` | `epoch INTEGER PRIMARY KEY AUTOINCREMENT`, `publication` UNIQUE. | Head switch → existing bounded retirement worker. |

**Screen, project, insight and search tables**

| Table | Columns, keys and indexes | Writer → reader |
|---|---|---|
| `ah_chat_summary` | `publication` PK; `id,state_key,live,root,parent,harness,folder,project_id,title,title_ref,title_source,started,last_activity,missing,bytes,saved,detail,own,totals,messages,turns,agent_ms,tokens_total,has_edits,has_pr,children,recent_key,start_key,agent_key,tokens_key,turns_key,insight_first,insight_first_usage,insight_last`. Preserve `(id,live)`, `(parent,live)`, the five `(live,root,sort_key)` indexes, `(live,root,last_activity)`, `(live,root,started)`, `(live,root,folder,recent_key)`, `(live,root,harness,recent_key)`, `(folder)`, `(live,root,project_id,recent_key)`. | Conversation builder/switch → list, titles, reader, search cards, project and insight pages. `detail/own/totals` use the bounded fact schema. |
| `ah_chat_turn` | PK `(publication,source,ordinal)`, `last_ordinal,started,ended,footer,facts`. `facts` carries a prompt address when present. Preserve the existing branch-specific turn namespace. | Turn reducer → reader, outline and insights. |
| `ah_chat_response` | PK `(publication,source,ordinal)`, `turn_ordinal,facts`. | Turn reducer → usage, footers and inherited-line facts. |
| `ah_chat_prompt` | PK `(publication,branch,rank)`, `source,ordinal,part,visible_rank`; index `(publication,branch,source,ordinal)`. Remove `preview`; read its first two lines from the addressed hot part with the existing character limit. | Prompt directory builder → title fallback and table of contents. |
| `ah_chat_call` | PK `(publication,source,call_id)`, `name,ordinal,result_ordinal,status,duration,child_ref`; indexes `(publication,source,ordinal)`, `(publication,call_id)`, `(publication,child_ref) WHERE child_ref IS NOT NULL`. | Operation reducer → tool groups, launch resolution and child links. |
| `ah_chat_operation` | PK `(publication,source,ordinal)`, `facts`. Typed descriptors include cold part selector and edit paths/counts. | Operation reducer → reader and export. |
| `ah_chat_attachment` | PK `(publication,source,display_ordinal,ordinal,reference_key)`, `name,kind,reason`. | Occurrence/display reducer → attachment list; payload opens through source version and E binding. |
| `ah_chat_activity` | PK `(publication,hour)`, `first_ms,last_ms`. | Time reducer → list date filtering. |
| `ah_chat_notice` | PK `(publication,source,display_ordinal,ordinal)`, `code,tone,at`. | Interpreter → localized reader and raw-record indications. |
| `ah_chat_variant` | PK `(publication,source,ordinal)`, `id,parent,leaf`; index `(publication,source,parent,ordinal)`. | Pi outline reducer → version picker. |
| `ah_chat_mirror` | PK `(publication,source,ordinal)`, `original`. | Mirror reducer → screen ranks and search eligibility. |
| `ah_chat_mirror_rank` | PK `(publication,branch,native_rank)`, `screen_rank,skipped`; index `(publication,branch,screen_rank,skipped)`. | Rank builder → reader seek. |
| `ah_chat_extra` | PK `(publication,source,ordinal)`. | Interpreter → image-only, notice and unread-row rank insertion. |
| `ah_chat_insert_rank` | PK `(publication,branch,rank)`, `base_rank,added,source,ordinal`; indexes `(publication,branch,base_rank,added)`, `(publication,branch,source,ordinal)`. | Rank builder → screen seek. |
| `ah_chat_leaf_size`, `ah_chat_leaf_run` | Size: PK `(owner,leaf)`, `records`. Run: PK `(owner,leaf,rank)`, `start,records`. | Leaf builder → selected Pi windows. |
| `ah_chat_line_stats` | PK `(publication,branch)`, `tokens,unparsed`. | Line/facts reducer → header and branch footer. |
| `ah_chat_clock` | `id` PK, `publication`. | Conversation switch → view and count invalidation. |
| `ah_user_state`, `ah_state_generation` | Mirror: `conversation_id` PK, `starred,put_away,trashed_at,title`; key is the E `state_key`. Clock: `id` PK, `generation,visibility`. | E mark replay → list, titles, effective trash, search, projects and insights. |
| `ah_project_paths`, `ah_project_dirty` | Each has `path` PK. | Summary publication/grouping → folder classification and rollup worker. |
| `ah_project_folder` | `path` PK, `project,label,kind`; index `(project,path)`. | Grouping from E observations/choices → project filters and labels. |
| `ah_project_rollup` | PK `(path,harness)`, `roots,children,ms,tokens,known,first_at,last_at,latest,title`. For a cold-derived title, resolve via `latest` rather than materializing the cold string. | Rollup worker → project list/header. |
| `ah_insight_page` | PK `(publication,source,page)`, `lo,hi,undated,first_usage,brief,detail`; index `(hi)`. | Turn reducer → insight range queries. Blobs contain typed measurements. |
| `ah_insight_clock_input` | PK `(publication,source,page,hour)`, `data`; index `(hour,publication)`. | Turn reducer → working-time union. |
| `ah_insight_clock_dirty`, `ah_insight_clock_hour` | Dirty: `hour` PK. Hour: `hour` PK, `lo,hi,busy,summed,timed,data`. | Publication/visibility change → clock reducer → insight queries. |
| `ah_search_card` | PK `(id,born)`, `publication,root,parent,recent_key,retired`; indexes `(publication)`, `(root,recent_key,born)`, `(parent,id,born)`, `(retired) WHERE retired IS NOT NULL`. | Search publication → pinned Records tree and GC. |
| `ah_search_source` | PK `(conversation,source,born)`, `version,publication,retired`; indexes `(version,born)`, `(source,born)`, `(retired) WHERE retired IS NOT NULL`. | Search publication → version-to-card routing and source-version pin. The pinned publication supplies line cuts and ownership. |
| `ah_pair_seal`, `__pk_migrations` | Owner tables. Seal: singleton `id` PK, `ticket`. Registry: `version` PK. | Existing store owner → schema admission, checkpoint, paired copy and retry. |

Remove `ah_events`, `ah_sessions`, `ah_event_references`, `ah_reference_outcomes`, `ah_attachment_counts`, `ah_attachment_generations`, `ah_projection_gaps`, `ah_coverage`, `ah_projection_work`, `ah_projection_retired`, `ah_outbox`, `ah_search_dirty` and their indexes/seeds. The last of these is superseded by the sequenced change feed. Do not recreate historical intermediate reader tables `ah_reader_edge`, `ah_reader_lookup`, `ah_reader_rank`, `ah_reader_leaf_line` or `ah_reader_old_retired`. Evidence tables with similar names, especially canonical marks, pending edits and reference observations, retain their ownership.

## 3. Per-source publication and switch protocol

**1. Publish the raw revision in E.** Keep source authorization, whole-file hashing, staged slices, verification, previous-head check, prefix proof and raw-head transaction. Mark R coverage conservative before advancing a transcript's raw head, as today. A crash can leave an unnecessarily partial flag that retry clears. It must never leave a complete flag for bytes the parser has not seen. Emit `raw_committed` after the verified E transaction, with the existing harness, physical source ID, revision ID and byte count. At that callback the preceding readable conversation can still be opened.

**2. Reserve and stage the source version in R.** Under the publication gate, check the requested E head. Reserve a fresh attempt and private version, recording the previous source head. Reuse a completed interpretation only when raw revision, parser/budgets, rules and required facts match. Forced same-byte reparse gets a distinct attempt. In bounded transactions, write physical outline, native lookup/rank pages, typed facts, occurrences, coverage prefixes and hot text. Every batch compares `(source,attempt,version)` with `ah_source_attempt`. A superseded writer cannot attach pages to its replacement. Preserve duplicate ordinal detection, page binding and partial-write rollback. The decoder runs outside store transactions.

Capture resolves recognized external references under its existing permissions and records the outcomes in E. Reparse/rebuild read only stored bindings and observations. Finalize occurrence counts against that snapshot. Seal the page/fact extents, mark the version ready, validate the descriptor and emit `projection_staged`. The name and fields of this callback stay compatible. A cancellation here leaves the old source and conversation heads serving.

**3. Switch the source.** Compute current election, copy links and existing lineage proofs from the proposed descriptor and current candidates. Do the byte comparisons outside the writer transaction. Under the publication gate, recheck the E raw head, active attempt, preceding head and the election inputs. In one R transaction:

- Install the version in `ah_source_head`, update the elected/copy selectors and coverage, and release the attempt.
- Include old and new conversation IDs in invalidation. Resolve reverse dependencies from both prior and new source, rollout and native keys through `ah_reader_dependency` and `ah_reader_route`. Replace each affected `ah_reader_dirty.ticket`.
- For a retirement, remove the current selector, retain any pinned immutable version and dirty the old conversation. For unavailable identity, persist the coverage entry even when there is no conversation to dirty.

A changed attachment outcome on unchanged bytes invalidates the affected source facts/prefixes and conversation. It may reuse identical page blobs. Do not edit counts underneath a reader that pinned the earlier publication.

**4. Switch the conversation.** Build membership, selected lines, branch facts, summary, turns, visibility ranks, project and insight inputs privately against the chosen source versions. For inherited work, use the existing line/ownership rules. A cumulative Codex counter starts from the last sample **inside** the inherited cut. A missing attachment or unread suffix beyond that cut does not make the retained prefix incomplete.

Reuse the ticket comparison and manifest validation in `read_model/publication/catalog.rs`. In its final transaction, switch head, serving row and summary, retire displaced publications, dirty affected project/insight rollups, and append `ah_source_change` for each changed searchable conversation. Append a tombstone when its card disappears. Bump the search target and chat clock in this transaction. A verified no-op keeps its publication and emits no change. The indexer can therefore never claim to have indexed an interpretation whose conversation switch is still private.

Emit `projection_published` at the existing post-publication callback, after head work has been finalized or its existing per-conversation repair state durably recorded. Preserve the current behavior for a deferred reader repair. On a healthy source the new session is visible at this callback; search may still be behind. Keep backup receipt accounting idempotent across interruption between publication and E identity recording.

**5. Recover and collect.** Use existing attach/retry admission and ownership. An orphan private attempt has no serving authority. Retire it and rerun that source, or reuse a verified ready attempt whose reservation and inputs still match. Durable conversation tickets survive a source switch and resume head publication independently. Index work survives a conversation switch. GC must check active source heads/attempts, reader members and inherited lines, search selectors, and existing in-flight reader/search pins before reclaiming a version or its pages. Delete a blob only after its last page reference disappears. Derived GC has no operation on E manifests.

**Access paths at 14.4M physical records**

| Request | Expected access path and bound |
|---|---|
| Header, summary, list and marks | Head PK, summary `(id,live)`, mark PK. List seeks one of the five `(live,root,sort_key)` indexes; filtered paths use harness/folder/project indexes. Keep sort-key/ID continuation across unrelated publications. Group counts reuse the existing view-token cache. |
| Open at end, middle, native ID or alternate leaf | Seek the line PK or `ah_reader_line_visible`, native-ID lookup directory, nonempty rank directory and endpoint masks. Use `ah_reader_page` PK range probes for touched outline/text pages. Group reads by version/page. A gap of 14,399,998 hidden ordinals must cost endpoint directory/page reads. |
| Tool/image/raw expansion | Member PK or clipped inherited line → version → locator and context → E `ah_revision_chunks_offset(revision_id,byte_offset)` predecessor seek → chunk hash lookup. Share decoder across sequential continuations. No cold expansion in the default screen window. |
| Prefix loss, generation and lineage | `(version,ordinal)` predecessor seek for cumulative counts; source group/generation index; rollout/base/native candidate indexes and proof PK. Copy election is confined to members of the affected conversation. |
| Dependency, backup and GC | Attempt/source PK; source version index; reverse dependency indexes; dirty-ticket PK; retirement epoch and indexed references back to versions/blobs. Work in keyset batches. |
| Global search and titles | Read bounded postings from the pinned Tantivy searcher. Map versions through `ah_search_source(version,born)` and the pinned line. Title matching requires a complete ordered scan of eligible **summary cards**, with batched mark joins. Dense queries and literal-free regex stream to completion. Neither path scans raw records across the archive for ordinary global search. |
| Find, exports and insights | Seek the pinned conversation/child and its line ranges. Stream each producing evidence run for find/normalized export; keep decoder state across pages. Insights read `ah_insight_page`, the hour index and project rollups. No event-payload join. |

The release gate measures cold and warm 200-row windows at head/middle/tail, including serialization, on **4 cores/8 GiB**, in both protection modes and during backup. Require usable ordinary windows within 100 ms p95 and initial feedback/progress gaps within 100 ms. Include a giant visible part, the sparse hidden gap, a deep list keyset and simultaneous search. Capture real engine plans and peak RSS separately from timings.

## 4. Read-model replacement and archive compatibility

**Schema identification.** Use **1000** as the fresh R baseline. Legacy R ends at 191. `archive/schema.rs::schema_steps(Db::AgentHistoryReadModel)` supplies a single fresh-schema initializer registered at 1000. It creates the final schema and seeds in one transaction on an authorized empty role. `vault-core/src/store_schema/mod.rs` continues to compose that same definition; standalone and desktop must agree. The migration framework accepts strictly increasing positive versions without requiring all intermediate integers. An earlier reader sees `max(__pk_migrations.version)=1000` and takes its newer-schema refusal.

The initializer must itself reject a nonempty or historical R. `vault-store` ordinarily applies a step when `found < supported`; merely changing the highest version would attempt to run the initializer **inside the old R**. Add a read-only generation probe before normal role startup in standalone, desktop and private import/maintenance opens. Dispatch as follows:

| Probe result | Action |
|---|---|
| Authorized creation of an empty R | Create the fresh baseline. |
| Recognizable historical Agent R, supported legacy ledger, correct role and admissible file identity | Prepare replacement from E. Recognize supported historical prefixes with their role-specific schema, not just an integer between 1 and 191. |
| Baseline 1000 and expected schema | Open normally. |
| Future/unknown schema, wrong file, denied access, missing required role or damaged ledger | Use existing refusal, partial availability or reviewed repair as appropriate. A low version or a missing file alone cannot authorize replacement. |

**Build beside, then swap.** Acquire the existing owner maintenance lease for conversation writes; keep unrelated browsing available. Settle any outstanding install first. Use an owner-controlled private stage on the install volume. Open verified E as the input and the new R as a distinct writable output. Refactor the cold builder to accept a retained revision explicitly. It must not change `ah_sources.latest_revision_id` to make the parser read a selected older revision. This also avoids the two full E copies used by the general repair helper. Where an existing lifecycle operation independently requires an E copy or rekey, budget that copy explicitly.

Keep the old R until the new one is complete. The old file can already occupy roughly **1.7 times the ordinary source bytes**, or more relative to compressed sources. That is occupied space, not space available to the builder. Additional free space must cover **new R + peak R WAL and sort spill + install/journal overhead**, plus any required safety copy or rekey workspace. Build the new lexical index after R installation so its peak need not coincide with the R build. Check the actual destination volume before starting and between bounded batches. ENOSPC leaves E and the old R intact. No in-place `DROP TABLE` or `VACUUM` is needed.

**Rehydrate from E.** Read every canonical mark, including acknowledged, pending, trashed and currently unrecognized identities. Replay onto `state_key`, set the mirror generation for the snapshot, then use the existing pending-edit acknowledgement protocol. Populate project membership from E folder observations, `ah_project_identity` and `ah_project_choices`; retain labels, pins, sections and undo state. Read `ah_insight_preferences` directly from E, rebuild insight pages/hour rollups, and invalidate old in-memory views. No second canonical preferences table belongs in R. Reconstruct E-backed attachment outcomes, source presence and intentional historical exclusions before approving the staged catalogue.

**Interruption.** Reuse the owner staging/install journal and pair-seal rules. Before installation, interrupted private construction can be discarded and restarted from E; this design does not require a second cross-process backfill journal. Within one run, source versions and conversation tickets bound retries. Verify retained identities, marks, root/member counts or explicit coverage exceptions, page manifests, schema and openability. Recheck the held input generation and file identities before the swap. Drain readers, checkpoint/close the relevant files, install R and its companions under journal control, and establish the matching pair through the store owner. Never copy an old seal ticket onto a new model. Recovery finishes or rolls back an interrupted install before admitting readers.

Bind search metadata to a fresh R instance identifier. Invalidate the old lexical and semantic directories at admission even if a crash leaves their files on disk. After draining their users, remove them through the registered search-role owner. Mark lexical preparation pending and build from R. An incompatible semantic generation is omitted until rebuilt under its existing opt-in, consent and provider/model settings. R preparation uses the existing reader-preparation state; search uses existing search preparation and progress. An empty list or zero search hits is not a valid “ready” response during either build.

| Archive operation | Behavior |
|---|---|
| Safety snapshot | Serialize with installation. Checkpoint and seal matching E/R; omit search, semantic files and private staging. A snapshot from either side of replacement remains recognizable. |
| Ordinary restore / repair from copy | Ordinary restore retains the live conversations, key and mode. On a separately authorized repair from an old copy, validate the copy by its original rules first, then build fresh R from its selected E in the private stage. Preserve nullable salvage conclusions when old evidence cannot prove equivalence. |
| Move format 3 | Keep the two registered database members and existing format number. Validate bundle identities, protection and required integrity. Ignore an earlier development R as a source of product rows. Merge/rekey E using the existing origin-qualified source mapping, marks and receipt rules; build R from the resulting E on both an empty and a populated destination. No legacy search or vectors travel. Format 2 supplies no incoming conversations. |
| Encryption on/off | Conversion uses the archive owner and the destination mode/key. For legacy R, build the compact destination R from E in the conversion stage. Protect all spill under the existing rules. Rebuild omitted search. |
| Password rewrap | The data key remains the same. Current R and current search remain valid. A legacy R still needs the normal generation replacement on admission. |
| Rollback to 0.5.0 / rejoin | Keep the stamped control and format-3 refusal. The existing rollback operation detaches the conversation pair before exposing a 0.5-compatible root. Rejoin verifies the detached pair and replaces a recognized old R in private if necessary. |
| Pause, off, close | Paused/view-only archives can prepare and read retained conversations with no source access. Explicit off retains E/R and honors the hidden-space setting. Maintenance/close cancel and drain builders and readers using existing leases; neither bypasses off or grants permission to capture. |
| Wipe | Include both registered roles, their companions, the entire registered search directory and owned replacement staging in existing wipe/recovery handling. Preserve existing detached-rollback ownership rules. |

## 5. Format-change safety

### Positive authority for latest-only retention

Separate **discovery kind** from **permission to expire revisions**. Broad Claude metadata directories, an unfamiliar `.json` file, and a reference discovered while parsing another file currently can all enter a metadata path. `ArtifactKind::Metadata` cannot authorize deletion.

Make the adapter identify a known state format by its owned layout and recognized format. Examples are the recognized Codex `state_<digits>.sqlite` logical snapshot and documented root prompt-history/session-index formats with their expected envelopes. A matching suffix, parse success on a single arbitrary JSON object, or placement under `tasks/` is insufficient. `thread_history_N.sqlite` retains its existing discovery exclusion. Transcript, attachment, Cowork audit and uncertain files retain their revisions. Existing verified byte-prefix sharing remains valid for append histories.

Append **E migration 73** for retention proof on revisions, for example nullable `state_format` on `ah_revisions`. Null means this revision has no expiry proof. Preserve historical data; the migration grants no new deletion permission and claims no recovery of bytes already expired. `capture/writer.rs` passes the validated proof and completeness into `commit_revision`. `archive/retention.rs` may retire an earlier manifest only when **both revisions** are positively identified snapshots of the same state format and the successor is complete and verified. An uncertain or partial capture cannot clear a prior revision's bytes. A later recognized state capture cannot retroactively dispose of an intervening uncertain revision. Use explicit column lists in move/copy/salvage SQL and preserve null on older imports.

### Record interpretation

Give each adapter the same output contract: physical locator and context, interpretation outcome, ordered part descriptors, optional native identity facts and typed accounting facts. The adapter classifies records/blocks; the common builder owns counts and pages.

| Outcome | Persisted and visible result |
|---|---|
| Understood | Save permitted fields and parts. A recognized tool result is understood even though its content is cold and excluded from the index. |
| Known ignorable | Preserve physical/raw access; record the recognized classification. It contributes no unread count. A known blank or explicitly ignorable native event falls here. |
| Opaque | A valid object or block has an unrecognized required kind, format or provenance. Preserve the physical address, count the affected record once and show its unread status. Known sibling parts remain usable when their meaning is independent. |
| Malformed | Preserve the framed bytes and ordinal. Record the reason and count it once. Never repair/truncate the source to make it parse. |
| Resource-limited | Preserve the bytes. A framed oversized record has an ordinal and counts once. If decoding stops before the remaining records can be framed, record an unknown suffix and the last proven boundary. Do not invent a record count for unread bytes. |

`adapters/common.rs`, `read_model/framing.rs` and the adapters must preserve the distinction between authenticated bytes the native decoder cannot interpret and failures reading/authenticating E. The latter continue through existing store-damage handling. Store actual counts separately from the bounded sample of diagnostic details. A hundred omitted diagnostic examples still represent a hundred affected records.

Use `coverage.complete/reason`, `unparsedRecords`, raw outline rows, backup source notes/counts and the existing format notice. Add the unread-row label and unknown-suffix wording to `en`, `zh-CN` and `zh-TW`. On a first capture without defensible identity, count the physical source in backup diagnostics and expose its retained revision through the raw-access action. It gets no invented History ID. Keep a prior readable identity reachable with its actual revision and partial status. Preserve the established current-generation rule for a recognized DeepSeek group. Raw access is physical-source authorized even when no conversation exists.

### Changed conversation ID

Append **E migration 74** adding `state_key` to `ah_source_conversations`; initialize it from the recorded conversation ID. This preserves the key of the person's existing marks. Newly identified conversations start with their own ID as state key. A one-to-one reinterpretation of the same retained physical source carries its existing state key into the newly computed conversation. Normal source receipt updates must preserve it. Keep marks canonical under that key, and route edits, undo-import mark writes, visibility checks, move merges and mirror replay through the same key.

`capture/rebuild.rs` must compare the verified source/revision/digest, not require equality with the old parsed conversation ID. Use the E membership as a hint to which prior readable revision and state key belonged to the source. Populate `ah_source_head` and `ah_chat_summary` with the new conversation ID and its bound state key. Do not mutate raw heads, rewrite historical run receipts or throw away marks that currently have no recognized conversation. Rebuilding the same E twice must produce the same logical identity and mark binding. Ambiguous many-to-one and one-to-many identity changes stay within the existing recorded scope boundary.

## 6. Search

### Classify authored parts once

The classifier runs before persisted text, Tantivy documents, semantic passages or MCP chunks are constructed. It takes harness, supported native format, producing record, source/turn context and native block position. Return `user`, `agent`, `thinking`, `cold`, or `unread`, plus the **original display part number**. Removing an ineligible part must not renumber the remaining parts. Never use the legacy flattened `event.text`, recursive object-value extraction, or “everything else is agent text.”

| Harness | Eligible native fields | Exclusions and provenance |
|---|---|---|
| Claude Code | A genuine `type:"user"` prompt in `message.content`, as a string or `type:"text"` block's `text`. An actual `type:"assistant"` message's `text` blocks and `type:"thinking"` blocks' `thinking`. Check `message.role` when present. | Exclude `isMeta`, synthetic interruption/compaction messages, recognized hook/system/command envelopes and injected reminder spans, `tool_use.input`, `tool_result.content`, `toolUseResult`, attachments, images, `signature`, redacted thinking and request logs. A subagent launch assignment is not a human prompt. In mixed content classify each block independently. |
| Codex | `event_msg.user_message.payload.message` in the native sense of outer `type:"event_msg"`, inner `payload.type:"user_message"`; `payload.item.content[].text` on completed `UserMessage`; genuine human `response_item` message content with `role:"user"` and `input_text`. For replies, assistant `response_item` message `output_text`, `event_msg.agent_message` message text, and completed `AgentMessage` text blocks, including native `Text`. For thinking, plaintext `reasoning.summary[].text`, recognized `reasoning_text` content, `agent_reasoning`/`agent_reasoning_raw_content` text and completed `Reasoning` summary/plaintext fields. | Give native user-input events authority for distinguishing a user prompt from model-input context. Recognize structured environment/instruction/permission/hook envelopes in user-role response items. Exclude `developer`/`system`, injected context, seed/compaction payloads, `encrypted_content`, tool names/arguments/input/output, execution/MCP results and attached media. Prefer a proven corresponding native message over its UI mirror and retain the existing source/branch routing. A shared term in two genuine prompts is two occurrences. |
| pi | In supported `type:"message"` entries, `message.role:"user"` with string or text-block content, and `message.role:"assistant"` with `text.text` or `thinking.thinking` blocks under `message.content`. Use the versioned Pi header/context and native branch identity. | Exclude `toolCall.arguments`, `toolResult`, `bashExecution.command/output`, custom/hook messages, context edits and compaction summaries, image data, tool/text/thinking signatures and extension metadata. |
| DeepSeek harness | For supported layouts, `type:"user/message"`, `data.role:"user"` and `data.source.kind:"user"` admit `data.content[]` text blocks. `type:"assistant/message"`, `data.message.role:"assistant"` and recognized model provenance admit `data.message.content[]` blocks of type `text` or `reasoning`, field `text`. | Exclude `system/message`, `developer/message`, nonhuman user-role input, tool call/dispatch/result, old user-wrapped tool results, `data.stream`, attempts, request headers, media and opaque provider fields. A future unsupported format stays unread until its adapter understands it. |

Keep supported legacy spellings in the adapter, with literal native fixtures for each. In particular, a response-item-only Codex fixture and a rollout with both a UI user event and injected model input must both pass. Use structural producer/container evidence where available. A text match on words such as “instructions” is not evidence of injection. When a format supplies no way to establish authorship for an ambiguous field, keep that field cold, count the interpretation limitation and retain the exact bytes for a later adapter.

### Tantivy and address format

Use lexical schema **v4**. Emit **one document per eligible physical record in a source version**, with repeated field values for its eligible parts. This preserves conjunctive terms across enabled parts of one record and exact CLI event totals. Verify phrases within one part. Avoid indexing the same physical record anew for every inherited logical route.

| Field | Options and value |
|---|---|
| `user`, `agent`, `thinking` | Indexed text with frequencies and positions, existing `HistoryTokenizer` and existing CommonMark readable-text rule for assistant replies. Body strings are not stored in Tantivy. |
| `source_key` | Indexed exact fixed-size digest of the physical source identity for replace/delete. |
| `version_key` | Indexed and fast fixed-size source interpretation key, or an exact indexed value plus its fast dictionary ordinal. Routes postings to pinned selectors. |
| `ordinal` | Fast unsigned physical ordinal. |
| `address` | Stored binary record address, defined below. This is sufficient to recover all parts. |
| `harness`, `project` | Exact hashed selectors for existing CLI filters. Treat them as filter keys only. |

Remove the legacy `text`, `tool`, `title`, `card_id`, SQLite `event_id` and `projection_id` fields. Body content and titles have no fallback postings. Multi-term CLI queries use an AND of per-term disjunctions over the three eligible roles. The page size bounds material delivered, while exact totals and global traversal cover the whole eligible corpus.

Use a shared Rust address type with this **v1 binary encoding**:

1. One byte for codec version `1`.
2. A `u16` big-endian byte length and that many bytes of exact UTF-8 physical source ID, including any move-origin qualifier. Enforce the existing source-ID bound.
3. The 32 raw bytes of the retained revision's SHA-256, followed by a 32-byte interpretation key. Derive that key with SHA-256 over a domain tag and length-delimited harness, revision format, parser version, parser budgets, classifier and part-layout versions. Include any source context affecting the interpretation. The version dictionary maps this deterministic identity to the pinned R owner.
4. `u64` big-endian physical ordinal. This ends a **record** address. A **part** address adds `u32` original part number. A **passage** address additionally carries `u64` start and end, half-open UTF-8 byte offsets in the versioned readable part. Decode by expected address type; reject invalid lengths, overflow, unsupported versions, trailing bytes and non-boundary offsets.

Use lowercase hex for an opaque textual address where JSON or a URI needs one. Ordinary screen coordinates also carry the logical conversation/publication for routing. Source bytes and interpretation determine *what* the address names; the publication and current access checks determine *whether and where* it may be shown. Rebuild with the same bytes and rules reproduces the address. A same-byte parser change cannot silently reinterpret an old citation. A forced republish with identical rules may have a new publication token and the same content address.

Replace internal consumers of numeric `event_id`, including Ask's negative history-ID convention, with the typed address. At a wire boundary that must continue returning a numeric event handle, reserve a checked contiguous range of ordinals per immutable version, using `event_base` on `ah_reader_version` and `next_event_base` in `ah_meta`. Return `event_base + ordinal`; allocate once at version sealing, check `i64` overflow and bind resolution to the R instance. This compatibility handle is local to the installed catalogue. Persist the full address in semantic generations and citations. No row-per-event mapping or truncated hash is necessary.

### Resolution, matching and publication

- **CLI and Records.** Resolve postings through the pinned `ah_search_source`, then the source version, outline and hot part. Check the source/digest/rules and logical membership/cut. Produce CLI excerpts from a matching eligible part. For Records, verify terms, phrases or regex against complete readable parts, preserve Markdown and UTF-8 coordinate conventions, and count every occurrence. The three visible snippets on a card do not cap its count. Dense queries stream posting blocks or authored pages; regex without usable literals streams all eligible text with cancellation.
- **Titles.** In parallel with or interleaved with the body traversal, page every eligible root and descendant summary in the pinned hierarchy. Resolve `user override → native title → existing fallback`, including renames through the mark mirror. Apply the same expression to the effective title. Merge by root and producing conversation, increment exact occurrence counts, and emit a title-only group when appropriate. A selective body posting list must never prune the title pass. Use bounded batches ordered by the same card key so completed groups can stream without retaining an archive-sized result map. CLI native-event totals remain body-event totals.
- **Find.** Admit the selected reader publication, expand its existing descendant routes and scan the producing evidence runs on demand. Use the display interpreter, including tool inputs/results and thinking, and match descendant effective titles. Preserve folded-part addresses, full offsets, cancellation and progress. Process a compressed run sequentially, including long-part continuation. Find works while the global index is absent.
- **Semantic, Ask and MCP.** Chunk the same eligible readable parts, retaining the current chunk length in Unicode scalars while recording actual byte boundaries. A vector address includes the exact part and chunk range. Content hashes may share a vector; every occurrence retains its own address and permission check. Ask resolves the matching chunk, rather than chunk zero of concatenated event text. MCP long-row reads enumerate eligible parts only and validate source membership, cut, publication, trash, vault admission and the existing MCP grant. An image/tool-only row supplies no passage.
- **Versions and crashes.** Include lexical schema, tokenizer, authored classifier, Markdown normalization, part numbering, address codec and R instance in the lexical generation metadata. Semantic metadata also includes chunker, provider/model, dimensions and existing visibility/generation checks. Compare the full tuple before serving or resuming. On ordinary backup, serve the last matching committed searcher and its selectors while the new generation builds. Hold the existing search-switch lock across final index publication and selector installation. Persist the intended target before the switch. On reopen, if the index has the intended watermark and SQL selectors lag, replay the bounded selector delta from the durable change feed before admission; if they cannot be paired, enter search preparation and rebuild. Never acknowledge or prune the change interval until both sides agree. Recheck effective trash before delivery using the existing visibility clock.

## 7. Implementation sessions

The four acceptance scenarios are **scope**, **format change**, **development rebuild**, and **size/content exclusion**. Start with failing assertions and retain their independent native-byte and expected-match oracles. During implementation, exercise the fresh schema on disposable native fixtures. Keep the legacy writer and its consumers operable until cutover; there is no intermediate product migration that adds temporary tables to legacy R.

| Session | Files and change | Tests to retain and acceptance milestone |
|---|---|---|
| 1. Retention authority | `adapters/{mod,claude/discovery,codex}.rs`, `capture/{writer,reference_capture}.rs`, `archive/{schema,sources,revisions,retention}.rs`, move/copy/salvage schema consumers. Add E73. Remove expiry authority from generic metadata classification. | `retention`, `retention_recovery`, `capture_roles`, `sqlite_evidence`, `archive_integrity`. **Format change:** unknown file revised twice and known state partially read; all required revisions still export exactly. |
| 2. Interpretation outcomes | `adapters/common.rs`, the four adapters, `read_model/{framing,interpreter}.rs`, `capture/{diagnostics,projection}.rs`, reader/backup status and three locales. Replace “valid object means fully read” with the five outcomes. | Adapter suites, `prefix_coverage`, `read_locators`, `agent-backup-{4-unreadable,7-locales,8-format-notice}.spec.ts`. **Format change:** unread records counted once, raw access with no ID, healthy neighbor still usable. |
| 3. State identity | `archive/{schema,capture_facts,user_state}.rs`, `capture/rebuild.rs`, `archive/{move_evidence.sql,copy_import_metadata.sql,salvage}`, owner import undo. Add E74. Remove the equal-old-conversation-ID rebuild veto. | `user_state`, `conversation_identity`, `identity_recovery`, `agent-chats-3-marks.spec.ts`, `import-keeps-conversations.spec.ts`. **Format change:** same retained source, new parsed ID, same marks, raw revision and receipts. |
| 4. Fresh R and source reservation | `archive/schema.rs`, `vault-core/src/store_schema/mod.rs`, `vault-store/src/{migration,opening}.rs`, `archive/projection.rs`, `read_model/publication/{schema,build}.rs`. Add fresh-only baseline/probe and attempt/version ownership. Keep automatic replacement disabled until session 10. | Store migration/newer-schema and root-admission tests, `projection_integrity`, `reader_publication`. **Development rebuild:** legacy/current/future/foreign/missing cases distinguished before writes. |
| 5. Source switch and dependencies | `archive/{selection,lineage,generations,attachment_counts,attachment_outcomes,parse_gaps}.rs`, `read_model/publication/{membership,catalog,manifest,cleanup}.rs`, `capture/{mod,reparse}.rs`. Implement descriptors, coverage, occurrence/prefix facts, source switch, tickets and tombstones. | `capture_crash`, `reparse_source`, `lineage_ambiguity`, `prefix_coverage`, `attachment_line`, `retire_copy`, owner lifecycle corpus. Preserve all three callback boundaries, stale-attempt refusal and same-byte isolation. |
| 6. Authored parts and text pages | Four adapters, `read_model/{parts,interpreter}.rs`, `read_model/publication/{pages,build,window}.rs`. Implement the shared classifier, typed cold selectors, text continuations and the one hot window path. Remove general rendered-row serialization from fresh R. | `read_parity`, `reader_contracts`, `scenario_j`, `reader_publication`, `agent-chats-2-reader.spec.ts`. **Scope/size:** class sentinels appear only in allowed hot pages; single-frame tail readable without E replay. |
| 7. Chat facts and screen consumers | `chats/{publish,facts,operations,mirrors,variants,subagents,annotations,attachments,reader,info,resume,list}.rs`, `read_model/publication/{line_facts,prompts}.rs`, `projects`, `insights`. Remove event reads for mirrors, alternate leaves, counters, launches and attachment checks; remove duplicate previews/diffs. | `chat_screens`, `project_screens`, `insights_screen`, `agent-chats-{1-list,2-reader,3-marks,6-projects,8-settings}.spec.ts`, `agent-insights-{1-report,2-project,3-zone,4-alerts}.spec.ts`. **Size:** decoded facts and private pages contain no tool body. |
| 8. Physical consumers and repair | `query/{sessions,parents,conversation_sources,line,events,coverage}.rs`, `export.rs`, `chats/export.rs`, `capture/observations.rs`, `verification.rs`, `archive/salvage/{metadata,loss}.rs`, owner repair count. Remove remaining physical-query and export-body dependency. Keep a read-only legacy inspection adapter for genuine old-store salvage. | `cli_e2e`, `query_export`, `line_export`, `export_stream`, `verification`, `agent-chats-7-actions.spec.ts`, `repair-{1-rebuild,2-from-copy,3-start-fresh,4-access-denied}.spec.ts`. Verify giant tails, member provenance, stale exports and byte-exact originals. |
| 9a. Lexical, title and find | `search/{schema,index,sync,publication,catalog,candidates,expression,stream,delivery,query,initial}.rs`, `src/lib/backend-client/agent-search.ts`, `src/features/{agent-search,agent-chats,agent-reader}`, locales and CLI scale oracle. Introduce the address codec and v4 index, remove global Tools, split titles and evidence find. | `screen_search`, `search_integrity`, `agent-chats-{4-search,5-find}.spec.ts`. **Scope:** four harnesses, eligible and excluded words, title-only and renamed matches, tool finds, late global tail and exact totals. |
| 9b. Semantic and MCP | `chats/passages.rs`, `search/semantic_files.rs`, `vault-core/src/ai/{conversation_vectors,conversations}.rs`, `vault-worker/src/{data_kinds/semantic,mcp/conversations}.rs` and semantic page codec. Remove integer-address and flattened-text retrieval. | `conversation_embeddings`, `agent-ai-{1-semantic,2-ask,3-index-tasks}.spec.ts`; add direct granted MCP assertions. **Scope:** mixed-part citation returns the matched part; excluded words never reach embedding or MCP input. |
| 10. Owner replacement and writer deletion | Standalone open, grouped vault startup, maintenance/install, move import, `capture/rebuild.rs`, schema composition and legacy projection writer/cleanup. Enable automatic rebuild, switch both normal entry points and delete old live DDL/writes. | **Development rebuild green** with roots absent, old and pending marks, project choices, insight preferences and interrupted installation. Run CLI and owner lifecycle, `restore`, `move`, `import-keeps-conversations`, `security`, `rollback-v05`, `wipe`, `agent-view-only`, `agent-backup-5-pause-off` E2Es. |
| 11. Size and estimate | `agent-history/tests/preview_growth.rs`, committed generator/oracles and size test, `vault-worker/src/data_kinds/preview/summary.rs`, preview/onboarding E2Es, `preview-growth.md`, compatibility and feature docs. Remove the text-heavy fixture as the calibration basis. | **Size/content exclusion green** in both modes; `spaces-agent-preview.spec.ts`, `onboarding-agent.spec.ts`, `agent-sources-1-size.spec.ts`. Record target-size window/search results, peak disk/RSS and full Linux E2E artifacts. |

**Deletion condition.** Stop writing `ah_events` only when fresh R passes a natural-entry-point backup, second backup, reparse, reader, list, find, export, global search, semantic/MCP, verify, repair, move and evidence-only rebuild without the table existing. Run the removal-matrix sweep across Rust, included SQL, scripts, generated query constants and plan probes. Remaining historical names must be attributable to read-only legacy inspection or deliberately old test fixtures. Adapt synthetic projection-seeding tests before removing their public staging seam. Preserve `raw_committed`, `projection_staged` and `projection_published` fault injection and `bun run check` as the per-session integration gate.

## 8. Expected sizes

Use closed-role growth after subtracting the initialized baseline. The denominator for Codex is **150.4 MiB on disk**; its decoded size is **311.1 MiB**. The following is a planning calculation, not a measured result. It deliberately charges the existing non-event remainder in full, although some old derived pages and excerpts will disappear.

| Role | Claude-shaped, 667.5 MiB native | Codex-shaped, 150.4 MiB native |
|---|---:|---:|
| Evidence, measured sample basis | **176.2 MiB**, `0.264×`; ceiling `667.5 × 0.35 = 233.63 MiB` | **96.3 MiB**, `0.640×` for the measured sample. Unique native frames can cost about their native size. Allowing 5% file overhead gives **157.92 MiB** for a unique-frame planning case. Ceiling `150.4 × 1.15 = 172.96 MiB`. |
| R | Charge 124.8 MiB remainder + `667.5 × 0.012 = 8.01 MiB` authored text before compression + 8 MiB new directories/facts allowance = **140.81 MiB**, `0.211×`. Ceiling **160.20 MiB**. | Charge 42.6 MiB remainder + `311.1 × 0.012 = 3.73 MiB` authored text before compression + 6 MiB new directories/facts allowance = **52.33 MiB**, `0.348×`. Ceiling **57.15 MiB**. |
| Lexical search | At one byte of postings per authored input byte plus 2 MiB for document/address/segment overhead: **10.01 MiB**, `0.015×`. Ceiling **26.70 MiB**. | With the same planning factors: **5.73 MiB**, `0.038×`. Ceiling **12.03 MiB**. |
| Total | **327.02 MiB**, about **0.49×**. Sum of ceilings **420.53 MiB**, `0.63×`. | **154.36 MiB**, about **1.03×**, on the measured evidence basis. With unique-frame evidence, **215.98 MiB**, about **1.44×**. Sum of ceilings **242.14 MiB**, `1.61×`. |

The Codex R allowance has less than 5 MiB headroom in this calculation. Measure **bytes per eligible record and per stable address** as well as bytes per text byte. Repeating long source IDs in every small part, leaving old owners pinned, or writing one text page for each empty/cold record can exhaust that headroom even with correct compression.

The committed generator must measure emitted category bytes and produce independent expected addresses, occurrence totals and raw digests. Include 1–2% conversation text, distinct tool and injected sentinels, realistic repeated tool outputs/request echoes, seeded high-entropy images and signatures, subagents, single- and multiframe native zstd, and appends crossing slice/page boundaries. Verify the original backup, unchanged run, append, closed reopen and cold rebuild. Fail each role separately. Inspect decoded R pages and typed fact fields, and probe real Tantivy term dictionaries/postings for prohibited sentinel tokens. Looking for a plaintext substring in an encrypted file cannot establish exclusion. Measure optional vectors separately with their grant enabled.

Recalibrate ordinary and native-zstd coefficients independently for plaintext and encrypted archives from repeated Linux release runs of that generator. For each role use `ceil(1000 × total role growth / total on-disk source bytes)` for the specified cohort. Validate with a held-out seed. Keep the preview discovery-only, preserve the existing wide-integer weighted calculation, version `estimateBasis`, and update the four coefficient arrays and preview E2E together. Steady-state estimates exclude migration and index-build peak space.

## 9. Record-only edge cases found

None.

## 10. Not verified

The fresh schema, source switch, address codec, staged replacement and classifier described here are design specifications. Their target-machine latency, peak disk/RSS, role growth and crash behavior require the named acceptance runs. No build, test or benchmark was run for this design.

The Codex compressor establishes the normal cold-file framing behavior. The frame count of each individual measured rollout was not inspected. The measured window timings establish the replay problem; they do not establish the latency of the new hot-page layout.

## 11. Assumptions made

- Baseline 1000 and E successors 73–74 are available on this branch. Reserve these numbers in the registry before implementation sessions diverge.
- The size calculation assumes 1.2% total authored text in the synthetic Codex cohort. The measured 0.4% is assistant replies alone. Directory/fact and postings allowances are explicit engineering estimates; only the independent per-role ceilings are acceptance requirements.
- Source identity in an address is archive-local, including the existing origin qualifier after move import. Rebuild within an archive preserves the address for unchanged evidence and interpretation rules.
- The single-source, one-to-one changed-ID case is the required mark-preservation case. Existing recorded edge cases remain outside this implementation.