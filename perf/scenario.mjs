/** Runs one named scenario. Only a complete set of validated samples reaches stdout. */
import assert from 'node:assert/strict'
import { readFile, rm, writeFile } from 'node:fs/promises'
import { chromium } from '@playwright/test'
import { serve, desktop, drain, sourcesDir, tier } from './runtime.mjs'
import { clock, installObserver, watchBridge } from './measure.mjs'
import { watchStreams } from './streams.mjs'
import { sampleTree } from './resources.mjs'
import { open, check, firstHome } from './screens.mjs'
import { lastOpen, openSteps } from './open-log.mjs'
import { METHOD } from './method.mjs'

const [name, mode, revision, runId, ...flags] = process.argv.slice(2)
assert.match(
  name,
  /^(open-unlock|home|history-search|agent-search|insights|agent-chats|writes|next-day-backup|semantic-search|semantic-update)$/,
)
assert.match(mode, /^(encrypted|unencrypted)$/)
assert.match(revision, /^[a-f0-9]{64}$/)
assert.match(runId, /^[a-zA-Z0-9-]+$/)
const { default: scenario } = await import('./scenarios/' + name + '.mjs')
const prepared = JSON.parse(
  await readFile('/work/' + revision + '/' + mode + '/prepared.json'),
)
const facts = JSON.parse(await readFile(sourcesDir + '/facts.json'))
const browser = await chromium.launch({ headless: true })
const server = await serve()
const samples = []
const trace = '/work/runs/' + runId + '/' + mode + '-' + name
let result
let slowestSample
let slowest = -1
let app
const context = await browser.newContext({
  viewport: { width: 1480, height: 960 },
  locale: 'en-US',
  timezoneId: 'UTC',
})
await context.addInitScript(
  installObserver,
  name === 'open-unlock'
    ? [
        mode === 'encrypted'
          ? { hash: '', selector: 'input[type=password]' }
          : firstHome,
      ]
    : [],
)

try {
  // Five measured samples, run bare: Playwright's trace slowed the screens heaviest on
  // rendering by 10–28 % (method.mjs). Then two whose numbers are dropped, since each slows
  // the page: one profiled with Chromium's tracing, for where the time went, and one traced
  // by Playwright, for what the scenario did.
  const measuredSamples = 5
  for (let index = 0; index < measuredSamples + 2; index++) {
    const measured = index < measuredSamples
    const profiled = index === measuredSamples
    const traced = index === measuredSamples + 1
    if (traced)
      await context.tracing.start({ screenshots: true, snapshots: true })
    // A fresh document discards React Query's cache while the backend and OS stay warm.
    const page = await context.newPage()
    if (profiled) await browser.startTracing(page, { screenshots: true })
    page.setDefaultTimeout(180_000)
    const listeners = new AbortController()
    const streams = await watchStreams(page, listeners.signal)
    const bridge = watchBridge(page, listeners.signal)
    const restarted = !app
    if (restarted) app = await desktop('/work/active', sampleTree)
    const resources = restarted ? app.startupResources : sampleTree(app.pid)
    const openBefore = await lastOpen('/work/active')
    try {
      if (name !== 'open-unlock') {
        await open(page, 'browsing/history', mode)
        await check(
          page
            .getByRole('listbox', { name: 'History timeline' })
            .getByRole('option')
            .first(),
        ).toBeVisible()
      }
      const intervals = {}
      const milestones = {}
      const observations = {}
      await scenario({
        page,
        mode,
        app,
        prepared,
        facts,
        milestones,
        observations,
        signal: listeners.signal,
        bridge,
        clock: clock(page, milestones, intervals),
        wrongCount: flags.includes('--wrong-count'),
      })
      const tasks = await page.evaluate(() =>
        window.perfClock.longTasks.map((t) => t[1]),
      )
      if (profiled) {
        await writeFile(trace + '.profile.json', await browser.stopTracing())
        continue
      }
      if (traced) {
        await context.tracing.stop({ path: trace + '.zip' })
        continue
      }
      const openAfter = await lastOpen('/work/active')
      const sample = {
        milestones,
        observations,
        intervals,
        ...bridge,
        streams: await streams(),
        backend: {
          ...resources(),
          ...(openAfter !== openBefore && { open: openSteps(openAfter) }),
        },
        mainThread: {
          longestMs: Math.max(0, ...tasks),
          totalMs: tasks.reduce((a, b) => a + b, 0),
        },
      }
      samples.push(sample)
      const score = Math.max(...Object.values(milestones))
      if (score > slowest) {
        slowest = score
        slowestSample = index
      }
    } catch (error) {
      if (profiled) await browser.stopTracing()
      else if (traced)
        await context.tracing.stop({ path: trace + '.failed.zip' })
      else {
        // What the screen showed when a measured sample failed, without tracing every sample.
        await page
          .screenshot({ path: trace + '.failed.png', fullPage: true })
          .catch(() => undefined)
        await writeFile(trace + '.failed.html', await page.content()).catch(
          () => undefined,
        )
      }
      throw error
    } finally {
      resources()
      listeners.abort()
      // The extra samples end with `continue`, past the cleanup below.
      if (!measured) {
        await page.close()
        await drain(app.pid)
        if (name === 'open-unlock') {
          await app.close()
          app = null
        }
      }
    }
    await page.close()
    await drain(app.pid)
    if (name === 'open-unlock') {
      await app.close()
      app = null
    }
  }
  const summary = {}
  for (const [key, cold] of Object.entries(samples[0].milestones)) {
    const warm = samples
      .slice(1)
      .map((s) => s.milestones[key])
      .sort((a, b) => a - b)
    assert.ok(warm.every(Number.isFinite))
    summary[key] = {
      cold,
      warmMedian: (warm[1] + warm[2]) / 2,
      warmSlowest: warm[3],
    }
  }
  result = {
    schemaVersion: 1,
    method: METHOD,
    buildId: revision,
    sourceRevision: prepared.sourceRevision,
    tier,
    sourceSha256: facts.sourceSha256,
    chromiumVersion: browser.version(),
    name,
    mode,
    summary,
    samples,
    slowestSample,
    osCacheDropped: flags.includes('--dropped-cache'),
  }
} catch (error) {
  await rm(trace + '.zip', { force: true })
  await rm(trace + '.profile.json', { force: true })
  throw error
} finally {
  await app?.close()
  await context.close()
  await browser.close()
  server.close()
}
process.stdout.write(JSON.stringify(result) + '\n')
