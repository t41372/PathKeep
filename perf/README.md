# Everyday performance run

Run on the dedicated Linux perf machine from the checkout root. On a synced copy
without Git metadata, the build inputs identify the revision. Set
`PERF_REVISION` to the source commit to keep its Git identity in the results. The host needs systemd, Xvfb, a native Secret Service, passwordless
sudo and the repository's Playwright Chromium installation.

```sh
bun run perf:prepare
bun run perf:scenario history-search encrypted
bun run perf:all
```

The scenario names are `open-unlock`, `home`, `history-search`, `agent-search`,
`insights`, `agent-chats`, `writes`, `next-day-backup`, `semantic-search` and
`semantic-update`. Modes are `encrypted` and `unencrypted`.

`next-day-backup` backs up everything after one day of use, written by
`perf/next-day.mjs` beside the everyday sources: 3,000 visits, 20 conversations
that grew, 5 new ones, one with subagents, one Claude project folder deleted.
Its first sample backs up those changes; the warm columns are the same backup
again with nothing changed. A
standalone scenario writes JSON to stdout only after all five samples pass.
`history-search encrypted --wrong-count` exercises its count rejection.

`semantic-search` turns semantic search on with the in-app model as Settings does,
builds browsing history's index and then the conversations' index, and asks two
questions in History and two in Records. Its first sample builds both from nothing;
the warm build columns are a build asked for again with nothing new. The unit has
no network, so `perf/model.mjs` keeps one copy of the model's files under
`/home/boxd/perf-data/models`, fetched once from the address the app uses and checked
against the digests in the app's manifest, and the run copies it into the archive
before the app starts. The app checks the files again before it reads them.

`semantic-update` turns the conversations' index on, builds it from nothing, then
backs up the day `next-day-backup` uses and waits for the update the backend starts
after every backup. Its first sample records the bytes the build, the backup and the
update wrote; the warm columns ask for a build with nothing new and back up again
with nothing changed. The scale tiers skip it, since their `next-day-backup` has
already backed the day up in the archive they share.

Prepare builds the release desktop, worker and fixture generator. It keeps
native sources, baseline archives and working copies under
`/home/boxd/perf-data`. The run copies one baseline before dropping the Linux
file cache. This needs up to one extra archive on a filesystem without
reflinks. Warm reads reuse the running backend. Opening and unlocking restarts
it for every sample. Each warm read loads a fresh document in the same Chromium context, with an empty React query cache.

The measurement unit has four CPUs, 8 GiB of RAM, zero swap, private loopback,
a private D-Bus session and its own GNOME Keyring. The host home directories are masked. The checkout and generated sources have
read-only mounts. Each unit has a new home and an archive under its private XDG paths. The production bundle is served
from disk to Chromium. The native webview receives a static blank page.

The open-unlock samples count the password's key derivation as part of opening.
To time the derivation and the database open apart, or to profile them, build
`cargo build --release -p vault-core --example open-time` and run it on a copy
of a baseline archive with the run's XDG paths; it prints both for each open.
On the four-CPU unit the derivation (Argon2id, 256 MiB, three passes, four
lanes) takes about 0.3 s and the open of the everyday archive 30 to 140 ms.

A completed run writes its table, JSON and traces to
`artifacts/perf/<run>/`. To add a scenario, export an async function from
`perf/scenarios/`, register its name in the driver, coordinator and report,
and use a fixture fact to check each timed result. Arm the page clock before
the action. The finish check waits for the expected content and reports the
last render timestamp before the quiet window.

Bridge totals measure the command POST. For streaming commands the result also
records first and last SSE delivery times from Chromium. Each sample records the
backend tree's RSS, CPU and written-byte counters at 100 ms intervals; the report
lists them per scenario under "Backend per sample", and the history keeps the
peak memory and the bytes written beside the milestones. The trace belongs to
the sample with the longest individual milestone. First-backup milestones use
one clock starting when the two kinds launch, so overlapping durations cannot
be added together.

The everyday fixture uses fixed UTC dates. The range checks derive expected
visit counts from the native databases. Agent prompts are interleaved across
Claude roots, plain Codex rollouts and zstd Codex rollouts. Their native session
IDs identify the expected cards after each archive publishes its reader.

## The long-term record

Each run's summary goes into `perf/history/<host>.jsonl`, one line per run,
committed with the code. Copy the run folder back from the machine, then:

```sh
bun run perf:record artifacts/perf/<run>
bun run perf:compare
```

`perf:compare` puts the newest run beside the one before it and the median of
the last five on the same fixture, and flags a milestone whose cold time moved
past its own run-to-run spread (at least 10 %). It prints the calibration of
both runs instead of scaling by it: the CPU, memory and disk numbers move the
milestones by different amounts. A flag is a reason to run both builds
alternately in one wake, not a verdict.
