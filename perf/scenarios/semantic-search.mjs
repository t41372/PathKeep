/**
 * Semantic search with the in-app model, turned on as Settings does it: browsing history's
 * index (Settings › AI › Semantic search), then the conversations' index (Settings › Agent
 * conversations), each timed from the request to the index the searches read, with the
 * bytes the backend wrote for it. Then two questions in History and two in Records, from
 * the address that asks them to the first result and to the settled screen.
 *
 * The first sample builds both indexes from nothing; the four after it ask for a build again
 * with nothing new, so the warm build columns are that check. The model's files are in the
 * archive before the app starts (`perf/model.mjs`, copied by `run.sh`): the unit has no network,
 * and a download's time is the user's connection, not PathKeep. The app still checks them
 * against their pinned digests before it reads them, as it does after a download.
 */
import assert from 'node:assert/strict'
import { check, go } from '../screens.mjs'
import { invoke, until } from '../runtime.mjs'
import { treeWritten } from '../resources.mjs'

const MODEL = 'static-in-app'
const ACTIVE = ['running', 'paused', 'cancelling']
const BUILD_TIMEOUT = 7_200_000

/** History: one question whose words some titles hold, one only meaning can answer. */
const historyQuestions = [
  {
    name: 'history words',
    query: 'webassembly field journal',
    // Its pages match by words and by meaning, so they lead the merged ranking.
    first: (text) => assert.match(text, /webassembly field journal/),
  },
  { name: 'history meaning', query: 'weather forecast in Taipei' },
]

/** Records: 840 marked prompts are exactly this word, so their vectors are the question's. */
const agentQuestions = [
  { name: 'Agent planted', query: 'orbitledger', planted: true },
  { name: 'Agent meaning', query: 'why does the build fail on this machine' },
]

