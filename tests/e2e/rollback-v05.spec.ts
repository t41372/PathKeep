/**
 * Going back to PathKeep 0.5.0, and coming back: PathKeep's own side of it.
 * (The released 0.5.0 binary isn't available to E2E; the Rust suite runs it
 * against a prepared archive, `group5::released_binary_can_back_up_into_the_handoff`.)
 *
 * Proves:
 * - Storage's "Go back to PathKeep 0.5.0" shows, before anything changes,
 *   where the conversations go (a folder next to the data folder, the same
 *   one the backend names), how much they take, every copy this version
 *   made that goes with them and none that 0.5.0 made, what 0.5.0 will
 *   and won't see, and the semantic index it removes (a v0.5 index this
 *   version hadn't finished moving, which 0.5.0 can't keep without the
 *   per-visit rows this version dropped);
 * - preparing leaves the ordinary screens for one that says to quit and
 *   open 0.5.0, with the choice folded away; on disk the settings file is
 *   in 0.5.0's form, both conversation files and those copies are in the
 *   package and gone from the data folder, the semantic index is gone,
 *   0.5.0's own copy stayed, and the desktop answers only recovery commands;
 * - the next start asks before opening: a wrong password is refused and
 *   changes nothing; with the right one the conversations come back, the
 *   settings file is this version's again and the package's conversation
 *   folder is gone; the screen offers to restart;
 * - after the restart the archive opens with every visit and every
 *   conversation as before, and the copies that went into the package are
 *   still listed for restoring, by their place in it;
 * - prepared again, starting without them instead opens the archive with
 *   every visit and Agent conversations off and empty, as after an upgrade
 *   from 0.5, and leaves the set-aside folder exactly as it was, then and
 *   after the restart.
 *
 * Runs after wipe-notice.spec: encrypted with move.spec's file password,
 * Pi's conversations visible and an import's in the trash, App Lock 4826.
 * The second test puts the data folder back as the first left it, for
 * archive-refusal.spec.
 */
