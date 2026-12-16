/**
 * A saved AI service's key goes only to the server it was saved for.
 *
 * Proves: while a saved service is edited, its model list uses the saved key
 * on its own server, also on another path there. Typing another server's
 * address sends that server no request with the key: the form says the saved
 * key is not sent there and asks for this service's key to list its models.
 * Cancel leaves the service as it was, and its key still connects. The worker
 * holds the same rule when it is asked over IPC directly, as any caller
 * could. Typing the other server's key and saving moves the service there
 * with that key, and the first server never gets it. Moved back to the first
 * server with no key typed, saving drops that key instead of taking it along.
 *
 * Both services run on this computer (`support/fake-model.ts`), on two ports:
 * two servers as far as an address goes. The first takes only its key; the
 * second takes any request, so whatever reaches it is in its log. An address
 * on this computer needs no key to be saved, so Save stays available here;
 * that a service elsewhere waits for its own key is the form's rule
 * (`draftIsComplete`), not shown here.
 */
import { expect, test } from '@playwright/test'
import { addService } from './support/ai-service'
import { startFakeModel } from './support/fake-model'
import { backend } from './support/fixture'

const KEY = 'e2e-saved-key'
const OTHER_KEY = 'e2e-other-key'

interface Config {
  ai: { llmProviders: { id: string; name: string; apiKeySaved?: boolean }[] }
}

const loadConfig = async () =>
  (await backend<{ config: Config }>('app_snapshot')).config

test('a saved key is never sent to an address typed while editing', async ({
  page,
}, testInfo) => {
  const first = await startFakeModel({
    apiKey: KEY,
    searchFor: 'anything',
    models: [{ id: 'e2e-model' }],
  })
  const second = await startFakeModel({
    apiKey: null,
    searchFor: 'anything',
    models: [{ id: 'e2e-model' }, { id: 'e2e-second' }],
  })
  const before = await loadConfig()
  const sent = (log: typeof first.requests, key: string) =>
    log.some((request) => request.authorization?.includes(key))
  try {
    await addService(page, { name: 'E2E keyed', address: first.url, key: KEY })
    const edit = page.getByRole('dialog', { name: 'Edit E2E keyed' })
    const address = edit.getByRole('textbox', { name: 'Address' })
    const save = edit.getByRole('button', { name: 'Save', exact: true })

    // On its own server the saved key lists the models.
    await page.getByRole('button', { name: 'Edit', exact: true }).click()
    await expect(
      edit.getByText('1 model on this service. Pick it, or type a name.'),
    ).toBeVisible({ timeout: 30_000 })

    // Another server: nothing goes there with the key, and the form says so.
    await address.fill(second.url)
    await expect(
      edit.getByText('Type this service’s API key to see its models.'),
    ).toBeVisible()
    await expect(
      edit.getByText(
        'The saved key was for another server or service, so it is not sent here. Type this one’s key if it needs one.',
      ),
    ).toBeVisible()
    await testInfo.attach('another server, no key typed', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
    await edit.getByRole('button', { name: 'Cancel' }).click()
    await expect(edit).toBeHidden()
    expect(sent(second.requests, KEY), 'the second server got the key').toBe(
      false,
    )

    // Cancel kept the service and its key.
    await page.getByRole('button', { name: 'Test connection' }).click()
    await expect(
      page.getByText(/^Connected to e2e-model in \d+ ms\.$/),
    ).toBeVisible({ timeout: 30_000 })

    // Another path on the same server still gets the key.
    const firstServer = new URL(first.url).origin
    await page.getByRole('button', { name: 'Edit', exact: true }).click()
    await address.fill(`${firstServer}/api`)
    await expect
      .poll(() => first.requests.at(-1)?.path, { timeout: 30_000 })
      .toBe('/api/models')
    expect(first.requests.at(-1)?.authorization).toBe(`Bearer ${KEY}`)
    await edit.getByRole('button', { name: 'Cancel' }).click()

    // Asked directly, the worker holds the same rule.
    const { config } = await backend<{ config: Config }>('app_snapshot')
    const id = config.ai.llmProviders.find(
      (provider) => provider.name === 'E2E keyed',
    )?.id
    expect(id).toBeTruthy()
    const listed = await backend<{ id: string }[]>('list_ai_provider_models', {
      request: {
        purpose: 'llm',
        requestFormat: 'openai',
        baseUrl: second.url,
        providerId: id,
      },
    })
    expect(listed.map((model) => model.id)).toContain('e2e-second')
    expect(second.requests.at(-1)?.path).toBe('/v1/models')
    expect(sent(second.requests, KEY), 'the worker sent the key').toBe(false)

    // Moving the service with the second server's key.
    await page.getByRole('button', { name: 'Edit', exact: true }).click()
    await address.fill(second.url)
    await edit.getByLabel('API key').fill(OTHER_KEY)
    await expect(
      edit.getByText('2 models on this service. Pick one, or type a name.'),
    ).toBeVisible({ timeout: 30_000 })
    await save.click()
    await expect(page.getByText('E2E keyed is saved.')).toBeVisible()
    await page.getByRole('button', { name: 'Test connection' }).click()
    await expect(
      page.getByText(/^Connected to e2e-model in \d+ ms\.$/),
    ).toBeVisible({ timeout: 30_000 })
    expect(
      second.requests.at(-1)?.authorization,
      'the test used the new key',
    ).toBe(`Bearer ${OTHER_KEY}`)
    expect(sent(second.requests, KEY), 'the second server got the key').toBe(
      false,
    )
    expect(
      sent(first.requests, OTHER_KEY),
      'the first server got the key',
    ).toBe(false)

    // Back to the first server with no key typed: saving drops the second
    // server's key rather than taking it along.
    await page.getByRole('button', { name: 'Edit', exact: true }).click()
    await address.fill(first.url)
    await expect(
      edit.getByText(
        'The saved key was for another server or service, so it is not sent here. Type this one’s key if it needs one.',
      ),
    ).toBeVisible()
    await save.click()
    await expect(edit).toBeHidden()
    await expect
      .poll(
        async () =>
          (await loadConfig()).ai.llmProviders.find(
            (provider) => provider.name === 'E2E keyed',
          )?.apiKeySaved,
        { timeout: 30_000 },
      )
      .toBe(false)
    const asked = first.requests.length
    await page.getByRole('button', { name: 'Test connection' }).click()
    await expect
      .poll(() => first.requests.length, { timeout: 30_000 })
      .toBeGreaterThan(asked)
    expect(
      first.requests.slice(asked).map((request) => request.authorization),
      'the test sent no key',
    ).toEqual(first.requests.slice(asked).map(() => undefined))
    expect(
      sent(first.requests, OTHER_KEY),
      'the first server got the key',
    ).toBe(false)
  } finally {
    const current = await loadConfig()
    await backend('save_config', { config: { ...current, ai: before.ai } })
    await first.close()
    await second.close()
  }
})
