/** Publish all native sources and their independent expectations together. An interrupted
 * generation leaves the preceding corpus alone and cannot publish a partial fixture. */
import { execFileSync } from 'node:child_process'
import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { mkdtemp, rename, rm, writeFile } from 'node:fs/promises'
import { everydayBrowsers } from '../scripts/fixtures/everyday-browsers.mjs'
import { everydayAgents } from '../scripts/fixtures/everyday-agents.mjs'
import {
  browsingCalendar,
  drillCounts,
  searchFacts,
} from '../scripts/fixtures/everyday-search-facts.mjs'
import { bin, sourcesDir } from './runtime.mjs'

// What perf/tier.sh asked for. Existing sources are kept, so a size changed without a new
// name would measure the old sources under the new sizes: that stops here instead.
const sizes = {
  visits: Number(process.env.PERF_VISITS),
  claudeMb: Number(process.env.PERF_CLAUDE_MB),
  codexMb: Number(process.env.PERF_CODEX_MB),
}
if (existsSync(sourcesDir + '/facts.json')) {
  const { sizes: made } = JSON.parse(readFileSync(sourcesDir + '/facts.json'))
  assert.deepEqual(
    made,
    sizes,
    sourcesDir +
      ' was made with other sizes; give the tier new sources in perf/tier.sh',
  )
} else {
  const staging = await mkdtemp('/work/generate-')
  try {
    // The tier's sizes, from perf/tier.sh.
    const browsing = everydayBrowsers(staging, sizes.visits)
    browsing.queries = searchFacts(staging)
    const rare = browsing.queries.find((q) => q.name === 'rare').newest
    const agent = await everydayAgents(
      staging,
      bin + '/examples/backup_speed',
      sizes,
    )
    const sourceSha256 = execFileSync(
      'bash',
      [
        '-o',
        'pipefail',
        '-c',
        'find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum --zero | sha256sum',
      ],
      { cwd: staging, encoding: 'utf8' },
    ).split(' ')[0]
    const facts = {
      fixtureVersion: 3,
      sourceSha256,
      sizes,
      browsing,
      ...agent,
      calendar: browsingCalendar(staging),
      drills: drillCounts(staging, rare.url),
    }
    await writeFile(staging + '/facts.json', JSON.stringify(facts))
    await rename(staging, sourcesDir)
  } finally {
    await rm(staging, { recursive: true, force: true })
  }
}
