# A data folder made by a development build of 0.6

Development builds of 0.6 kept a copy of every native record, and its text, in the Agent conversation read model (`derived/agent-history-read-model.db`, table `ah_events`). 0.6.0 drops that copy. No 0.6 has been released, so an archive with the old read model is not migrated: the first open by a newer build builds the read model again from the evidence (`archive/agent-history.db`). `dev_archive.rs` in `src-tauri/crates/vault-worker/tests/vault_lifecycle/` opens this folder and checks that nothing the person set is lost on the way.

| File            | What it is                                                                                                                                                                                                                 |
| --------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `data.tar.gz`   | The data folder after the owner closed it: an unencrypted archive, evidence, the read model with `ah_events`, the conversation search index, config, the empty browsing stores. 2.4 MB.                                    |
| `expected.json` | What the build that made it reported: the number of saved conversations, which ones show records, the marked conversations by their tools' IDs, the project choice, the Insights preferences, and the words to search for. |

## What it holds

The synthetic Agent histories the E2E suite uses (`scripts/fixtures/synthetic-agents.mjs`, seed 11), backed up once: Claude Code, Codex, pi and DeepSeek Harness, which the build listed as 59 conversations. One of them is a DeepSeek session in a format the build could not read, so it shows no records. The four search-scope conversations have a word of their own in each kind of text (what the person typed, the reply, thinking, the shell command the agent ran, other tool input, tool output, injected text, attachments, metadata).

Set to something other than the default:

- **Star:** the Claude Code search-scope conversation.
- **Put away:** the Codex search-scope conversation.
- **Trash:** `claude-code-01`.
- **Title:** the pi search-scope conversation is renamed "Certificate renewal quillwort"; "quillwort" is in no conversation's text.
- **Project choices:** the `tidepool` project is renamed "Tide tables" and moved into a new section, "Client work".
- **Insights preferences:** last 90 days, workdays, costs hidden, no cost estimate.

The archive is unencrypted, so the test needs no key store.

The conversations' source folders point into a throwaway temporary folder on the computer that made the fixture. That folder no longer exists, as on a computer the tools' folders were moved away from.

The first-open test checks the conversations, the saved choices and the replacement ledger. A separate ignored test keeps the assertions for authored-only search and eventual removal of the per-record copy.

## Making it again

Use a build with the legacy read-model ledger (1 through 191) and `ah_events`. The maker checks both before writing the fixture. Baseline 1000 will also have `ah_events` during the transition. From the repository root:

```sh
work=$(mktemp -d)
node --input-type=module -e "
import { writeFileSync } from 'node:fs'
import { writeSyntheticAgents } from './scripts/fixtures/synthetic-agents.mjs'
const [work] = process.argv.slice(1)
const agents = writeSyntheticAgents(work + '/home', { now: Date.UTC(2026, 10, 23, 12), seed: 11 })
writeFileSync(work + '/facts.json', JSON.stringify(agents))
" "$work"
cd src-tauri
PATHKEEP_DEV_ARCHIVE_FACTS="$work/facts.json" cargo test -p vault-worker --test vault_lifecycle -- --ignored --exact dev_archive::make_the_development_archive
rm -rf "$work"
```

The maker backs the histories up through the archive's own backup, sets each choice the way the app's commands do, closes the owner, and writes `data.tar.gz` and `expected.json` here. Run `bun run format` afterwards: the gate checks `expected.json` with Prettier.

This one was made on 2026-11-23 on macOS with Node 26.13.1 and Rust 1.96.0.