import {
  cpSync,
  existsSync,
  mkdirSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs'
import path from 'node:path'
import { expect, test, type Page } from '@playwright/test'
import { wireCounts, wireList } from './support/agent-chats'
import { killAndRestartApp, unlockIfLocked } from './support/app'
import {
  accessScreen,
  archiveAccess,
  dataRoot,
  enterApp,
  folderFingerprint,
  loadFresh,
  MOVE_FILE_PASSWORD,
  openAccessScreen,
  readControl,
  safetyCopies,
  storageRow,
  v05Expected,
} from './support/archive-recovery'
import { withArchiveStopped } from './support/conversation-damage'
import { backend, injectFault, openArchiveVisitTotal } from './support/fixture'

interface RollbackPreview {
  targetVersion: string
  packageFolder: string
  encrypted: boolean
  conversationBytes: number
  copyFoldersAndFiles: string[]
  semanticIndexBytes: number
  needsChoice: boolean
}

const CONVERSATION_FILES = [
  'archive/agent-history.db',
  'derived/agent-history-read-model.db',
]

test('prepared for PathKeep 0.5.0, then taken back on the next start', async ({
  page,
}, testInfo) => {
  test.setTimeout(900_000)
  await page.goto('/#/settings/storage')
  await enterApp(
    page,
    MOVE_FILE_PASSWORD,
    page.getByRole('heading', { name: 'Storage' }),
  )
  const visits = await openArchiveVisitTotal()
  const counts = await wireCounts()
  const visibleIds = (await wireList()).map((row) => row.id).sort()
  expect(counts.savedRoots).toBeGreaterThan(counts.spaceRoots)
  for (const file of CONVERSATION_FILES)
    expect(existsSync(path.join(dataRoot(), file)), file).toBe(true)
  // PathKeep 0.5.0's own copy (its move file brought it in upgrade-v05.spec)
  // stays where it is: 0.5.0 can restore from it.
  const oldCopy = (await safetyCopies()).find(
    (copy) => path.basename(copy.path) === v05Expected().safetyCopy.name,
  )
  expect(oldCopy).toBeTruthy()

  // A v0.5 index of visits this version hadn't finished moving.
  const v05Index = path.join(
    dataRoot(),
    'derived/vectors/pathkeep_moving_0a1b2c3d4e5f',
  )
  mkdirSync(path.join(v05Index, 'j1'), { recursive: true })
  writeFileSync(
    path.join(v05Index, 'j1/pathkeep_moving_0a1b2c3d4e5f.pkvec'),
    Buffer.alloc(64 * 1024),
  )

  // What preparing would do, before anything changes.
  const preview = await backend<RollbackPreview>('preview_archive_rollback', {})
  expect(preview.semanticIndexBytes).toBeGreaterThanOrEqual(64 * 1024)
  expect(preview.targetVersion).toBe('0.5.0')
  expect(preview.needsChoice).toBe(false)
  expect(preview.encrypted).toBe(true)
  expect(preview.copyFoldersAndFiles.length).toBeGreaterThan(0)
  expect(
    path.resolve(preview.packageFolder).startsWith(dataRoot() + path.sep),
    'the package is next to the data folder, not in it',
  ).toBe(false)
  await storageRow(page, 'Go back to PathKeep 0.5.0')
    .getByRole('button', { name: 'Prepare…' })
    .click()
  const dialog = page.getByRole('dialog', {
    name: 'Prepare for PathKeep 0.5.0',
  })
  await expect(dialog).toContainText(
    'PathKeep 0.5.0 sees all your browsing history, including what you back up with this version, and can keep backing up.',
    { timeout: 60_000 },
  )
  await expect(dialog.locator('[data-rollback-package]')).toHaveText(
    preview.packageFolder,
  )
  const listed = dialog.getByRole('list', {
    name: /^These safety copies and move files were made by this version/,
  })
  for (const item of preview.copyFoldersAndFiles)
    await expect(listed).toContainText(item)
  expect(
    preview.copyFoldersAndFiles.some(
      (item) =>
        path.join(dataRoot(), item) === oldCopy!.path ||
        oldCopy!.path.startsWith(path.join(dataRoot(), item) + path.sep),
    ),
    '0.5.0’s own copy is not moved',
  ).toBe(false)
  await expect(dialog).toContainText(
    'PathKeep 0.5.0’s “Delete all data” doesn’t reach that folder.',
  )
  await expect(dialog).toContainText(
    'The conversations keep the archive’s password as it is now, even if you change the password in PathKeep 0.5.0.',
  )
  await expect(dialog).toContainText(
    /The semantic index \(.+\) is removed, because PathKeep 0\.5\.0 can’t keep it\. 0\.5\.0 builds a new one, sending every page to the embedding model again; until then, search finds pages by their words\./,
  )
  await testInfo.attach('the preview', {
    body: await dialog.screenshot(),
    contentType: 'image/png',
  })
  expect(typeof readControl().archiveMode, 'nothing changed yet').toBe('object')

  await dialog
    .getByRole('button', { name: 'Prepare for PathKeep 0.5.0' })
    .click()
  await expect(
    page.getByRole('heading', { name: 'Ready for PathKeep 0.5.0' }),
  ).toBeVisible({ timeout: 300_000 })
  const changedMind = page.getByRole('button', {
    name: 'Changed your mind? You can take the conversations back now instead.',
  })
  await expect(changedMind).toHaveAttribute('aria-expanded', 'false')
  await testInfo.attach('ready for 0.5.0', {
    body: await page.screenshot({ fullPage: true }),
    contentType: 'image/png',
  })

  // On disk: 0.5.0's settings file, the package holds what it can't use.
  expect(readControl().archiveMode).toBe('Encrypted')
  const prepared = await backend<RollbackPreview>(
    'preview_archive_rollback',
    {},
  )
  expect(prepared.needsChoice).toBe(true)
  const pkg = prepared.packageFolder
  expect(path.dirname(pkg)).toBe(path.resolve(preview.packageFolder))
  for (const file of CONVERSATION_FILES) {
    expect(existsSync(path.join(dataRoot(), file)), file).toBe(false)
    expect(existsSync(path.join(pkg, 'agent-history', file)), file).toBe(true)
  }
  for (const item of preview.copyFoldersAndFiles) {
    expect(existsSync(path.join(dataRoot(), item)), item).toBe(false)
    expect(existsSync(path.join(pkg, 'copies', item)), item).toBe(true)
  }
  expect(existsSync(oldCopy!.path)).toBe(true)
  expect(existsSync(v05Index), 'the semantic index went with the handoff').toBe(
    false,
  )
  expect(prepared.semanticIndexBytes).toBe(0)
  await expect(backend('app_snapshot')).rejects.toThrow(/archive-recovery-only/)

  // The next start asks first.
  await killAndRestartApp()
  const screen = await openAccessScreen(page)
  await expect(
    screen.getByRole('heading', {
      name: 'Your Agent conversations were set aside for PathKeep 0.5.0',
    }),
  ).toBeVisible()
  expect(await archiveAccess()).toMatchObject({
    state: 'needsRecovery',
    recoveryOnly: true,
    code: 'archive-handoff-choice-required',
  })
  await expect(
    screen.locator('[data-path]').filter({ hasText: pkg }),
  ).toHaveCount(1)
  const takeBack = screen.getByRole('radio', { name: /^Take them back/ })
  await expect(takeBack).toBeChecked()
  await expect(
    screen.getByRole('radio', { name: /^Start without them/ }),
  ).toBeVisible()
  await testInfo.attach('the choice on the next start', {
    body: await page.screenshot({ fullPage: true }),
    contentType: 'image/png',
  })

  const password = screen.getByLabel('Archive password')
  const confirm = screen.getByRole('button', {
    name: 'Take them back',
    exact: true,
  })
  await password.fill('not the password')
  await confirm.click()
  await expect(
    screen.getByText(
      'That password doesn’t open the archive or the set-aside conversations.',
    ),
  ).toBeVisible({ timeout: 120_000 })
  expect(readControl().archiveMode).toBe('Encrypted')
  for (const file of CONVERSATION_FILES)
    expect(existsSync(path.join(dataRoot(), file)), file).toBe(false)

  await password.fill(MOVE_FILE_PASSWORD)
  await confirm.click()
  await expect(
    screen.getByText(
      'Your Agent conversations are back. Restart PathKeep to open the archive.',
    ),
  ).toBeVisible({ timeout: 300_000 })
  await expect(
    screen.getByRole('button', { name: 'Restart PathKeep' }),
  ).toBeVisible()
  expect(readControl().archiveMode).toMatchObject({
    mode: 'Encrypted',
    compatibility: { revision: 1 },
  })
  for (const file of CONVERSATION_FILES)
    expect(existsSync(path.join(dataRoot(), file)), file).toBe(true)
  expect(existsSync(path.join(pkg, 'agent-history'))).toBe(false)

  // The restart button restarts the desktop itself, which the E2E launcher
  // can't follow; the launcher restarts it instead.
  await killAndRestartApp()
  await loadFresh(page, '/#/settings/storage')
  await enterApp(
    page,
    MOVE_FILE_PASSWORD,
    page.getByRole('heading', { name: 'Storage' }),
  )
  await expect(accessScreen(page)).toHaveCount(0)
  expect(await openArchiveVisitTotal()).toBe(visits)
  const back = await wireCounts()
  expect(back.savedRoots).toBe(counts.savedRoots)
  expect(back.spaceRoots).toBe(counts.spaceRoots)
  expect((await wireList()).map((row) => row.id).sort()).toEqual(visibleIds)

  // The copies that went with them are still listed, where they are now.
  const inPackage = (await safetyCopies()).filter((copy) =>
    copy.path.startsWith(path.join(pkg, 'copies') + path.sep),
  )
  expect(inPackage.length).toBeGreaterThan(0)
  const restorable = inPackage.find((copy) => copy.verifiedOpenable)
  if (restorable) {
    await storageRow(page, 'Restore from a safety copy')
      .getByRole('button', { name: 'Choose…' })
      .click()
    const restoring = page.getByRole('dialog')
    await expect(restoring).toContainText(`Kept in ${restorable.path}`)
    await page.keyboard.press('Escape')
  }
})

/**
 * Puts `aside` back as the data folder and removes `pkg`, whatever state the
 * app is in (the choice on start included), with nothing of the archive open.
 */
async function putBack(page: Page, aside: string, pkg: string | null) {
  await page.goto('about:blank')
  const lift = injectFault('browsing-group-open')
  try {
    await killAndRestartApp()
    // Settles the start's own open: it fails, or the start waits for the
    // choice and opens nothing.
    await backend('unlock_archive_from_keychain').catch(() => undefined)
    rmSync(dataRoot(), { recursive: true, force: true })
    renameSync(aside, dataRoot())
    if (pkg) rmSync(pkg, { recursive: true, force: true })
  } finally {
    lift()
  }
  await killAndRestartApp()
}

test('starting without the set-aside conversations opens the archive and leaves them alone', async ({
  page,
}, testInfo) => {
  test.setTimeout(900_000)
  await page.goto('/#/settings/storage')
  await enterApp(
    page,
    MOVE_FILE_PASSWORD,
    page.getByRole('heading', { name: 'Storage' }),
  )
  const visits = await openArchiveVisitTotal()
  const counts = await wireCounts()
  expect(counts.savedRoots).toBeGreaterThan(0)

  // The data folder as it is now, put back at the end for archive-refusal
  // (setting up, not what is tested).
  const aside = `${dataRoot()}-before-starting-without`
  await withArchiveStopped(page, () =>
    cpSync(dataRoot(), aside, { recursive: true, verbatimSymlinks: true }),
  )
  let pkg: string | null = null
  try {
    await loadFresh(page, '/#/settings/storage')
    await enterApp(
      page,
      MOVE_FILE_PASSWORD,
      page.getByRole('heading', { name: 'Storage' }),
    )
    await storageRow(page, 'Go back to PathKeep 0.5.0')
      .getByRole('button', { name: 'Prepare…' })
      .click()
    await page
      .getByRole('dialog', { name: 'Prepare for PathKeep 0.5.0' })
      .getByRole('button', { name: 'Prepare for PathKeep 0.5.0' })
      .click()
    await expect(
      page.getByRole('heading', { name: 'Ready for PathKeep 0.5.0' }),
    ).toBeVisible({ timeout: 300_000 })
    pkg = (await backend<RollbackPreview>('preview_archive_rollback', {}))
      .packageFolder
    const setAside = path.join(pkg, 'agent-history')
    const held = folderFingerprint(setAside)
    expect(held.length, 'the conversations are in the package').toBeGreaterThan(
      0,
    )

    await killAndRestartApp()
    const screen = await openAccessScreen(page)
    const without = screen.getByRole('radio', { name: /^Start without them/ })
    // Before choosing, it says new conversations won't be backed up.
    await expect(without).toHaveAccessibleName(
      /new ones aren’t backed up until you turn them on again/,
    )
    await without.click()
    await screen.getByLabel('Archive password').fill(MOVE_FILE_PASSWORD)
    await screen
      .getByRole('button', { name: 'Start without them', exact: true })
      .click()
    await expect(
      screen.getByText(
        'The archive is ready with no Agent conversations. The set-aside folder is still where it was. Restart PathKeep to open the archive. Agent conversations are off: turn them on again to back up new ones.',
      ),
    ).toBeVisible({ timeout: 300_000 })
    expect(readControl().archiveMode).toMatchObject({
      mode: 'Encrypted',
      compatibility: { revision: 1 },
    })
    expect(folderFingerprint(setAside), 'the folder untouched').toEqual(held)

    await killAndRestartApp()
    await loadFresh(page, '/#/settings/storage')
    await enterApp(
      page,
      MOVE_FILE_PASSWORD,
      page.getByRole('heading', { name: 'Storage' }),
    )
    await expect(accessScreen(page)).toHaveCount(0)
    expect(await openArchiveVisitTotal()).toBe(visits)
    // The settings are the ones 0.5.0 left, so Agent conversations are off,
    // as after an upgrade from 0.5, with nothing saved in them.
    const { kinds } = await backend<{
      kinds: { kind: string; state: string; hasSavedData: boolean | null }[]
    }>('list_data_kinds', { request: {} })
    expect(kinds.find((row) => row.kind === 'agent-history')).toMatchObject({
      state: 'off',
      hasSavedData: false,
    })
    await page.goto('/#/agent/backup')
    await unlockIfLocked(page)
    await expect(
      page.getByRole('heading', { name: '“Agent conversations” is off' }),
    ).toBeVisible()
    expect(
      folderFingerprint(setAside),
      'PathKeep doesn’t open it again',
    ).toEqual(held)
    await testInfo.attach('opened without the conversations', {
      body: await page.screenshot({ fullPage: true }),
      contentType: 'image/png',
    })
  } finally {
    await putBack(page, aside, pkg)
  }
  await loadFresh(page, '/#/settings/storage')
  await enterApp(
    page,
    MOVE_FILE_PASSWORD,
    page.getByRole('heading', { name: 'Storage' }),
  )
  expect((await wireCounts()).savedRoots).toBe(counts.savedRoots)
})
