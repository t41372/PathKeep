/**
 * "Delete all data" on a computer that has no keychain, as a Linux desktop
 * without a Secret Service has none, and a new archive set up there that
 * opens a moved file.
 *
 * Proves:
 * - the delete finishes: setup comes back, and the data folder holds neither
 *   a settings file nor the record of an unfinished delete. With no keychain
 *   there is no key to take out of one, and that is not a reason to stop;
 * - a new archive set up there, browsing only and unencrypted, opens
 *   move.spec's file with the file's password: the import finishes and the
 *   archive opens with that password afterwards;
 * - deleting that archive, the keychain still missing, finishes too.
 *
 * The test keyring answers as a keychain that isn't there while this runs.
 * Runs after `view-only` on the empty data folder it leaves, and leaves it
 * empty for `upgrade`.
 */
import { existsSync, rmSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { expect, test, type Page } from '@playwright/test'
import {
  controlPath,
  dataRoot,
  enterApp,
  loadFresh,
  MOVE_FILE_PASSWORD,
  moveFile,
  opensArchive,
} from './support/archive-recovery'
import { backend, fixture } from './support/fixture'
import { browsingOnlyFirstRun, WELCOME } from './support/first-run'

const WIPE_RECORD = '.pk-wipe-v2.json'

/** The test keyring answers as a keychain that isn't there, or is again. */
function keychainAvailable(available: boolean) {
  const marker = path.join(fixture().dirs.keyring, 'unavailable')
  if (available) rmSync(marker, { force: true })
  else writeFileSync(marker, '')
}

/** Settings › Storage › Delete…, confirmed the way a person does. */
async function deleteAllData(page: Page, archivePassword: string | null) {
  await loadFresh(page, '/#/settings/storage')
  if (archivePassword)
    await enterApp(
      page,
      archivePassword,
      page.getByRole('heading', { name: 'Storage' }),
    )
  await page.getByRole('button', { name: 'Delete…' }).click()
  const dialog = page.getByRole('dialog', { name: 'Delete all data?' })
  await dialog.getByRole('textbox').fill('DELETE')
  await dialog.getByRole('button', { name: 'Delete forever' }).click()
  await expect(page.getByRole('heading', { name: WELCOME })).toBeVisible({
    timeout: 60_000,
  })
  const after = await backend<{ config: { initialized: boolean } }>(
    'app_snapshot',
  )
  expect(after.config.initialized).toBe(false)
  expect(existsSync(controlPath()), 'no settings file is left').toBe(false)
  expect(
    existsSync(path.join(dataRoot(), WIPE_RECORD)),
    'no unfinished delete is left',
  ).toBe(false)
}

test('Delete all data finishes without a keychain, and a new archive there opens a moved file', async ({
  page,
}, testInfo) => {
  test.setTimeout(900_000)
  expect(existsSync(moveFile()), 'move.spec left its file').toBe(true)
  keychainAvailable(false)
  try {
    await browsingOnlyFirstRun(page)
    await deleteAllData(page, null)

    // A new archive in the same folder, and the moved file opened in it.
    await browsingOnlyFirstRun(page)
    await page.goto('/#/settings/storage')
    await page.getByRole('button', { name: 'Import…' }).click()
    const importing = page.getByRole('dialog')
    await importing.getByLabel('File').fill(moveFile())
    await importing.getByRole('button', { name: 'Check file' }).click()
    const password = importing.getByLabel('Password of this file')
    await expect(password).toBeVisible({ timeout: 60_000 })
    await password.fill(MOVE_FILE_PASSWORD)
    await importing.getByRole('button', { name: 'Replace my archive' }).click()
    const finished = page.getByText('Import finished.')
    const refused = importing.getByText('That password doesn’t open this file.')
    await expect(finished.or(refused).first()).toBeVisible({
      timeout: 300_000,
    })
    if (await refused.isVisible())
      await testInfo.attach('the import refused the password', {
        body: await importing.screenshot(),
        contentType: 'image/png',
      })
    await expect(finished).toBeVisible()
    await expect.poll(() => opensArchive(MOVE_FILE_PASSWORD)).toBe(true)

    await deleteAllData(page, MOVE_FILE_PASSWORD)
  } finally {
    keychainAvailable(true)
  }
})
