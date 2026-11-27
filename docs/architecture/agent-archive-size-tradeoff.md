# Agent conversation archive size — Trade-off

> **Status: Accepted (2026-11-23).** The user agreed to every decision below on 2026-11-23.
> **Scope:** the Agent conversation read model, its search index, retention of sources, the onboarding estimate.
> **Accepted docs this amends:** [archive-compatibility.md](archive-compatibility.md) (read-model migrations), [features/agent-history.md](../features/agent-history.md) §3.4 (what Records search reads), [agent-history-product-design.md](agent-history-product-design.md) §2 "What is kept of each kind of source" (when latest-only retention applies). §6 "The read model holds no copy of the content" is unchanged; this document is how it gets done.

## 1. Problem

The onboarding step for Agent conversations said 17.3 GB of transcripts would become about 130 GB in the archive. Two things were wrong.

**The estimate was wrong.** Its coefficients came from a synthetic fixture of short, text-heavy messages. Real transcripts are mostly tool output and metadata, which compress well and are not text.

**The archive was too big anyway.** We backed up real Claude Code and Codex conversations with the release CLI and measured each store. Sizes are in MiB.

| Sample                            | Source | Evidence | Read model | of which event copy | Search | Total |
| --------------------------------- | -----: | -------: | ---------: | ------------------: | -----: | ----: |
| Claude Code, 20 sessions          |  667.5 |    176.2 |    1,152.2 |               918.7 |  128.3 | 2.18× |
| Codex, 40 rollouts (zstd on disk) |  150.4 |     96.3 |      527.0 |               471.0 |   66.5 | 4.59× |

In the measured archive, the per-record projection accounts for two thirds of the archive. It holds every native record's full JSON and its text, uncompressed. §6 of the product design had already decided to remove it, but the work was never done.

What a Claude Code transcript holds (2.5 GB measured):

| Part                                                                      | Share |
| ------------------------------------------------------------------------- | ----: |
| Conversation (what the person typed, the assistant's text, thinking text) | 1.2 % |
| Tool output, and Claude Code's structured copy of it                      |  35 % |
| Logged API requests                                                       |  18 % |
| Envelopes and message metadata                                            |  18 % |
| Images                                                                    |   9 % |
| Encrypted thinking signatures                                             |   7 % |
| Attachment lines                                                          |   6 % |
| Tool call input                                                           |   4 % |

Subagent files are half the bytes. Across 40 Codex rollouts (311.1 MiB decoded), UI copies account for 30.7 %, tool output 28.4 %, encrypted reasoning 14.2 %, envelopes 13.9 %, compaction 8.0 %, tool input 3.6 % and injected text 0.8 %. Assistant replies account for 0.27 %, personal prompts 0.17 % and plaintext thinking 0.002 %. There are 257 records per decoded MiB. Median, p90 and p99 line lengths are 880, 8,442 and 36,377 bytes.

## 2. Options

| Option                                                               | Result                                                                                                               | Verdict                                                                                                                             |
| -------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| Drop tool output, images and metadata from the backup                | Smallest archive                                                                                                     | Rejected. Claude Code deletes its own transcripts after 30 days, so PathKeep's copy may be the only one. The backup stays lossless. |
| Compress the event copy in place                                     | About a third of today's read model                                                                                  | Rejected. It is still a second and third copy of the content, and it keeps every consumer on the old table.                         |
| Raise evidence compression (zstd 19, long window)                    | Evidence 0.26× → about 0.15×                                                                                         | Not the lever: evidence is already about a quarter of the source. It may be revisited later on its own measurements.                |
| **Remove the content copies; the index holds the conversation only** | Measured lower bound 0.64× (Claude) and 1.37× (Codex, of its compressed size) before the replacement adds bytes back | **Chosen.**                                                                                                                         |

## 3. Decisions

1. **Evidence stays lossless.** Nothing is stripped from the retained raw bytes.
2. **The read model holds the conversation, and everything else is read when it is opened.** It keeps summaries, outlines, per-turn facts, project data, and the conversation text the reader needs to answer within 100 ms. Tool inputs and outputs, images, metadata and raw records are read from evidence when the person opens them. The reader already folds tool calls by default.
   - Three short labels from tool input stay, so lists and folded calls still say what they are (user, 2026-11-24): a subagent's title from its assignment (at most 160 characters, still searchable as a title), a subagent's launch description, and in a very large Codex conversation the one-line argument of a call (a path, command or pattern; at most 200 characters). Without them a subagent would show a generic name and a folded call only its tool name.
   - The metadata tables beside the copy (`ah_sessions` and about ten others: which files exist, which copy is current, how far each was read) stay. They hold no content and the budgets below already count them (user, 2026-11-24).
3. **The search index holds what the person wrote and what the agent wrote back.** That is the person's own prompts, the assistant's replies and the assistant's thinking text. It does not index tool call inputs, tool outputs, text that a tool, hook or system injected, attachments or raw metadata. The user, 2026-11-23: "預設不包含吧。我想像不出有什麼人會需要搜索工具輸出裡的內容。"
   - Records search loses its "tool output" choice.
   - Titles, including renamed ones, stay searchable. They are matched separately from the body index.
   - Find in one conversation (⌘F) still finds words inside folded tool calls. It reads that conversation's evidence when asked and does not use the index.
   - The command line of the tool's own shell tool counts as the agent's words and is indexed, for example `git push` or a deploy command. Commands are short and answer "how did we deploy last time?". Every other tool input, such as a file's written contents, and every tool output stays out. The user agreed on 2026-11-23.
   - Semantic search, Ask and MCP search follow the same scope.
   - MCP reading one conversation gets its full content, tool inputs and outputs included. Like find in one conversation, those parts are read from evidence when asked and do not enter the index. This keeps what MCP returns today, and it still requires the MCP access setting (user, 2026-11-23).
4. **Native formats will change.** After a tool updates, PathKeep may fail to understand new records. It must never write to or move the source files, never lose or alter bytes already in the backup, and a later parser must be able to rebuild everything from evidence. Two rules follow:
   - Only a source PathKeep positively identifies as a state file (a SQLite database or a metadata file it knows) keeps just its latest version. A source it is not sure about keeps every version.
   - A record it cannot read is kept, counted, and shown as not read. It is never silently dropped from view.
5. **The read model is replaced, not migrated.** v0.6.0 has not been released, so no user's archive has the old read model. A development build's read model is refused when the new build opens it: browsing stays available, and "Rebuild the lists" in repair rebuilds it from evidence (user, 2026-11-24; this replaced the first plan of rebuilding it on open, which only development archives would ever meet). The read model's historical migration list is not appended to for this change. Evidence changes still go in as appended registered migrations. Released 0.5.0 still refuses the stamped archive, and earlier development builds refuse the new read model. This holds only before release: once v0.6.0 ships, read-model changes append registered migrations again.
6. **A size budget is part of the tests.** A committed generator produces synthetic transcripts with the measured shape: conversation text about 1–2 %, tool output dominant, base64 images, incompressible signatures, envelopes, subagent files, compressed Codex rollouts and files that grow by appending. The test fails when evidence, read model or search index exceed their budget per source byte. The onboarding estimate is recalibrated from this generator. It is never calibrated from anyone's real conversations.
7. **Scope.** This work removes the content copies, narrows the search index, makes format changes safe, and adds the size budget and the new estimate. Today's crash protection must not get worse. Other new edge cases found while planning are recorded in the BACKLOG and not built (the user's rule of 2026-11-20).

