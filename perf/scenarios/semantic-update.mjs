/**
 * The conversations' semantic index through a day of use. Settings › Agent conversations turns
 * it on and the first build reads every conversation; then the day's conversations are backed
 * up (`perf/next-day.mjs`, the day `next-day-backup` uses), and the backend brings the index up
 * to date after the backup, as it does after every backup. The build, the backup and the update
 * each record the bytes the backend wrote meanwhile; the update's can include the
 * conversations' search index catching up beside it, which is the same work in every build.
 *
 * The first sample builds from nothing and updates after the day; the four after it ask for a
 * build with nothing new and back up again with nothing changed, so the warm columns are those
 * checks. The model's files are in the archive before the app starts, as for `semantic-search`.
 * The scale tiers skip it: they back the day up in place in `next-day-backup` first.
 */
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { devIpcUrl, drain, invoke, sourcesDir, until } from '../runtime.mjs'
import { treeWritten } from '../resources.mjs'

const MODEL = 'static-in-app'
const ACTIVE = ['running', 'paused', 'cancelling']
const BUILD_TIMEOUT = 7_200_000

/**
 * Settings › AI picks the in-app model for semantic search and checks its files. The
 * conversations' index uses the model chosen there; browsing history's index is not built.
 */
async function chooseModel() {
  const { config } = await invoke('app_snapshot')
  if (config.ai.semanticIndexEnabled && config.ai.embeddingProviderId === MODEL)
    return
  await invoke('save_config', {
    config: {
      ...config,
      ai: {
        ...config.ai,
        enabled: true,
        semanticIndexEnabled: true,
        embeddingProviderId: MODEL,
      },
    },
  })
  // The check reports its end on the event stream only, so it listens before it starts.
  const listening = new AbortController()
  const response = await fetch(devIpcUrl + '/events', {
    signal: listening.signal,
  })
  assert.ok(response.ok)
  try {
    const { transferId } = await invoke('download_static_embedding_model')
    const reader = response.body
      .pipeThrough(new TextDecoderStream())
      .getReader()
    let pending = ''
    for (;;) {
      const { value, done } = await reader.read()
      assert.ok(!done, 'the event stream ended before the model check did')
      pending += value
      const blocks = pending.split('\n\n')
      pending = blocks.pop()
      for (const block of blocks) {
        const field = (name) =>
          block
            .split('\n')
            .find((line) => line.startsWith(name + ':'))
            ?.slice(name.length + 1)
            .trim()
        if (field('event') !== 'pathkeep://model-download-progress') continue
        const event = JSON.parse(field('data'))
        if (event.transferId !== transferId) continue
        if (event.kind === 'done') return
        assert.ok(
          !['error', 'cancelled'].includes(event.kind),
          JSON.stringify(event),
        )
      }
    }
  } finally {
    listening.abort()
  }
}

/** The index once no build runs and it covers what the archive holds. */
function settled(what) {
  return until(
    what,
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
}

export default async function run({ app, prepared, milestones, observations }) {
  const day = JSON.parse(await readFile(sourcesDir + '/next-day.json'))
  const roots = async () =>
    Number(
      (await invoke('get_agent_overview', { request: { purpose: 'backup' } }))
        .roots,
    )
  const changed = (await roots()) === prepared.agent.roots
  const index = (status) => ({
    passages: status.serving.passages,
    vectors: status.serving.vectors,
    reusedVectors: status.serving.reusedVectors ?? null,
    keptBytes: status.keptBytes,
  })

  await chooseModel()
  let start = performance.now()
  let before = treeWritten(app.pid)
  const prefs = await invoke('get_agent_viewer_preferences', { request: {} })
  if (!prefs.buildSemanticIndex)
    await invoke('set_agent_viewer_preferences', {
      request: { buildSemanticIndex: true },
    })
  else
    await invoke('control_agent_semantic_index', {
      request: { action: 'build' },
    })
  const built = await settled('the conversations’ semantic index')
  milestones['Agent index built'] = performance.now() - start
  observations.build = {
    ...index(built),
    writtenBytes: treeWritten(app.pid) - before,
  }

  start = performance.now()
  before = treeWritten(app.pid)
  const result = await invoke('start_backup', {
    request: {
      scope: { type: 'kind', kind: 'agent-history' },
      requestId: crypto.randomUUID(),
      shared: false,
    },
  })
  const started = result.kinds.find((k) => k.kind === 'agent-history')
  assert.equal(started?.decision, 'started', JSON.stringify(result))
  await until(
    'Agent backup',
    async () => {
      const run = await invoke('get_archive_run', {
        request: { runRef: started.runRef },
      })
      if (run.result === 'running') return false
      assert.equal(run.result, 'success', JSON.stringify(run))
      return true
    },
    3_600_000,
    250,
  )
  milestones['Agent backup complete'] = performance.now() - start
  const backedUp = treeWritten(app.pid)
  const updated = await settled('the index after the backup')
  milestones['Agent index updated'] = performance.now() - start
  const after = treeWritten(app.pid)
  await drain(app.pid)
  milestones['background work complete'] = performance.now() - start

  // The deleted folder's conversations stay in the archive.
  assert.equal(
    await roots(),
    prepared.agent.roots + day.newConversations + day.subagentConversations,
  )
  // A day of use publishes a new index; a backup with nothing changed leaves it as it was.
  assert.equal(
    updated.serving.generation !== built.serving.generation,
    changed,
    JSON.stringify({ built: built.serving, updated: updated.serving }),
  )
  observations.changes = changed ? 'one day of use' : 'nothing changed'
  observations.backup = { writtenBytes: backedUp - before }
  observations.update = { ...index(updated), writtenBytes: after - backedUp }
}
