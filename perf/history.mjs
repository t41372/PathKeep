/**
 * The long-term record of the speed runs: one line per run in
 * `perf/history/<host>.jsonl`, committed with the code, so a slowdown can be
 * dated to the change that caused it.
 *
 *   node perf/history.mjs record artifacts/perf/<run>   append that run's summary
 *   node perf/history.mjs compare [host]                newest run against the ones before it
 *
 * Runs are compared only on the same host and fixture, and measured the
 * same way (`method.mjs`; runs recorded before it are method 1). A single run says
 * little: two runs of one build on one machine differ by 20–40 % on the
 * slowest screens, so a change counts only past the noise this history
 * itself shows. To decide whether a build is slower, run it and the
 * reference build alternately in one wake (`performance-tracking.md` §4).
 */
import { appendFileSync, existsSync, mkdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'

const dir = new URL('history/', import.meta.url).pathname
const [command, argument] = process.argv.slice(2)

if (command === 'record') record(argument)
else if (command === 'compare') compare(argument ?? 'pathkeep-perf')
else {
  console.error('usage: history.mjs record <run folder> | compare [host]')
  process.exit(2)
}

function record(folder) {
  const results = JSON.parse(readFileSync(join(folder, 'results.json')))
  const milestones = {}
  for (const [mode, backup] of Object.entries(results.backups))
    // null where a scale tier's first backup failed in that mode (report.mjs).
    for (const [name, ms] of Object.entries(backup?.milestones ?? {}))
      milestones[mode + ' / first backup / ' + name] = { cold: ms }
  for (const scenario of results.scenarios)
    for (const [name, s] of Object.entries(scenario.summary))
      milestones[scenario.mode + ' / ' + scenario.name + ' / ' + name] = {
        cold: s.cold,
        warmMedian: s.warmMedian,
      }
  // Memory and writes, per scenario, in MiB: a change that writes far more is a regression too.
  const backend = {}
  for (const scenario of results.scenarios) {
    const samples = scenario.samples.map((s) => s.backend)
    for (const [field, label] of [
      ['peakRssBytes', 'peak memory MiB'],
      ['writtenBytes', 'written MiB'],
    ]) {
      if (!samples.every((b) => Number.isFinite(b[field]))) continue
      const values = samples.map((b) => b[field] / 1048576)
      backend[scenario.mode + ' / ' + scenario.name + ' / ' + label] = {
        cold: values[0],
        warmMedian: median(values.slice(1)),
      }
    }
  }
  const line = {
    run: results.run,
    revision: results.revision,
    host: results.host,
    fixture: results.fixture.tier + '@' + results.fixture.sourceSha256,
    method: results.method ?? 1,
    calibration: results.calibration,
    failures: results.failures.map((f) => f.mode + ' ' + f.scenario),
    milestones,
    backend,
  }
  mkdirSync(dir, { recursive: true })
  const file = join(dir, results.host + '.jsonl')
  const seen = existsSync(file) ? lines(file) : []
  if (seen.some((old) => old.run === line.run))
    throw new Error(line.run + ' is already in ' + file)
  appendFileSync(file, JSON.stringify(line) + '\n')
  console.log('recorded ' + line.run + ' in ' + file)
}

function compare(host) {
  const all = lines(join(dir, host + '.jsonl'))
  const newest = all.at(-1)
  if (!newest) throw new Error('No runs recorded for ' + host)
  const earlier = all.filter(
    (line) =>
      line !== newest &&
      line.fixture === newest.fixture &&
      (line.method ?? 1) === (newest.method ?? 1),
  )
  if (earlier.length === 0) {
    console.log(
      'Only one run on this fixture measured this way; nothing to compare.',
    )
    return
  }
  const previous = earlier.at(-1)
  console.log('Newest ' + newest.run + ' (' + newest.revision.slice(0, 9) + ')')
  console.log(
    'Previous ' + previous.run + ' (' + previous.revision.slice(0, 9) + ')',
  )
  console.log('Calibration, newest vs previous:')
  for (const [key, value] of Object.entries(newest.calibration))
    console.log('  ' + key + ': ' + value + ' vs ' + previous.calibration[key])
  table(newest, earlier, 'milestones', 'Cold ms', ' SLOWER')
  table(newest, earlier, 'backend', 'Cold MiB (memory, writes)', ' MORE')
  for (const failed of newest.failures) console.log('FAILED ' + failed)
}

function table(newest, earlier, field, title, worse) {
  const rows = []
  for (const [name, now] of Object.entries(newest[field] ?? {})) {
    const history = earlier
      .map((line) => line[field]?.[name]?.cold)
      .filter(Number.isFinite)
    if (history.length === 0) continue
    const last = history.at(-1)
    const recent = median(history.slice(-5))
    // The milestone's own run-to-run spread, never below 10 %.
    const steps = history.slice(1).map((v, i) => Math.abs(v / history[i] - 1))
    const noise = Math.max(0.1, 3 * (median(steps) ?? 0))
    const change = now.cold / recent - 1
    rows.push({ name, now: now.cold, last, recent, change, noise })
  }
  if (rows.length === 0) return
  rows.sort((a, b) => b.change - a.change)
  console.log(
    '\n' +
      title +
      ': newest, previous, median of the last five; flagged past the noise.',
  )
  for (const r of rows) {
    const flag =
      Math.abs(r.change) > r.noise
        ? r.change > 0
          ? worse
          : field === 'milestones'
            ? ' faster'
            : ' less'
        : ''
    console.log(
      [r.name, ms(r.now), ms(r.last), ms(r.recent), pct(r.change) + flag].join(
        ' | ',
      ),
    )
  }
}

function lines(file) {
  return readFileSync(file, 'utf8')
    .split('\n')
    .filter(Boolean)
    .map((line) => JSON.parse(line))
}
function median(values) {
  if (values.length === 0) return undefined
  const s = [...values].sort((a, b) => a - b)
  const mid = s.length >> 1
  return s.length % 2 ? s[mid] : (s[mid - 1] + s[mid]) / 2
}
function ms(v) {
  return v.toFixed(0)
}
function pct(v) {
  return (v > 0 ? '+' : '') + (v * 100).toFixed(1) + '%'
}