## 4. Budgets

These ceilings apply to live role growth per on-disk source byte in the synthetic corpus. Each closed database file must also fit within its live bytes plus the largest single-backup release observed so far. They are not forecasts for any one person's archive. They are tripwires in a test, not limits in the app: nothing in PathKeep stops or warns when an archive grows past them. They exist to catch an accidental blow-up like the two- to fourfold growth found on 2026-11-23, so each sits well above the measured value; the exact number does not matter (user, 2026-11-27). The Claude Code read model's went from 0.24 to 0.30 when every row started to say who sent it, which put the measurement at 0.24.

| Corpus                      | Evidence | Read model | Search |
| --------------------------- | -------: | ---------: | -----: |
| Claude Code shaped          |     0.35 |       0.30 |   0.04 |
| Codex shaped (zstd on disk) |     1.15 |       0.38 |   0.08 |

The Claude Code sample measured on 2026-11-24 had 242 physical records per native MiB, a mean record of 4,335 bytes and a median of 1,576 bytes. The synthetic generator checks density and median alongside the measured byte classes and subagent share.

Evidence for a compressed source can cost about its own size, because the source is stored as it is. Read model and search ceilings sit above the measured remainder after removal of the event copy (0.19 and 0.28), leaving room for the outline and the conversation pages. Today the search index is 0.19 and 0.44.

## 5. What changes elsewhere

- [archive-compatibility.md](archive-compatibility.md): the read-model section says new R schema is a replacement rebuilt from evidence, not an appended migration.
- [features/agent-history.md](../features/agent-history.md) §3.4: `roles` takes `user`, `agent`, `thinking`; the tool choice is gone; title matches stay.
- [preview-growth.md](research/agent-history/preview-growth.md): coefficients from the new generator.
- [read-model-removal.md](research/agent-history/read-model-removal.md): its rows are ticked as each consumer moves.
