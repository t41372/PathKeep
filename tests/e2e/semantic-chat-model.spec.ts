/**
 * Semantic search set to a model LM Studio runs as a chat model. LM Studio
 * 0.4.31 lists an MLX build of an embedding model that way (`type: "llm"`),
 * and the person types its name, since the list beside the field offers
 * embedding models only. Asked for embeddings of it, or of a model it doesn't
 * have, LM Studio answers HTTP 400 that no models are loaded.
 *
 * Proves, in Settings › AI with semantic search on:
 * - Saving says LM Studio treats the model as a chat model and what to do,
 *   where it used to say the service answers and has it: the model is in the
 *   service's list, just not as an embedding model.
 * - Test connection says the same, not "Could not connect" with the
 *   service's own error.
 * - A model the service doesn't have gets the same 400; saving and Test
 *   connection say there is no model of that name, without "Could not
 *   connect".
 * - Build index on the chat model stops, and Settings says why and what to
 *   do, without the service's words. From then on the build asks the chat
 *   model nothing more, through the steps that follow.
 * - The background tasks page, opened from Settings › Schedule and background
 *   work, lists that build with a note that says why it is paused and where
 *   to fix it, not the service's words or that it "could not run the model".
 * - Edit, the embedding model chosen from the list, Save: Test connection
 *   connects.
 *
 * The service runs on this computer (`support/fake-embeddings.ts`) and
 * answers like LM Studio 0.4.31: its models with their kinds, and that 400 for
 * a model it doesn't list as an embedding model. Semantic search is turned on
 * in the saved settings before the screen opens: its switch, with the in-app
 * model chosen, would download that model. Runs in `change`; puts the AI
 * settings back and cancels the build it started.
 */
import { expect, test, type Locator, type Page } from '@playwright/test'
import type { AppConfig, AppSnapshot } from '../../src/lib/types'
import { unlockIfLocked } from './support/app'
import { indexBuildsAfter, newestJob, queue } from './support/builtin-model'
import { startFakeEmbeddings } from './support/fake-embeddings'
import { backend } from './support/fixture'

const NAME = 'E2E LM Studio embeddings'
/** Listed by LM Studio as a chat model (`llm`), and loaded. */
const CHAT = 'e2e-chat-embed'
/** Listed as an embedding model, not loaded. */
const EMBED = 'e2e-embed'
/** Not listed at all. */
const GONE = 'e2e-gone'

const CHAT_SAVED = `${NAME} treats ${CHAT} as a chat model, so it can’t build the index. Press Edit and choose an embedding model from the list.`
const CHAT_PAUSED = `${NAME} treats ${CHAT} as a chat model, so building the index is paused. Press Edit and choose an embedding model from the list.`
const GONE_SAVED = `${NAME} answers, but has no model called ${GONE}. Check the model name.`
const GONE_TESTED = `The service has no model called ${GONE}. Check the model name.`
const BUILD_NOTE = `Paused because the service treats ${CHAT} as a chat model. Choose an embedding model in Settings › AI.`

/**
 * What Settings showed the person instead: the failure, the service's error
 * and LM Studio's own words. None of it may be on the page.
 */
const SERVICE_WORDS = [
  'Could not connect',
  'embedding service unavailable',
  'status 400',
  'No models loaded',
]

const loadConfig = async () =>
  (await backend<AppSnapshot>('app_snapshot')).config

async function expectNoServiceWords(page: Page) {
  for (const words of SERVICE_WORDS)
    await expect(page.getByText(words), `no “${words}”`).toHaveCount(0)
}

/** Presses semantic search's Test connection and waits until its answer is on screen. */
async function testConnection(page: Page) {
  const answered = page.waitForResponse((response) =>
    response.url().endsWith('/commands/test_ai_provider_connection'),
  )
  // The semantic search row's service, not the assistant's below it.
  await page
    .getByRole('button', { name: 'Test connection', exact: true })
    .first()
    .click()
  await answered
  // The button says it is testing until the answer shows.
  await expect(page.getByRole('button', { name: 'Testing…' })).toHaveCount(0)
}

/** Edit on semantic search's service, `change` in its dialog, Save. */
async function editService(
  page: Page,
  change: (dialog: Locator) => Promise<void>,
) {
  await page.getByRole('button', { name: 'Edit', exact: true }).first().click()
  const dialog = page.getByRole('dialog', { name: `Edit ${NAME}` })
  await change(dialog)
  await dialog.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(dialog).toBeHidden()
}

