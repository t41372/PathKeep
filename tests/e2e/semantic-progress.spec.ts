/**
 * Responsibilities: prove an index update's progress and stop through the normal backup and
 * index controls. The count moves with each batch the service answers, and both screens show
 * it; a pause stops at once while the service holds a request, and publishes what was
 * answered; the update that goes on sends none of that again and takes in a page backed up
 * during the pause.
 * Not responsible for first builds, rebuilds or provider quality (`semantic-index.spec`).
 * Standard browser fixtures supply title changes with new visits; internal archive data is untouched.
 */
import { expect, test, type Page } from '@playwright/test'
import {
  appendChromeVisits,
  retitleChromePage,
} from '../../scripts/fixtures/synthetic-browsers.mjs'
import type { AiQueueStatus, BackupReport } from '../../src/lib/types'
import { addEmbeddingsService } from './support/ai-service'
import { startFakeEmbeddings } from './support/fake-embeddings'
import { backend, fixture } from './support/fixture'
import { progressScopeVisits } from './support/progress-scope'

const queue = () => backend<AiQueueStatus>('load_ai_queue_status')
/** The pieces of the index search reads, through a debug-build command. */
async function piecesOf(providerId: string, model: string) {
  const manifest = await backend<{ pieces: { name: string }[] } | null>(
    'debug_semantic_index_manifest',
    { providerId, model, name: 'current' },
  )
  return manifest?.pieces.map((piece) => piece.name) ?? []
}
/** How many times the service was sent a text with `title`. */
const sent = (inputs: string[], title: string) =>
  inputs.filter((text) => text.includes(title)).length
async function idle() {
  await expect
    .poll(
      async () => {
        const q = await queue()
        return q.queued + q.running
      },
      { timeout: 240_000 },
    )
    .toBe(0)
}
async function backup(page: Page) {
  await page.goto('/#/backup')
  const button = page.getByRole('button', { name: 'Back up now' }).first()
  const completed = page.waitForResponse((response) =>
    response.url().endsWith('/commands/run_backup_now'),
  )
  await button.click()
  const response = await completed
  expect(response.ok()).toBe(true)
  const report = (await response.json()) as BackupReport
  await expect(button).toBeEnabled({ timeout: 120_000 })
  return report
}

