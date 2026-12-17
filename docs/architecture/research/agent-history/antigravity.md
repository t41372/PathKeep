# Antigravity

The App, IDE and CLI publish a single tool named Antigravity. Its archive key is the native cascade UUID within the `antigravity` harness. Physical locations and their revisions remain separately addressable. The source format below was verified on macOS on 2026-12-01 using structure-only reads. The fixtures contain synthetic data.

## Producer roots and ownership

On macOS and Linux, resolve `.gemini` under the user's home. On Windows use the Windows home directory. Discover `antigravity` (App and historical IDE), `antigravity-ide`, `antigravity-cli` and the migration copy `antigravity-backup`. In App 2.36.0, `app.asar/dist/paths.js` lines 54–64 and 134–139 define these home-relative App/IDE paths. The IDE wizard at lines 114–126 calls the recursive copy in `dist/ideInstall/service.js` line 169. CLI `third_party/jetski/fs/local/local.go` lines 23–70 resolves its root with the OS home. Google documents the transcript and artifact directories for all three products. [Hook contract](https://antigravity.google/docs/hooks)

Capture `conversations/<uuid>.{db,pb}`, database originals in `conversations_precompact/`, annotations, summary catalogues and conversation-owned files in `brain/<uuid>/` and `browser_recordings/<uuid>/`. This includes plans, version siblings, tool outputs, media, short/full transcript mirrors and their chunks, delivery metadata and swarm files. Within a UUID-owned tree, keep every regular file, including dependency directories, dotfiles and task logs. Skip Git administrative directories and report symlinks without following them. Exclude the tool’s separate runtime logs, installation, caches, worktrees, browser profiles, implicit editor context, command replay and global settings. Gemini CLI has independent `tmp` and `history` trees. The VS Code global state database contains unrelated editor state and is excluded.

## Body, chronology and identity

In 127 database bodies, every `trajectory_meta.cascade_id` matched the UUID filename and every `trajectory_id` differed from that UUID. There were 84 App databases, 43 CLI databases and 49 further IDs with legacy bodies. The IDE migration copy shared all 49 IDE body digests; the App's corresponding legacy files shared the IDs but differed in bytes. The publisher prefers a readable current database, then a pre-compaction database. CLI source enum 17 identifies a CLI conversation. App, IDE and migration provenance distinguish product variants when the native source is ambiguous.

SQLite schema version 1 contains `trajectory_meta`, `steps`, `gen_metadata`, `executor_metadata`, `parent_references`, `trajectory_metadata_blob` and `battle_mode_infos`. The writer uses WAL, upserts steps and can truncate the suffix. `third_party/jetski/cortex/trajectory/dbtrajectory/sqlite_store.go` lines 191–258, 468–531 and 639–705 document these paths in the shipped Go line table. The reader opens a committed logical snapshot captured by PathKeep. Each step locator addresses its protobuf cell inside that retained evidence. Offline reading and rebuilding need only the archive.

`steps.idx` is the integer primary key. All 10,054 captured steps used format 0. The `step_payload` is a complete `gemini_coder.Step`; the SQL header columns repeat some facts. Timestamps in step metadata are protobuf Unix seconds and nanoseconds. Preserve step order when clocks move backwards. The native workspace list determines project attribution in recorded order, and the remaining folders survive alongside the primary. No folder means unassigned.

| Message             | Fields used for interpretation                                                                                                                                                  |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Step                | 1 type, 4 status, 5 metadata, 19 user input, 20 planner response, 30 checkpoint, 31 error, 111 conversation history, 114 system message, 140 generic tool, 143 child invocation |
| User input          | 1 query, 2 response, 3 ordered text/scope items, 5 images, 7 artifact comments, 9 media, 19 client message ID                                                                   |
| Planner response    | 1 response, 3 thinking, 6 message ID, 7 tool calls, 8 modified response, 20 media                                                                                               |
| Metadata            | 1 created timestamp, 3 source, 4 executed tool call, 9 usage, 11 generator model, 24 model information, 30 tool summary                                                         |
| Tool call and media | Calls carry 1 ID, 2 name, 3 argument JSON. Media carries 1 MIME, 2 inline bytes and 5 URI                                                                                       |
| Trajectory metadata | 1 workspaces, 2 creation time, 5 parent cascade, 7 workspace URIs. Child invocation results carry the child's cascade ID                                                        |

