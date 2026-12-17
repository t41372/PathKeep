/** Turns validated samples into one portable JSON record and a Markdown milestone table. */
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { basename, join } from 'node:path'
import { hostname } from 'node:os'
import { METHOD } from './method.mjs'

const [folder, baselines, revision] = process.argv.slice(2)
const read = (file) => JSON.parse(readFileSync(file))
const modes = ['encrypted', 'unencrypted']
// The ones run.sh ran: a scale tier skips some.
const scenarios = process.env.PERF_SCENARIOS.split(' ')
// A scale tier whose first backup failed in one mode has no record for it (run.sh).
const prepared = (mode) => join(baselines, mode, 'prepared.json')
const backups = Object.fromEntries(
  modes.map((mode) => [
    mode,
    existsSync(prepared(mode)) ? read(prepared(mode)) : null,
  ]),
)
// run.sh exports the tier from perf/tier.sh.
const facts = read(
  join(baselines, '..', process.env.PERF_SOURCES, 'facts.json'),
)
const { planted, ...agentFiles } = facts.inventory
const days = Object.keys(facts.calendar).sort()
const results = {
  schemaVersion: 1,
  // Every scenario of a run is measured one way (method.mjs); checked as each is read.
  method: METHOD,
  run: basename(folder),
  host: hostname(),
  fixture: {
    tier: process.env.PERF_TIER,
    version: facts.fixtureVersion,
    sourceSha256: facts.sourceSha256,
    visits: facts.browsing.visits,
    pages: facts.browsing.pages,
    firstDay: days[0],
    lastDay: days.at(-1),
    agentFiles,
    markedConversations: planted.length,
  },
  revision,
  calibration: read(join(folder, 'calibration.json')),
  limits: read(join(folder, 'limits.json')),
  backups,
  scenarios: [],
  failures: [],
}
const rows = new Map()
const resources = new Map()
// What the desktop and its workers used in each sample (resources.mjs).
const measures = [
  ['peakRssBytes', 'peak memory (MiB)', 1 / 1048576],
  ['cpuSeconds', 'CPU (s)', 1],
  ['writtenBytes', 'written (MiB)', 1 / 1048576],
]
for (const mode of modes) {
  if (!backups[mode]) {
    results.failures.push({ mode, scenario: 'first backup' })
    continue
  }
  for (const [name, ms] of Object.entries(backups[mode].milestones))
    add('First backup (bridge-driven) / ' + name, mode, [ms])
  for (const scenario of scenarios) {
    const stem = mode + '-' + scenario
    if (!existsSync(join(folder, stem + '.json'))) {
      results.failures.push({ mode, scenario, log: stem + '.log' })
      continue
    }
    const result = read(join(folder, stem + '.json'))
    if ((result.method ?? 1) !== METHOD)
      throw new Error(stem + ' was measured by method ' + (result.method ?? 1))
    results.scenarios.push(result)
    for (const [key, s] of Object.entries(result.summary))
      add(scenario + ' / ' + key, mode, [s.cold, s.warmMedian, s.warmSlowest])
    const backend = result.samples.map((s) => s.backend)
    for (const [field, label, scale] of measures) {
      if (
        backend.length !== 5 ||
        !backend.every((b) => Number.isFinite(b[field]))
      )
        continue
      const values = backend.map((b) => b[field] * scale)
      const warm = values.slice(1).sort((a, b) => a - b)
      if (!resources.has(scenario + ' / ' + label))
        resources.set(scenario + ' / ' + label, {})
      resources.get(scenario + ' / ' + label)[mode] = [
        values[0],
        (warm[1] + warm[2]) / 2,
        warm[3],
      ]
    }
    // The backend's own split of each open (open-log.mjs), where the samples opened the archive.
    const opens = result.samples.map((s) => s.backend.open)
    if (opens.length === 5 && opens.every(Boolean))
      for (const step of Object.keys(opens[0])) {
        const warm = opens
          .slice(1)
          .map((o) => o[step])
          .sort((a, b) => a - b)
        add(scenario + ' / backend open: ' + step, mode, [
          opens[0][step],
          (warm[1] + warm[2]) / 2,
          warm[3],
        ])
      }
  }
}
function add(label, mode, values) {
  if (!rows.has(label)) rows.set(label, {})
  rows.get(label)[mode] = values
}
const lines = [
  '# Everyday archive',
  '',
  'Milliseconds. Warm columns show the median and slowest of four samples.',
  '',
  '| Milestone | Encrypted cold | Warm median | Warm slowest | Unencrypted cold | Warm median | Warm slowest |',
  '| --- | ---: | ---: | ---: | ---: | ---: | ---: |',
]
for (const [label, entry] of rows) {
  const cells = modes.flatMap((mode) =>
    [0, 1, 2].map((i) => entry[mode]?.[i]?.toFixed(1) ?? '—'),
  )
  lines.push('| ' + [label, ...cells].join(' | ') + ' |')
}
lines.push(
  '',
  '# Backend per sample',
  '',
  'What the desktop and its workers used: peak resident memory, CPU time and bytes sent to storage. Warm columns show the median and slowest of four samples.',
  '',
  '| Scenario / measure | Encrypted cold | Warm median | Warm slowest | Unencrypted cold | Warm median | Warm slowest |',
  '| --- | ---: | ---: | ---: | ---: | ---: | ---: |',
)
for (const [label, entry] of resources) {
  const cells = modes.flatMap((mode) =>
    [0, 1, 2].map((i) => entry[mode]?.[i]?.toFixed(1) ?? '—'),
  )
  lines.push('| ' + [label, ...cells].join(' | ') + ' |')
}
writeFileSync(
  join(folder, 'results.json'),
  JSON.stringify(results, null, 2) + '\n',
)
for (const { mode, scenario, log } of results.failures)
  lines.push(
    '',
    mode + ' ' + scenario + ' failed validation. [Diagnostic log](' + log + ')',
  )
writeFileSync(join(folder, 'report.md'), lines.join('\n') + '\n')