test('an update counts each answered batch, pauses at once and sends nothing twice', async ({
  page,
}, info) => {
  test.setTimeout(600_000)
  const service = await startFakeEmbeddings()
  const before = await backend<{
    config: Record<string, unknown> & { ai: unknown }
  }>('app_snapshot')
  const observations: unknown[] = []
  try {
    const { original, updated, afterPause } = progressScopeVisits()
    const chrome = fixture().files['chrome:Default']
    appendChromeVisits(chrome, original)
    const firstBackup = await backup(page)
    expect(firstBackup.run?.newVisits).toBe(original.length)
    observations.push({
      checkpoint: 'original visits backed up',
      report: firstBackup,
    })
    await addEmbeddingsService(page, service.url, 'e2e-embed', 'Progress scope')
    const semantic = page.getByRole('switch', {
      name: 'Semantic search',
      exact: true,
    })
    if (await semantic.isChecked()) {
      await semantic.click()
      await expect(semantic).not.toBeChecked()
    }
    await semantic.click()
    // The build is admitted a moment after the click, so an idle queue right
    // after it proves nothing. Wait for the index itself, then for the queue.
    await expect
      .poll(async () => (await queue()).semanticIndex.chosenComplete, {
        timeout: 240_000,
      })
      .toBe(true)
    await idle()

    const { providerId, model } = (await queue()).semanticIndex.chosen!
    const piecesBefore = await piecesOf(providerId, model)

    // Chrome stores one title per URL. The fixture's append helper alone preserves the old title.
    for (const visit of updated) {
      retitleChromePage(chrome, visit.url, visit.title)
    }
    appendChromeVisits(chrome, updated)
    // The update's first batch is answered; the service holds the second.
    service.holdAfter(1)
    const updateBackup = await backup(page)
    expect(updateBackup.run?.newVisits).toBe(updated.length)
    observations.push({
      checkpoint: 'new observations backed up',
      report: updateBackup,
    })
    await expect
      .poll(() => service.held(), { timeout: 120_000 })
      .toBeGreaterThan(0)
    const answered = updated.filter((visit) =>
      sent(service.inputs, visit.title),
    )
    expect(answered.length, 'one batch was answered').toBe(64)
    // The pages of that batch are counted while the service holds the next
    // one, not when the update ends.
    await expect
      .poll(async () => (await queue()).semanticIndex.build?.done ?? 0, {
        timeout: 30_000,
      })
      .toBeGreaterThanOrEqual(answered.length)
    await page.goto('/#/settings/ai')
    const during = (await queue()).semanticIndex.build!
    expect(during.progress.phase).toBe('changes')
    expect(during.total).not.toBeNull()
    expect(during.total).toBeGreaterThanOrEqual(updated.length)
    expect(during.done).toBeLessThan(during.total!)
    // The service holds its answer, so the count stands still: both screens
    // show that count and a bar at its share of the total, at once, without
    // counting up from zero.
    const number = new Intl.NumberFormat('en-US')
    const counts = `${number.format(during.done)} of ${number.format(during.total!)} pages`
    const percent = String(Math.floor((during.done / during.total!) * 100))
    const bar = page.getByRole('progressbar').first()
    await expect(bar).toHaveAttribute('aria-valuenow', percent)
    await expect(page.getByRole('main')).toContainText(counts)
    const label = await bar.getAttribute('aria-label')
    expect(label).toBeTruthy()
    observations.push({
      checkpoint: 'updated batch',
      queue: await queue(),
      label,
      value: Number(percent),
    })
    await page.screenshot({
      path: info.outputPath('updated-progress.png'),
      fullPage: true,
    })
    await page.goto('/#/tasks')
    const job = page.locator(`[data-job="ai-${during.jobId}"]`)
    await expect(job).toContainText(label!)
    await expect(job).toContainText(counts)
    await expect(job.getByRole('progressbar')).toHaveAttribute(
      'aria-label',
      label!,
    )
    await expect(job.getByRole('progressbar')).toHaveAttribute(
      'aria-valuenow',
      percent,
    )

    await page.goto('/#/settings/ai')
    await page.getByRole('button', { name: 'Pause', exact: true }).click()
    // The service still holds its request: the pause does not wait for it.
    await expect
      .poll(async () => (await queue()).semanticIndex.build?.state, {
        timeout: 15_000,
      })
      .toBe('paused')
    // What was answered is published: search uses it, and nothing of it is
    // sent again.
    expect(
      (await piecesOf(providerId, model)).length,
      'the pause published a piece',
    ).toBe(piecesBefore.length + 1)
    const frozenTotal = (await queue()).semanticIndex.build!.total
    const lateTitle = afterPause[0].title
    appendChromeVisits(chrome, afterPause)
    await backup(page)
    expect((await queue()).semanticIndex.build!.total).toBe(frozenTotal)
    service.release()
    await page.goto('/#/settings/ai')
    await page.getByRole('button', { name: 'Continue', exact: true }).click()
    // The same holds here: the queue can read idle before the paused job is
    // back in it. Wait for that job to finish, then for anything it admits.
    await expect
      .poll(
        async () =>
          (await queue()).recentJobs.find((job) => job.id === during.jobId)
            ?.state,
        { timeout: 240_000 },
      )
      .toBe('succeeded')
    await idle()
    const complete = await queue()
    observations.push({ checkpoint: 'update completed', queue: complete })
    // Every page's new text went to the service once: the batch answered
    // before the pause was not sent again, and the request the pause cut off
    // was sent again whole.
    for (const visit of updated) {
      expect(sent(service.inputs, visit.title), visit.title).toBe(1)
    }
    // An update reads every page changed after the positions it started
    // from, so the page backed up during the pause is in it.
    expect(sent(service.inputs, lateTitle), 'the later page is indexed').toBe(1)
    const status = (
      await backend<{ aiStatus: { state: string } }>('app_snapshot')
    ).aiStatus
    expect(status.state, 'the index is current').toBe('ready')
    observations.push({
      checkpoint: 'the later page is indexed without another backup',
      queue: await queue(),
      status,
    })
  } finally {
    service.release()
    await info.attach('progress scope evidence', {
      body: JSON.stringify(
        { observations, queue: await queue().catch(String) },
        null,
        2,
      ),
      contentType: 'application/json',
    })
    const current = await backend<{ config: Record<string, unknown> }>(
      'app_snapshot',
    )
    await backend('save_config', {
      config: { ...current.config, ai: before.config.ai },
    })
    await service.close()
  }
})
