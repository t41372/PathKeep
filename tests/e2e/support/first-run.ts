/**
 * Setup's steps as a person takes them, for specs that start from an empty
 * data folder.
 *
 * Responsible for: getting through setup. Not responsible for: what the new
 * archive holds afterwards.
 */
import { expect, type Page } from '@playwright/test'

/** The heading setup opens with. */
export const WELCOME = 'Keep what gets deleted automatically'

/**
 * A first run that keeps browsing history only, the quickest way through:
 * every browser profile found, or only the one whose name matches `profile`.
 */
export async function browsingOnlyFirstRun(page: Page, profile?: RegExp) {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: WELCOME })).toBeVisible({
    timeout: 60_000,
  })
  await page.getByRole('button', { name: 'Get started' }).click()
  await expect(
    page.getByRole('heading', { name: 'What should PathKeep keep?' }),
  ).toBeVisible()
  const agentKind = page.getByRole('checkbox', {
    name: 'Agent conversations',
    exact: true,
  })
  await expect(agentKind).toBeChecked()
  await agentKind.click()
  await expect(agentKind).not.toBeChecked()
  await page.getByRole('button', { name: 'Continue' }).click()
  await expect(
    page.getByRole('heading', { name: 'Here’s what PathKeep found' }),
  ).toBeVisible()
  if (profile) {
    const chosen = page.getByRole('checkbox', { name: profile })
    await expect(chosen).toHaveCount(1)
    for (const checkbox of await page.getByRole('checkbox').all()) {
      const wanted = (await checkbox.and(chosen).count()) > 0
      if ((await checkbox.isChecked()) !== wanted) await checkbox.click()
    }
  }
  await page.getByRole('button', { name: 'Continue' }).click()
  await expect(
    page.getByRole('heading', { name: 'Where the archive lives' }),
  ).toBeVisible()
  await page.getByRole('button', { name: 'Continue' }).click()
  await expect(
    page.getByRole('heading', { name: 'Encrypt the archive?' }),
  ).toBeVisible()
  await page.getByRole('radio', { name: /^Don’t encrypt/ }).click()
  await page.getByRole('button', { name: 'Continue' }).click()
  await expect(
    page.getByRole('heading', { name: 'How often should we back up?' }),
  ).toBeVisible()
  await page.getByRole('radio', { name: /^Manual/ }).click()
  await page.getByRole('button', { name: 'Continue' }).click()
  await expect(
    page.getByRole('heading', { name: 'Turn on AI features?' }),
  ).toBeVisible()
  await page.getByRole('radio', { name: /^Not now/ }).click()
  await page.getByRole('button', { name: 'Continue' }).click()
  await page.getByRole('button', { name: 'Start first backup' }).click()
  await expect(page.getByText(/Done\. [\d,]+ visits? saved\./)).toBeVisible({
    timeout: 120_000,
  })
  await page.getByRole('button', { name: 'Open PathKeep' }).click()
}