The corresponding shipped descriptors start at App language-server file offsets 60,681,862 (`third_party/gemini_coder/proto/trajectory.proto`) and 65,295,139 (`third_party/jetski/cortex_pb/cortex.proto`). The CLI offsets are 64,850,875 and 69,527,949. All 19 observed FORK references targeted the same cascade. Keep these within the conversation. A child assignment uses the existing program-sender rule. Calls/results use their operation IDs. Reasoning, errors, machine context and compaction use existing reader parts and boundaries.

The shipped `exa.cortex_pb.CortexTrajectoryReference` uses field 5 for reference type and field 6 for conversation ID. Its enum declares `2 = CORTEX_TRAJECTORY_REFERENCE_TYPE_FORK` and `6 = CORTEX_TRAJECTORY_REFERENCE_TYPE_SUBAGENT_FORK` in both installed descriptors (`third_party/jetski/cortex_pb/cortex.proto`, App offset 65,295,139). Type 6 supplies a subagent parent when the target is a different cascade. The Mac corpus had 19 type-2 references and no type-6 example. PathKeep links each child using its own field 5 in `trajectory_metadata_blob` or its own type-6 parent reference. An empty metadata parent preserves that reference. In the maintainer’s counts-only Mac census, all 12 distinct children named by an `INVOKE_SUBAGENT` result recorded the invoking conversation’s ID in their own metadata field 5 (12/12).

## Unreadable history and secondary evidence

The App catalogue indexed 176 UUIDs. The CLI database indexed 117, including IDs from other roots. The catalogue's `raw_summary` is a `CascadeTrajectorySummary`: 1 summary title, 2 step count, 3 modification time, 7 creation time, 9 workspaces, 15 annotations and 17 trajectory metadata. Title precedence is the PathKeep user title, annotation title, native summary, then the reader fallback.

The legacy disk saver in `cortex/proto_saver/disk_saver.go` lines 191–227 and 290–355 uses AES-GCM and temporary-file replacement. PathKeep retains these bytes, publishes an unreadable entry even on first capture, and reports `tool_encrypted_body`. Step counts from the catalogue are reported separately from decoded rows. No key is needed for the summary, annotations or attachments.

App mirrors repeated 88 step indices. Seventy-two indices in the short mirrors were absent from the corresponding current databases. Preserve both mirrors and their chunks as evidence. Keep swarm posts and catalogue search chunks as evidence as well. Do not add these representations to authored counts. Media references bind to owned files and inline bytes survive inside the step. Recording frame bundles travel with the originals export. The reader offers the cascade ID. The conversation evidence lacks a verified CLI release for a resume command bound to the captured tool home. [Resume evidence](resume-commands.md). [Google conversation management](https://antigravity.google/docs/cli/conversations/) · [Swarm board](https://antigravity.google/docs/swarm/)

The guarded tool selection adds Antigravity within unreleased root revision 1. The conversation read-model baseline and evidence database schema are unchanged.

## Adapter probe

The phase 2 release probe, before discovery was extended to the full owned tree, read APFS copies of the four roots. It found 176 cascade IDs, 127 readable bodies and 49 with reason `tool_encrypted_body`. All 10,054 steps matched the independent census, with zero unknown kinds. The step decoder emitted 293 inline media occurrences. Of the distinct file pointers it emitted, 3,359 matched files in the owned inventory and 164 did not. These counts use the selected SQLite bodies. JSONL-only media and unreferenced originals are captured independently.

| Step                 | Count | Step             | Count |
| -------------------- | ----: | ---------------- | ----: |
| USER_INPUT           |   276 | PLANNER_RESPONSE | 3,174 |
| GENERIC              | 5,198 | VIEW_FILE        |   335 |
| SYSTEM_MESSAGE       |   329 | ERROR_MESSAGE    |   121 |
| CODE_ACTION          |   148 | RUN_COMMAND      |   126 |
| EPHEMERAL_MESSAGE    |   110 | LIST_DIRECTORY   |    98 |
| CHECKPOINT           |    62 | GREP_SEARCH      |    26 |
| CONVERSATION_HISTORY |    25 | SEARCH_WEB       |    16 |
| INVOKE_SUBAGENT      |     7 | READ_URL_CONTENT |     2 |
| ASK_QUESTION         |     1 |                  |       |