export default async function run(ctx) {
  const { page, milestones, observations } = ctx
  await buildBrowsing(ctx.app.pid, milestones, observations)
  await buildAgent(ctx.app.pid, milestones, observations)

  const rows = page
    .getByRole('listbox', { name: 'History results' })
    .getByRole('option')
  // Every visit the archive holds now: a scale tier's next-day backup adds its day in place.
  const { totalVisits } = await invoke('load_dashboard_snapshot')
  for (const q of historyQuestions) {
    await go(page, 'browsing/history')
    await check(
      page.getByRole('listbox', { name: 'History timeline' }),
    ).toBeVisible()
    // While a new search runs, History keeps the last semantic results on screen, dimmed
    // and marked busy (ux-principles.md); the first row counts once the list is not busy.
    await ctx.clock.arm('hashchange', [
      {
        hash: '#/browsing/history',
        selector:
          '[aria-label="History results"]:not([aria-busy]) [role=option]',
      },
    ])
    await go(
      page,
      'browsing/history?' +
        new URLSearchParams({ q: q.query, mode: 'semantic' }),
    )
    const rendered = await ctx.clock.finish(
      q.name + ' settled',
      async () => {
        await check(page.getByText(/^[\d,]+ pages? · Semantic$/)).toBeVisible()
        // The note names the index that answered: every visit, the in-app model's.
        await check(
          page.getByText(/^Semantic search with the in-app static model \(/),
        ).toContainText(totalVisits.toLocaleString('en-US') + ' visits indexed')
        await check(
          page.getByText('These are full-text results instead.'),
        ).toHaveCount(0)
        await check(rows.first()).toBeVisible()
      },
      q.name + ' first row',
    )
    q.first?.(rendered.value)
    observations[q.name] = { first: rendered.value.slice(0, 160) }
  }

  const planted = ctx.prepared.agent.planted
  for (const q of agentQuestions) {
    await go(page, 'agent/chats')
    await check(page.locator('[data-chat-id]').first()).toBeVisible()
    await ctx.clock.arm('hashchange', [
      { hash: '#/agent/chats', selector: '[data-passage]' },
    ])
    await go(
      page,
      'agent/chats?' + new URLSearchParams({ q: q.query, mode: 'semantic' }),
    )
    const rendered = await ctx.clock.finish(
      q.name + ' settled',
      async () => {
        // The archive holds far more than a page of passages, so the first page is full.
        await check(page.locator('[data-search-status]')).toHaveText(
          '100 passages, closest first · more load as you scroll',
        )
        await check(
          page.getByText(
            /^Semantic search with the in-app static model, built /,
          ),
        ).toBeVisible()
        if (!q.planted) return
        const keys = await page
          .locator('[data-passage]')
          .evaluateAll((rows) => rows.map((row) => row.dataset.passage))
        assert.ok(keys.length > 0)
        for (const key of keys)
          assert.ok(
            planted.some((id) => key.startsWith(id + '/')),
            q.query + ': ' + key + ' is not a marked conversation',
          )
      },
      q.name + ' first passage',
    )
    observations[q.name] = { first: rendered.value.slice(0, 160) }
  }
}

/** Settings › AI turns semantic search on: the model check, then a build of what the index lacks. */
async function buildBrowsing(pid, milestones, observations) {
  const { config } = await invoke('app_snapshot')
  if (!config.ai.semanticIndexEnabled)
    await invoke('save_config', {
      config: {
        ...config,
        ai: {
          ...config.ai,
          enabled: true,
          semanticIndexEnabled: true,
          embeddingProviderId: MODEL,
          autoIndexAfterBackup: true,
        },
      },
    })
  const start = performance.now()
  const before = treeWritten(pid)
  const { transferId } = await invoke('download_static_embedding_model')
  // The build waits for the check of the model's files to finish.
  await until(
    'the model check',
    async () => {
      try {
        await invoke('build_ai_index', {
          request: {
            providerId: MODEL,
            transferId,
            fullRebuild: false,
            clearOnly: false,
            scope: 'incremental',
          },
        })
        return true
      } catch (error) {
        if (String(error.message).includes('model transfer has not finished'))
          return false
        throw error
      }
    },
    600_000,
    100,
  )
  const status = await until(
    'browsing history’s semantic index',
    async () => {
      const s = await invoke('load_ai_queue_status')
      assert.equal(s.failed, 0, JSON.stringify(s.recentJobs))
      const build = s.semanticIndex.build
      if (build?.pausedBy)
        throw new Error(
          'Build paused: ' + (build.pauseMessage ?? build.pausedBy),
        )
      return (
        s.semanticIndex.chosenComplete &&
        s.indexQueued === 0 &&
        s.indexRunning === 0 &&
        s
      )
    },
    BUILD_TIMEOUT,
    250,
  )
  milestones['browsing index built'] = performance.now() - start
  assert.deepEqual(status.semanticIndex.serving, {
    providerId: MODEL,
    model: status.semanticIndex.chosen.model,
  })
  observations.browsingIndex = {
    ...status.semanticIndex.chosen,
    writtenBytes: treeWritten(pid) - before,
  }
}

/** Settings › Agent conversations: the switch starts the first build, Build index the later ones. */
async function buildAgent(pid, milestones, observations) {
  const prefs = await invoke('get_agent_viewer_preferences', { request: {} })
  const start = performance.now()
  const before = treeWritten(pid)
  if (!prefs.buildSemanticIndex)
    await invoke('set_agent_viewer_preferences', {
      request: { buildSemanticIndex: true },
    })
  else
    await invoke('control_agent_semantic_index', {
      request: { action: 'build' },
    })
  const status = await until(
    'the conversations’ semantic index',
    async () => {
      const now = await invoke('get_agent_semantic_index', { request: {} })
      if (now.reason) throw new Error('No Agent index: ' + now.reason)
      if (now.job?.state === 'failed')
        throw new Error('Agent index failed: ' + now.job.error)
      return (
        now.enabled &&
        now.serving !== null &&
        now.stale === false &&
        !ACTIVE.includes(now.job?.state ?? '') &&
        now
      )
    },
    BUILD_TIMEOUT,
    250,
  )
  milestones['Agent index built'] = performance.now() - start
  observations.agentIndex = {
    model: status.serving.model,
    passages: status.serving.passages,
    vectors: status.serving.vectors,
    keptBytes: status.keptBytes,
    writtenBytes: treeWritten(pid) - before,
  }
}
