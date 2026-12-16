/**
 * Back up everything after one day of use (`perf/next-day.mjs`), as the
 * rail's "Back up everything now" does: browsing history through the backup
 * runner and Agent conversations through `start_backup`, both at once.
 * The first sample backs up the day's changes; the four after it back up
 * again with nothing changed, so the warm columns are the no-change backup.
 */
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { drain, invoke, sourcesDir, until } from '../runtime.mjs'

export default async function run({ app, prepared, milestones, observations }) {
  const day = JSON.parse(await readFile(sourcesDir + '/next-day.json'))
  const roots = async () =>
    Number(
      (await invoke('get_agent_overview', { request: { purpose: 'backup' } }))
        .roots,
    )
  const changed = (await roots()) === prepared.agent.roots
  const start = performance.now()
  const mark = (name) => {
    milestones[name] = performance.now() - start
  }
  const browsing = invoke('run_backup_now', { dueOnly: false }).then(
    (report) => {
      mark('browsing backup complete')
      return report
    },
  )
  const agent = (async () => {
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
    mark('Agent backup complete')
  })()
  const [report] = await Promise.all([browsing, agent])
  await drain(app.pid)
  mark('background work complete')
  assert.equal(report.run.newVisits, changed ? day.visits : 0)
  // The deleted folder's conversations stay in the archive.
  assert.equal(
    await roots(),
    prepared.agent.roots + day.newConversations + day.subagentConversations,
  )
  observations.changes = changed ? 'one day of use' : 'nothing changed'
}