test('Settings says plainly when LM Studio treats the model as a chat model or has no such model, from saving to building, and a model from its list connects', async ({
  page,
}, testInfo) => {
  test.setTimeout(300_000)
  const service = await startFakeEmbeddings({
    models: [
      {
        id: CHAT,
        type: 'llm',
        state: 'loaded',
        max_context_length: 32_768,
        loaded_context_length: 4096,
      },
      {
        id: EMBED,
        type: 'embeddings',
        state: 'not-loaded',
        max_context_length: 2048,
      },
    ],
  })
  const before = await loadConfig()
  const firstJob = await newestJob()
  let finished = false
  try {
    await backend('save_config', {
      config: {
        ...before,
        ai: {
          ...before.ai,
          enabled: true,
          semanticIndexEnabled: true,
          jobQueuePaused: false,
        },
      } satisfies AppConfig,
    })
    await page.goto('/#/settings/ai')
    await page.reload()
    await unlockIfLocked(page)
    await expect(
      page.getByRole('switch', { name: 'Semantic search', exact: true }),
    ).toBeChecked()

    // The chat model typed in as semantic search's LM Studio model.
    await page.getByRole('combobox', { name: 'Model' }).click()
    await page
      .getByRole('option', { name: 'Add an embeddings service…' })
      .click()
    const dialog = page.getByRole('dialog', {
      name: 'Add an embeddings service',
    })
    await dialog.getByRole('combobox', { name: 'Service' }).click()
    await page
      .getByRole('option', { name: 'LM Studio (this computer)' })
      .click()
    await dialog.getByRole('textbox', { name: 'Address' }).fill(service.url)
    await dialog.getByRole('textbox', { name: 'Model' }).fill(CHAT)
    await dialog.getByRole('textbox', { name: 'Name' }).fill(NAME)
    await dialog.getByRole('button', { name: 'Add service' }).click()
    await expect(page.getByText(`${NAME} is ready.`)).toBeVisible()
    await expect(page.getByText(CHAT_SAVED)).toBeVisible({ timeout: 30_000 })
    await expect(page.getByText('answers and has')).toHaveCount(0)
    await testInfo.attach('saved with the chat model', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })

    await testConnection(page)
    await expect(page.getByText(CHAT_SAVED)).toBeVisible()
    await expectNoServiceWords(page)

    // A model the service doesn't have gets the same answer from LM Studio.
    await editService(page, (edit) =>
      edit.getByRole('textbox', { name: 'Model' }).fill(GONE),
    )
    await expect(page.getByText(GONE_SAVED)).toBeVisible({ timeout: 30_000 })
    await testConnection(page)
    await expect(page.getByText(GONE_TESTED)).toBeVisible()
    await expectNoServiceWords(page)

    // Back on the chat model, the index it has none of yet is built.
    await editService(page, (edit) =>
      edit.getByRole('textbox', { name: 'Model' }).fill(CHAT),
    )
    await expect(page.getByText(CHAT_SAVED)).toBeVisible({ timeout: 30_000 })
    await page.getByRole('button', { name: 'Build index', exact: true }).click()
    await expect(page.getByText(CHAT_PAUSED)).toBeVisible({ timeout: 120_000 })
    await expectNoServiceWords(page)
    const askedChat = service.requestsFor(CHAT)
    await testInfo.attach('the build paused on the chat model', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
    // The build Settings shows as paused.
    const { build } = (await queue()).semanticIndex
    expect(build, 'the build Settings shows').not.toBeNull()

    // Its row among the search index's work on the background tasks page,
    // reached from Settings.
    await page.goto('/#/settings/background')
    await unlockIfLocked(page)
    await page.getByRole('link', { name: 'Open background tasks' }).click()
    await expect(page).toHaveURL(/#\/tasks$/)
    const buildRow = page.locator(`li[data-job="ai-${build!.jobId}"]`)
    await expect(buildRow).toContainText(BUILD_NOTE)
    for (const words of ['No models loaded', 'could not run the model'])
      await expect(buildRow).not.toContainText(words)
    await testInfo.attach('the paused build on the background tasks page', {
      body: await buildRow.screenshot(),
      contentType: 'image/png',
    })

    // The embedding model, from the list.
    await page.goto('/#/settings/ai')
    await unlockIfLocked(page)
    await editService(page, async (edit) => {
      await edit.getByRole('combobox', { name: 'Browse the list' }).click()
      await page.getByRole('option').filter({ hasText: EMBED }).click()
      await expect(edit.getByRole('textbox', { name: 'Model' })).toHaveValue(
        EMBED,
      )
    })
    await expect(page.getByRole('combobox', { name: 'Model' })).toContainText(
      `${NAME} · ${EMBED}`,
    )
    await testConnection(page)
    await expect(
      page.getByText(/^Connected to e2e-embed in \d+ ms\.$/),
    ).toBeVisible()
    // Counted again after the steps since the pause rather than after a set
    // wait, so it passes however long they took; a build that kept asking the
    // chat model meanwhile fails it.
    expect(
      service.requestsFor(CHAT),
      'the stopped build asks the chat model nothing more',
    ).toBe(askedChat)
    finished = true
  } finally {
    await testInfo.attach('embeddings requests by model', {
      body: JSON.stringify(
        Object.fromEntries(
          [CHAT, GONE, EMBED].map((model) => [
            model,
            service.requestsFor(model),
          ]),
        ),
        null,
        2,
      ),
      contentType: 'application/json',
    })
    // The specs after this one start with no build of this service's, and
    // with the AI settings as they were.
    const restore = async () => {
      for (const job of await indexBuildsAfter(firstJob))
        if (['queued', 'running', 'paused', 'stale'].includes(job.state))
          await backend('cancel_ai_job', { jobId: job.id })
      const current = await loadConfig()
      await backend('save_config', { config: { ...current, ai: before.ai } })
    }
    await restore().catch(async (error: unknown) => {
      if (finished) throw error
      await testInfo.attach('cleanup failed too', { body: String(error) })
    })
    await service.close()
  }
})
