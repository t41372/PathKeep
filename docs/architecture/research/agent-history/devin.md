# Devin Local history

Devin CLI and the local agent in Devin Desktop use the same session database. On macOS and Linux the default is `${XDG_DATA_HOME:-~/.local/share}/devin/cli/sessions.db`. On Windows it is `%APPDATA%\devin\cli\sessions.db`. The tool ID is `devin`. All twelve sessions in the 2026-12-01 macOS sample also appeared in Desktop’s local connector. The association proves Desktop saw a session. Nothing in the session identifies which surface created it. PathKeep records unknown origin and leaves the creation surface out of Info. [Devin Local](https://docs.devin.ai/desktop/devin-local/overview.md) · [CLI data locations](https://docs.devin.ai/cli/troubleshooting.md)

## Native evidence

The bundled CLI in Devin Desktop 3.15.14 identifies itself as 3000.15.14. Its embedded migration SQL at bytes 154374534–154385972 covers Refinery migrations 1–21. The database uses 4 KiB pages and WAL. Both SQLite user version and application ID were zero. The exporter recognizes session tables by their schema and queries each native owner in physical rowid order.

| Table                | Ownership and use                                                                                                                                | Sample rows |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ | ----------: |
| sessions             | id, creation and activity Unix seconds, working directory, additional workspace directories, title, model and main-chain head                    |          12 |
| message_nodes        | session ID and node ID identify an occurrence. Parent node ID points into the same forest. chat_message and node metadata are JSON in TEXT cells |      10,466 |
| tool_call_state      | Session and call ID bind ACP invocation and completion data                                                                                      |       1,656 |
| subagent_heads       | Session and agent ID name a child chain head                                                                                                     |           4 |
| live_row_times       | First presentation timestamp for a text, thought or tool row                                                                                     |       2,256 |
| session_window_tools | Producer’s saved tool list for a compaction window                                                                                               |           3 |
| prompt_history       | Session-scoped prompt and shell history                                                                                                          |           0 |
| rendered_commits     | Session-scoped sequenced HTML                                                                                                                    |           0 |

The copied store had 114 parentless nodes, 750 branching parents and 2,768 distinct scoped message IDs. Current main-chain walks reached 2,124 nodes. Four child heads in two sessions reached 69 more. All other occurrences remain in the member. The message ID correlates producer output. Node identity and the recorded head determine the displayed line. A replaced node can acquire a physical ordinal after its child. SQL creation times have second precision. Message timestamps also carry RFC 3339 UTC with fractional seconds.

There were 248 user-role rows. The telemetry source distinguished 228 user inputs from 20 delegated tasks. Of the 228 user-source rows, 212 carried the explicit input flag. Delegated tasks could also set it. The other roles were assistant (2,501), system (1,358) and tool (6,359). Thinking text, tool use and tool results have separate display parts. The tool-call ID joins calls to results. Native file-operation records preserve edits and new contents under the result that produced them. All 344 observed ACP diff blocks had a native file operation for the same tool call. The 654 inline image occurrences represented 88 distinct encoded images. Their bytes remain in the original node.

The compactor writes references to `summaries/history_<16 hex>.md` in its own system templates. Capture extracts the validated basename from those slots and resolves it under the reviewed summaries directory. Eight such Markdown files belonged to four sessions. The producer template for the compaction divider is in the bundled CLI at byte 207496116. The system summary prompt template is at byte 153504448. User messages and arbitrary paths in tool output confer no authority to read files.

## Capture and retention

Each native ID has a reversible escaped member path under `sessions.db#`. One read-only transaction supplies all members. The first schema read pins its committed view. The connection uses query-only access and disables checkpoint on close. The coordinator seals each member’s chunks while the source transaction is open. It closes that transaction before reading back, verifying and publishing the sealed revisions or interpreting their rows. Preview and capture read the 20-byte header through SQLite’s own file handle. A concurrent preview checks the schema and session-ID index without opening a separate native descriptor. The census checks the file identity again before admitting its members. Closing a second descriptor for the same inode would release the process’s POSIX locks. [SQLite locking notes, §2.2](https://sqlite.org/howtocorrupt.html#posix_advisory_locks_canceled_by_a_separate_thread_doing_close_) Each member retains its eight scoped tables in the shared v2 logical SQLite codec, with the existing 4 MiB maximum slice and table-boundary flush. Its retention is document. Independently selected members expose no other session's rows. The FTS index and store-wide state stay outside the evidence.

The unchanged-store receipt binds the main and WAL marks to the public ID of a finished evidence run, its selected root and a digest of all seen member IDs and retained revision heads. A missing or mismatched witness forces a fresh census. When SQLite creates an empty WAL after a clean exit and the main file mark stays equal, capture saves the resulting marks. Summaries use ordinary attachment hashing on every backup. A positive member sighting comes from that census. Only a complete, still-authorized store read can prove a prior member absent. Absence preserves its previous revisions. Moving a database changes its source location while the native ID and creation time preserve conversation identity. Subagent heads are branches in the same member. The branch response returns `inSessionSubagents` with a native `agentId` and a window target containing the parent conversation `id`, source `branch` and head `leaf`. Pass the publication from that response when opening the window. Page these cards with `inSessionSubagentsAfter`. Ordinary child conversations use `childrenAfter`. A shared slug or a copied message alone provides no fork relationship.

If the database is replaced during the census, the root retries the store once after discovery. A second replacement produces one file deferral. Its `earlierCopyKept` flag requires retained revisions for every member observed across both censuses. A changing history Markdown file follows the attachment retry path.

The desktop ACP files form an evictable replay cache. The separate editor index binds cache keys to hashed filenames. Cloud-only history and older Cascade ciphertext are outside this adapter. Experimental folder storage, pre-forest linear history and live rollback-journal sources produce one unsupported-store diagnostic with the reason. The adapter leaves existing evidence readable. [Producer’s experimental store](https://docs.devin.ai/cli/changelog/stable.md) · [Legacy Cascade](https://docs.devin.ai/desktop/cascade.md)

## Measurements

Two APFS clone observations 13½ minutes apart had identical main and WAL bytes. The private WAL copy contained 16 committed transactions in its current epoch. Across those commits eleven physical nodes were appended. Thirteen changes to session evidence left its activity timestamp unchanged. The session table alone cannot supply a change watermark.

In the member-export model, continuous slicing stored 110,833,360 additional compressed bytes. Finishing a slice at each table boundary stored 4,648,497 bytes across the same commits. The last commit changed one session metadata field and added one window-tools row. It stored 27,499 bytes with table boundaries. Both layouts used SHA-256 and zstd 1.5.7 level 3. No full prior member stream was an exact prefix.

The native resume operation accepts a session ID, but the session data carries no verified CLI release. The reader offers no resume command. [Resume version rules](resume-commands.md) · [Devin commands](https://docs.devin.ai/cli/reference/commands.md)

The 2026-12-01 review probe published 12 members and 10,466 node records from an APFS clone. Retained rows contained 114 roots, four subagent heads and 654 images. All eight history attachments were retained. The first capture stored 112,650,497 compressed payload bytes. Appending one synthetic assistant node and advancing its session's head in the largest copied member added 323,307 bytes. The idle run added zero. All three runs reported zero diagnostics.

| Release backup on macOS | Census wall time | Source transaction | Whole backup |   Peak RSS |
| ----------------------- | ---------------: | -----------------: | -----------: | ---------: |
| Initial                 |      3,612.06 ms |        3,610.23 ms | 12,655.05 ms | 142.92 MiB |
| One appended node       |      2,100.71 ms |        2,099.71 ms | 10,119.89 ms | 117.41 MiB |
| Unchanged               |          6.18 ms |            0.00 ms |     30.13 ms |  26.34 MiB |

Each case ran in a fresh release process against the same private store. A separate writer kept the copied WAL open. Census time covers file marks and either staging all members or validating and replaying the receipt. The transaction timer starts immediately after SQLite begins its deferred transaction and ends when the source connection closes. Whole-backup time includes subsequent verification, publication, search and attachments. Peak RSS comes from the child's macOS `wait4` result and includes archive open. The initial process also streamed the retained evidence to check the counts. These are individual runs with normal filesystem caching.

The unchanged backup opened zero source databases. Both the appended and unchanged backups read 4,867,278 ordinary source-file bytes to re-hash the eight summaries. This byte counter excludes SQLite pager I/O.
