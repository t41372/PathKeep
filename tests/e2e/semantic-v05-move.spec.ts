/**
 * Responsibilities: prove the upgrade from v0.5's index of visits as a person
 * with updates after backups off meets it (option 甲 in §9 of
 * `semantic-index-incremental-tradeoff.md`). On the first open after the
 * upgrade nothing is sent; Settings says this version keeps the index a
 * different way and that Build index moves the old one over, instead of "no
 * index yet". The build sends the service only the text the old index lacks,
 * search finds a moved page by its vector, and v0.5's files are gone once the
 * index is complete.
 * Not responsible for: the move's rules per url row
 * (`page_vectors/visits_tests.rs`), or when the opening asks for the move with
 * updates on (`ai_queue/index_control_tests.rs`).
 *
 * v0.5's index is planted through two debug-build commands: the texts a first
 * build sends, each with the key v0.5 gave its content, and v0.5's vector file
 * with the ledger row v0.5 left. The vectors are the ones the service on this
 * computer gives those texts (`support/fake-embeddings.ts`), so a moved page is
 * found as if the service had been asked. The app is killed and started again
 * for the first open (`support/app.ts`).
 */
import { existsSync } from 'node:fs'
import { expect, test } from '@playwright/test'
import type { AiQueueStatus } from '../../src/lib/types'
import { addEmbeddingsService } from './support/ai-service'
import { killAndRestartApp, unlockIfLocked } from './support/app'
import {
  fakeEmbeddingVector,
  startFakeEmbeddings,
} from './support/fake-embeddings'
import { backend } from './support/fixture'

const MODEL = 'e2e-embed-v05'
const DIMENSIONS = 64
/** A fixture page the test finds by meaning once its vector was moved. */
const RUN_URL = 'https://www.strava.com/activities/1001'
const RUN_TITLE = 'Strava · Afternoon run'

const queue = () => backend<AiQueueStatus>('load_ai_queue_status')
const snapshot = () =>
  backend<{
    config: Record<string, unknown> & { ai: Record<string, unknown> }
  }>('app_snapshot')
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
/** Why search listed `url` for `words`: `semantic` or `lexical+semantic` means the index found it. */
async function matchedByMeaning(words: string, url: string) {
  const { items } = await backend<{
    items: { url: string; matchReason: string }[]
  }>('search_ai_history', { request: { query: words, limit: 20 } })
  return items.find((item) => item.url === url)?.matchReason ?? 'not found'
}

test('an index v0.5 kept is moved by Build index, and only the text it lacks is sent', async ({
  page,
}) => {
  test.setTimeout(600_000)
  const service = await startFakeEmbeddings({
    dimensions: DIMENSIONS,
    models: [
      {
        id: MODEL,
        type: 'embeddings',
        state: 'loaded',
        max_context_length: 2048,
        loaded_context_length: 2048,
      },
    ],
  })
  const before = await snapshot()
  try {
    await idle()
    await addEmbeddingsService(page, service.url, MODEL, 'E2E v0.5 index')
    // Saved as an archive upgraded from v0.5 has it: semantic search on, no
    // updates after backups. The switch would start a build at once.
    const { config } = await snapshot()
    await backend('save_config', {
      config: {
        ...config,
        ai: {
          ...config.ai,
          enabled: true,
          semanticIndexEnabled: true,
          autoIndexAfterBackup: false,
        },
      },
    })
    await idle()
    const chosen = (await queue()).semanticIndex.chosen!
    expect(chosen.model).toBe(MODEL)
    expect(service.requests(), 'adding the service sends no text').toBe(0)

    const texts = await backend<{ key: string; text: string }[]>(
      'debug_semantic_index_v05_texts',
      { model: MODEL },
    )
    const keys = new Map<string, number>()
    for (const row of texts) keys.set(row.key, (keys.get(row.key) ?? 0) + 1)
    // v0.5 never embedded one page (it changed after v0.5's last update): a
    // content of its own, so no other url row copies its vector.
    const lacking = texts.find(
      (row) =>
        keys.get(row.key) === 1 &&
        !row.text.startsWith(RUN_TITLE) &&
        texts.filter((other) => other.text === row.text).length === 1,
    )!
    expect(lacking, 'a url row with a content of its own').toBeDefined()
    const planted = texts.filter((row) => row.key !== lacking.key)
    expect(
      planted.some((row) => row.text.startsWith(RUN_TITLE)),
      'the run page is in the old index',
    ).toBe(true)
    const folder = await backend<string>('debug_semantic_index_plant_v05', {
      providerId: chosen.providerId,
      model: MODEL,
      records: planted.map((row) => ({
        key: row.key,
        vector: fakeEmbeddingVector(row.text, DIMENSIONS),
      })),
    })
    expect(existsSync(folder)).toBe(true)

    // The first open after the upgrade moves nothing on its own.
    await killAndRestartApp()
    // Loaded again: until then the page still shows the killed app, unlocked.
    await page.goto('/#/settings/ai')
    await page.reload()
    await unlockIfLocked(page)
    const moveNote = page.getByText(
      'This version keeps the semantic index a different way. Choose Build index to move the old index over; the texts it already has are not sent to the embeddings service again.',
    )
    await expect(moveNote).toBeVisible({ timeout: 60_000 })
    await expect(page.getByText(/has no index yet/)).toHaveCount(0)
    await idle()
    expect(service.requests(), 'the opening sends nothing').toBe(0)

    await page.getByRole('button', { name: 'Build index', exact: true }).click()
    await expect
      .poll(async () => (await queue()).semanticIndex.chosenComplete, {
        timeout: 240_000,
      })
      .toBe(true)
    await idle()
    const sent = new Map<string, number>()
    for (const text of service.inputs) sent.set(text, (sent.get(text) ?? 0) + 1)
    expect(
      planted.filter((row) => sent.has(row.text)).map((row) => row.text),
      'no text the old index had is sent again',
    ).toEqual([])
    expect(sent.get(lacking.text), 'the text it lacked, once').toBe(1)
    await expect.poll(() => existsSync(folder), { timeout: 60_000 }).toBe(false)
    await expect(moveNote).toHaveCount(0)
    expect(['semantic', 'lexical+semantic']).toContain(
      await matchedByMeaning('afternoon run strava', RUN_URL),
    )
  } finally {
    const { config } = await snapshot()
    await backend('save_config', {
      config: { ...config, ai: before.config.ai },
    })
    await service.close()
  }
})
