/**
 * When PathKeep won't open the archive in its data folder: the screen says
 * why and offers the action that fixes it. Nothing on it deletes data except
 * finishing the deletion PathKeep 0.5 started, after the word is typed.
 *
 * Proves:
 * - an archive a newer PathKeep stamped as unreadable for this version
 *   gets its own words, the format this version reads against the one the
 *   archive needs, and the updater; no repair or restore is offered; the
 *   desktop answers only recovery commands; neither the screen, checking
 *   again, nor another start writes, renames, adds or removes a file of the
 *   archive. One a newer version may let this one read
 *   but not change says that instead. With the settings file put back the
 *   archive opens as before;
 * - an archive whose settings file is gone says so and offers to rebuild it
 *   and to restore from a safety copy (listing the copies); rebuilding asks
 *   for the archive's current password, refuses a wrong one without writing
 *   anything, and with the right one writes a settings file in this
 *   version's form, keeping App Lock; after a restart the archive opens
 *   with every visit and every conversation;
 * - a record of an unfinished import that this version can't replay (a
 *   later PathKeep's) gets its own words, names the record in the details,
 *   offers a safety copy and nothing that rebuilds the settings file or
 *   drops the record; neither the screen, checking again, nor another start
 *   changes a file of the archive or the record; with the record moved out
 *   of the folder the archive opens as before;
 * - an archive whose settings file is damaged (cut off halfway) says so,
 *   and restoring a safety copy from the screen asks for the archive's
 *   current password, since the archive is encrypted and keeps its
 *   encryption; asking, and a wrong password, change nothing; with the
 *   right one the copy's browsing history comes back (every visit, without
 *   the stars and the note added after the copy was made), the archive
 *   keeps its password, App Lock and every conversation, and what the
 *   restore replaced, the damaged settings file with it, is kept as a copy
 *   that isn't offered for restoring;
 * - a PathKeep 0.5 archive (made by that release) whose Ask chats file is
 *   gone says which file, offers to start Ask chats empty, does it with the
 *   archive's password, and after a restart the archive is brought up to
 *   this version with every visit and no Ask chats.
 *
 * - a “Delete all data” PathKeep 0.5 left unfinished (its record, no
 *   settings file) gets its own words and the advice to copy the folder,
 *   and nothing else; the start deletes nothing, and neither does opening
 *   the confirmation and cancelling it, nor a word other than DELETE; with
 *   DELETE typed it finishes, the record and the archive's files are gone,
 *   and PathKeep is at setup.
 *
 * Runs last, after rollback-v05.spec (encrypted with move.spec's file
 * password, App Lock 4826). The fourth test restores the safety copy
 * PathKeep 0.5.0 made, so browsing history is 0.5.0's from before its stars
 * afterwards. The fifth deletes all data the way a user does and unpacks
 * PathKeep 0.5.0's data folder; the sixth turns that into the folder
 * PathKeep 0.5's own unfinished deletion leaves, and finishes it, so the
 * run ends at setup.
 */
import { execFileSync } from 'node:child_process'
import {
  existsSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import { agentKindState, count } from './support/agent-backup'
import { killAndRestartApp } from './support/app'
import {
  accessScreen,
  archiveAccess,
  controlPath,
  type Copy,
  dataRoot,
  enterApp,
  folderFingerprint,
  loadFresh,
  MOVE_FILE_PASSWORD,
  openAccessScreen,
  opensArchive,
  readControl,
  safetyCopies,
  V05_FIXTURE,
  type V05Expected,
  v05Expected,
} from './support/archive-recovery'
import { backend, fixture, openArchiveVisitTotal } from './support/fixture'

test.describe.configure({ mode: 'serial' })

/** What PathKeep 0.5.0 reported about its data, the parts these tests compare. */
interface V05Data extends V05Expected {
  stars: unknown[]
  annotations: { url: string; notes: string }[]
}

/** A safety copy as the backend lists it, with whether it is encrypted. */
interface ListedCopy extends Copy {
  encrypted: boolean
}

const stars = async () =>
  (await backend<{ items: unknown[] }>('list_stars', {})).items

const noteOn = (url: string) =>
  backend<{ notes: string } | null>('get_url_annotation', { url })

/** Where an install keeps its record while it runs (`maintenance/install.rs`). */
const installRecord = () =>
  path.join(dataRoot(), 'archive', '.pk-install-v2.json')

/**
 * The record of an import a later PathKeep was making when it stopped, under
 * the name this version gives its own: its version is one this version
 * doesn't know, so it can't tell what that import moved.
 */
const LATER_INSTALL_RECORD = {
  identity: 'pathkeep-install',
  version: 2,
  stage: 'staging/maintenance-later',
  backup: 'maintenance.bak-later',
  entries: [
    { relative: 'archive/history-vault.db', previous: true, staged: true },
  ],
  keep_previous: true,
  committed: false,
}

/**
 * The parts of the data folder that make up the archive: what an import,
 * restore or update records and moves. An ordinary start writes beside them
 * for itself (App Lock's state, the logs), so those are left out.
 */
const ARCHIVE_PARTS = [
  'config.json',
  'archive',
  'derived',
  'sidecars',
  'raw-snapshots',
  'quarantine',
  'staging',
]

/** `folderFingerprint` of the archive's parts only. */
const archiveFiles = () =>
  folderFingerprint().filter((line) =>
    ARCHIVE_PARTS.includes(line.split(/[\\/ ]/)[0]),
  )

/** What the screen may offer for a record that doesn't fit: no other action. */
const RECORD_SCREEN_BUTTONS = [
  'Copy the folder’s path',
  'Copy the details',
  'Restore',
  'Check again',
]

interface Stamped {
  archiveMode: {
    compatibility: { revision: number; minReader: number; minWriter: number }
  }
}

/** The settings file with its stamp raised as a newer PathKeep would. */
function stampedBy(original: Buffer, minReader: number, minWriter: number) {
  const control = JSON.parse(original.toString('utf8')) as Stamped
  control.archiveMode.compatibility = {
    revision: 99,
    minReader,
    minWriter,
  }
  return JSON.stringify(control, null, 2)
}

test('an archive a newer PathKeep changed says so, offers the update and touches nothing', async ({
  page,
}, testInfo) => {
  test.setTimeout(600_000)
  await page.goto('/#/settings/storage')
  await enterApp(
    page,
    MOVE_FILE_PASSWORD,
    page.getByRole('heading', { name: 'Storage' }),
  )
  const visits = await openArchiveVisitTotal()
  const original = readFileSync(controlPath())
  expect(typeof readControl().archiveMode).toBe('object')

  try {
    // Unreadable by this version.
    const newer = stampedBy(original, 99, 99)
    writeFileSync(controlPath(), newer)
    await killAndRestartApp()
    let screen = await openAccessScreen(page)
    // The start refused before writing anything; what the screen and the
    // next start do is compared with this.
    expect(readFileSync(controlPath(), 'utf8')).toBe(newer)
    const before = folderFingerprint()
    await expect(
      screen.getByRole('heading', {
        name: 'This archive was updated by a newer PathKeep',
      }),
    ).toBeVisible()
    await expect(screen).toContainText(
      /This PathKeep reads and writes archive format \d+\. This archive needs format 99\./,
    )
    await expect(
      screen.getByRole('button', { name: 'Check now' }),
    ).toBeVisible()
    await expect(
      screen.getByRole('heading', { name: 'Rebuild the settings file' }),
    ).toHaveCount(0)
    await expect(
      screen.getByRole('heading', { name: 'Restore from a safety copy' }),
    ).toHaveCount(0)
    await screen.locator('summary', { hasText: 'Details' }).click()
    await expect(screen.locator('[data-access-detail]')).toContainText(
      'archive-reader-too-old',
    )
    await testInfo.attach('a newer PathKeep’s archive', {
      body: await page.screenshot({ fullPage: true }),
      contentType: 'image/png',
    })
    expect(await archiveAccess()).toMatchObject({
      state: 'refusedRead',
      recoveryOnly: true,
      code: 'archive-reader-too-old',
      archive: { minReader: 99 },
    })
    await expect(backend('app_snapshot')).rejects.toThrow(
      /archive-recovery-only/,
    )
    // Looking again changes nothing either, nor does another start.
    await screen.getByRole('button', { name: 'Check again' }).click()
    await expect(
      screen.getByRole('heading', {
        name: 'This archive was updated by a newer PathKeep',
      }),
    ).toBeVisible({ timeout: 60_000 })
    await killAndRestartApp()
    screen = await openAccessScreen(page)
    expect(folderFingerprint(), 'nothing in the folder changed').toEqual(before)
    expect(readFileSync(controlPath(), 'utf8')).toBe(newer)

    // Readable, but only a newer PathKeep may change it.
    writeFileSync(controlPath(), stampedBy(original, 1, 99))
    await killAndRestartApp()
    screen = await openAccessScreen(page)
    await expect(
      screen.getByRole('heading', {
        name: 'This archive needs a newer PathKeep to change it',
      }),
    ).toBeVisible()
    await expect(
      screen.getByRole('button', { name: 'Check now' }),
    ).toBeVisible()
    expect(await archiveAccess()).toMatchObject({
      state: 'refusedWrite',
      code: 'archive-writer-too-old',
    })
  } finally {
    writeFileSync(controlPath(), original)
  }

  await killAndRestartApp()
  await loadFresh(page, '/#/settings/storage')
  await enterApp(
    page,
    MOVE_FILE_PASSWORD,
    page.getByRole('heading', { name: 'Storage' }),
  )
  expect(await openArchiveVisitTotal()).toBe(visits)
})

test('a missing settings file is rebuilt with the archive’s password, and the archive opens', async ({
  page,
}, testInfo) => {
  test.setTimeout(600_000)
  await page.goto('/#/settings/storage')
  await enterApp(
    page,
    MOVE_FILE_PASSWORD,
    page.getByRole('heading', { name: 'Storage' }),
  )
  const visits = await openArchiveVisitTotal()
  // Counted as Manage data types counts them (the trash included): a rebuilt
  // settings file puts which kinds PathKeep keeps back to the defaults, so
  // the conversations list itself may be off afterwards.
  const conversations = count((await agentKindState())?.archiveCount)
  expect(conversations).toBeGreaterThan(0)

  // Gone, the way a sync tool or a slip in the file manager loses it.
  renameSync(controlPath(), path.join(fixture().root, 'config.json.gone'))
  await killAndRestartApp()
  const screen = await openAccessScreen(page)
  await expect(
    screen.getByRole('heading', {
      name: 'The archive’s settings file is missing',
    }),
  ).toBeVisible()
  expect(await archiveAccess()).toMatchObject({
    state: 'needsRecovery',
    recoveryOnly: true,
    code: 'archive-control-missing',
  })
  // Both ways out: rebuild, or a safety copy.
  await expect(
    screen.getByRole('heading', { name: 'Restore from a safety copy' }),
  ).toBeVisible()
  await expect(
    screen
      .getByRole('radiogroup', { name: 'Restore from a safety copy' })
      .getByRole('radio')
      .first(),
  ).toBeVisible({ timeout: 60_000 })
  await testInfo.attach('the settings file is missing', {
    body: await page.screenshot({ fullPage: true }),
    contentType: 'image/png',
  })

  // The archive is encrypted: its password is asked for, and checked.
  const rebuild = screen.getByRole('button', {
    name: 'Rebuild the settings file',
  })
  await rebuild.click()
  const password = screen.getByLabel('The archive’s current password')
  await expect(password).toBeVisible({ timeout: 60_000 })
  expect(existsSync(controlPath())).toBe(false)
  await password.fill('not the password')
  await rebuild.click()
  await expect(
    screen.getByText('That isn’t the archive’s current password.'),
  ).toBeVisible({ timeout: 60_000 })
  expect(existsSync(controlPath()), 'nothing written').toBe(false)

  await password.fill(MOVE_FILE_PASSWORD)
  await rebuild.click()
  await expect(
    screen.getByText(
      'The settings file is rebuilt. Restart PathKeep to open the archive.',
    ),
  ).toBeVisible({ timeout: 120_000 })
  await expect(
    screen.getByRole('button', { name: 'Restart PathKeep' }),
  ).toBeVisible()
  const rebuilt = readControl()
  expect(rebuilt.initialized).toBe(true)
  expect(rebuilt.archiveMode).toMatchObject({ mode: 'Encrypted' })

  // The restart button restarts the desktop itself, which the E2E launcher
  // can't follow; the launcher restarts it instead.
  await killAndRestartApp()
  await loadFresh(page, '/#/settings/storage')
  await enterApp(
    page,
    MOVE_FILE_PASSWORD,
    page.getByRole('heading', { name: 'Storage' }),
  )
  expect(await openArchiveVisitTotal()).toBe(visits)
  expect(count((await agentKindState())?.archiveCount)).toBe(conversations)
})

test('a record of an unfinished import this version can’t replay says so, offers a safety copy and changes nothing', async ({
  page,
}, testInfo) => {
  test.setTimeout(600_000)
  await page.goto('/#/settings/storage')
  await enterApp(
    page,
    MOVE_FILE_PASSWORD,
    page.getByRole('heading', { name: 'Storage' }),
  )
  const visits = await openArchiveVisitTotal()
  const record = installRecord()
  const movedOut = path.join(fixture().root, 'later-install-record.json')
  expect(existsSync(record), 'no install is under way').toBe(false)
  const control = readFileSync(controlPath())
  const written = JSON.stringify(LATER_INSTALL_RECORD, null, 2)
  writeFileSync(record, written)

  try {
    await killAndRestartApp()
    let screen = await openAccessScreen(page)
    const title = 'A record of an unfinished change doesn’t fit this archive'
    await expect(screen.getByRole('heading', { name: title })).toBeVisible()
    await expect(screen).toContainText(
      'PathKeep found a record of an import, restore or update that doesn’t fit the files in the data folder. It may have come from another folder, or files changed after that change stopped. Your data is still there and nothing was changed. Restore from a safety copy, or move the record named in the details out of the folder and restart PathKeep.',
    )
    await expect(
      screen.locator('[data-path]').filter({ hasText: dataRoot() }),
    ).toHaveCount(1)
    // Found as the archive opened, so the desktop started as usual.
    expect(await archiveAccess()).toMatchObject({
      state: 'needsRecovery',
      recoveryOnly: false,
      code: 'archive-control-invalid',
    })
    // The start left the record and the settings file as they were; what the
    // screen and the next start do is compared with this.
    expect(readFileSync(record, 'utf8')).toBe(written)
    expect(readFileSync(controlPath())).toEqual(control)
    const before = archiveFiles()

    // A safety copy is offered. Rebuilding the settings file is not (a new
    // one wouldn't make the record fit), and nothing drops the record and
    // opens the archive: the folder may hold half of that import.
    await expect(
      screen.getByRole('heading', { name: 'Restore from a safety copy' }),
    ).toBeVisible()
    await expect(
      screen
        .getByRole('radiogroup', { name: 'Restore from a safety copy' })
        .getByRole('radio')
        .first(),
    ).toBeVisible({ timeout: 60_000 })
    await expect(
      screen.getByRole('heading', { name: 'Rebuild the settings file' }),
    ).toHaveCount(0)
    // Every button but the toggle of the details below.
    const offered = await screen
      .getByRole('button')
      .evaluateAll((buttons) =>
        buttons
          .filter((button) => button.tagName !== 'SUMMARY')
          .map(
            (button) =>
              button.getAttribute('aria-label') ??
              button.textContent?.trim() ??
              '',
          ),
      )
    expect(offered).toEqual(expect.arrayContaining(['Restore', 'Check again']))
    expect(
      offered.filter((name) => !RECORD_SCREEN_BUTTONS.includes(name)),
      'no other action',
    ).toEqual([])

    // The details name the record the words say to move.
    await screen.locator('summary', { hasText: 'Details' }).click()
    const details = screen.locator('[data-access-detail]')
    await expect(details).toContainText('archive-control-invalid')
    await expect(details).toContainText(record)
    await testInfo.attach('a record that doesn’t fit', {
      body: await page.screenshot({ fullPage: true }),
      contentType: 'image/png',
    })

    // Checking again changes nothing, nor does another start. The button
    // says "Checking…" until the check is done.
    const checkAgain = screen.getByRole('button', { name: 'Check again' })
    await checkAgain.click()
    await expect(checkAgain).toBeEnabled({ timeout: 60_000 })
    await expect(screen.getByRole('heading', { name: title })).toBeVisible()
    expect(archiveFiles(), 'checking again changed nothing').toEqual(before)
    await killAndRestartApp()
    screen = await openAccessScreen(page)
    await expect(screen.getByRole('heading', { name: title })).toBeVisible()
    expect(archiveFiles(), 'another start changed nothing').toEqual(before)
    expect(readFileSync(record, 'utf8')).toBe(written)

    // As the screen says: the record goes out of the folder, and PathKeep
    // starts again.
    renameSync(record, movedOut)
  } finally {
    if (existsSync(record)) renameSync(record, movedOut)
  }

  // The next start opens the archive as before.
  await killAndRestartApp()
  await loadFresh(page, '/#/settings/storage')
  await enterApp(
    page,
    MOVE_FILE_PASSWORD,
    page.getByRole('heading', { name: 'Storage' }),
  )
  await expect(accessScreen(page)).toHaveCount(0)
  expect(await openArchiveVisitTotal()).toBe(visits)
})

test('a damaged settings file: a safety copy is restored with the archive’s current password, and the archive opens with the copy’s history', async ({
  page,
}, testInfo) => {
  test.setTimeout(900_000)
  const expected = v05Expected() as V05Data
  await page.goto('/#/settings/storage')
  await enterApp(
    page,
    MOVE_FILE_PASSWORD,
    page.getByRole('heading', { name: 'Storage' }),
  )
  // The copy PathKeep 0.5.0 made when it turned encryption on, under its
  // password then: every visit, from before the stars and the note.
  const listed = (await safetyCopies()) as ListedCopy[]
  const oldCopy = listed.find(
    (copy) => path.basename(copy.path) === expected.safetyCopy.name,
  )
  expect(oldCopy).toMatchObject({ verifiedOpenable: true, encrypted: true })
  const copiesBefore = listed.map((copy) => copy.path)
  // What the archive has now and the copy doesn't.
  const noted = expected.annotations.find((note) => note.notes)!
  expect(await stars()).toHaveLength(expected.stars.length)
  expect((await noteOn(noted.url))?.notes).toBe(noted.notes)
  const conversations = count((await agentKindState())?.archiveCount)
  expect(conversations).toBeGreaterThan(0)
  expect(readControl().appLock?.enabled).toBe(true)

  // Cut off halfway, as a sync tool or a power cut during a write leaves it.
  const whole = readFileSync(controlPath())
  const damaged = whole.subarray(0, Math.floor(whole.length / 2))
  writeFileSync(controlPath(), damaged)
  await killAndRestartApp()
  const screen = await openAccessScreen(page)
  await expect(
    screen.getByRole('heading', {
      name: 'The archive’s settings file is damaged',
    }),
  ).toBeVisible()
  await expect(screen).toContainText(
    'PathKeep can’t make sense of the archive’s settings file (config.json), so it didn’t open the archive or change anything. Your history’s files are still there. Rebuild the settings file, or restore from a safety copy.',
  )
  expect(await archiveAccess()).toMatchObject({
    state: 'needsRecovery',
    recoveryOnly: true,
    code: 'archive-control-invalid',
  })
  const restoring = screen.getByRole('region', {
    name: 'Restore from a safety copy',
  })
  await expect(restoring).toContainText(
    'Browsing history goes back to how it was when the copy was made. The archive keeps its own password and encryption, and saved Agent conversations aren’t touched. The files the restore replaces are kept as a safety copy.',
  )
  await restoring.locator(`[id="access-copy-${oldCopy!.id}"]`).click()
  await restoring.getByLabel('Password of this copy').fill(expected.password)
  const before = folderFingerprint()
  const restore = restoring.getByRole('button', {
    name: 'Restore',
    exact: true,
  })
  await restore.click()

  // The archive is encrypted and can't be opened, so the restore needs its
  // current password to keep that encryption; asking changed nothing.
  await expect(
    restoring.getByText(
      'The archive is encrypted, so PathKeep needs its current password to keep its encryption.',
    ),
  ).toBeVisible({ timeout: 120_000 })
  const current = restoring.getByLabel('The archive’s current password')
  await expect(current).toBeVisible()
  await expect(restoring.getByRole('alert')).toHaveCount(0)
  expect(folderFingerprint(), 'asking changed nothing').toEqual(before)
  await testInfo.attach('the restore asks for the archive’s current password', {
    body: await page.screenshot({ fullPage: true }),
    contentType: 'image/png',
  })

  // A wrong one is refused, and changes nothing either.
  await current.fill('not the password')
  await restore.click()
  await expect(restoring.getByRole('alert')).toHaveText(
    'One of the passwords doesn’t open it. Check the archive’s current password and this copy’s password.',
    { timeout: 120_000 },
  )
  await expect(
    restoring.getByRole('button', {
      name: 'The archive’s current password doesn’t open it at all?',
    }),
  ).toBeVisible()
  expect(folderFingerprint(), 'a wrong password changed nothing').toEqual(
    before,
  )
  await testInfo.attach('a wrong current password', {
    body: await page.screenshot({ fullPage: true }),
    contentType: 'image/png',
  })

  await current.fill(MOVE_FILE_PASSWORD)
  await restore.click()
  await expect(
    restoring.getByText(
      'Browsing history restored. Restart PathKeep to open the archive.',
    ),
  ).toBeVisible({ timeout: 600_000 })
  await expect(
    restoring.getByRole('button', { name: 'Restart PathKeep' }),
  ).toBeVisible()
  await testInfo.attach('restored from the safety copy', {
    body: await page.screenshot({ fullPage: true }),
    contentType: 'image/png',
  })
  expect(readControl().archiveMode).toMatchObject({ mode: 'Encrypted' })
  // App Lock is this computer's, and stays on though the settings file it
  // was recorded in couldn't be read.
  expect(readControl().appLock?.enabled).toBe(true)

  // The restart button restarts the desktop itself, which the E2E launcher
  // can't follow; the launcher restarts it instead.
  await killAndRestartApp()
  await loadFresh(page, '/#/settings/storage')
  await expect(
    page.getByRole('heading', { name: 'PathKeep is locked' }),
  ).toBeVisible({ timeout: 300_000 })
  await enterApp(
    page,
    MOVE_FILE_PASSWORD,
    page.getByRole('heading', { name: 'Storage' }),
  )
  await expect(accessScreen(page)).toHaveCount(0)
  // The copy's browsing history: every visit, and no stars or note yet.
  expect(await openArchiveVisitTotal()).toBe(expected.totalVisits)
  expect(await stars()).toEqual([])
  expect((await noteOn(noted.url))?.notes ?? '').toBe('')
  // The archive's own password and conversations.
  expect(await opensArchive(MOVE_FILE_PASSWORD)).toBe(true)
  expect(await opensArchive(expected.password)).toBe(false)
  expect(count((await agentKindState())?.archiveCount)).toBe(conversations)
  // What the restore replaced is kept, the damaged settings file with it.
  // Without a settings file that can be read it can't be restored from.
  const kept = (await safetyCopies()).filter(
    (copy) => copy.sourceOp === 'restore' && !copiesBefore.includes(copy.path),
  )
  expect(kept).toHaveLength(1)
  expect(kept[0].verifiedOpenable).toBe(false)
  expect(readFileSync(path.join(kept[0].path, 'config.json'))).toEqual(damaged)
})

test('a PathKeep 0.5 archive without its Ask chats file starts them empty and opens', async ({
  page,
}, testInfo) => {
  test.setTimeout(900_000)
  const expected = v05Expected()
  await page.goto('/#/settings/storage')
  await enterApp(
    page,
    MOVE_FILE_PASSWORD,
    page.getByRole('heading', { name: 'Storage' }),
  )
  // Delete all data the way a user does, then PathKeep 0.5.0's folder.
  await page.getByRole('button', { name: 'Delete…' }).click()
  const wipe = page.getByRole('dialog', { name: 'Delete all data?' })
  await wipe.getByRole('textbox').fill('DELETE')
  await wipe.getByRole('button', { name: 'Delete forever' }).click()
  await expect(
    page.getByRole('heading', { name: 'Keep what gets deleted automatically' }),
  ).toBeVisible({ timeout: 60_000 })
  execFileSync('tar', [
    '-xzf',
    path.join(V05_FIXTURE, 'data.tar.gz'),
    '-C',
    dataRoot(),
  ])
  const askFile = path.join(dataRoot(), 'derived', 'agent.db')
  expect(existsSync(askFile)).toBe(true)
  for (const companion of ['', '-wal', '-shm', '-journal'])
    rmSync(askFile + companion, { force: true })

  await killAndRestartApp()
  const screen = await openAccessScreen(page)
  await expect(
    screen.getByRole('heading', { name: 'A file of the archive is missing' }),
  ).toBeVisible()
  await expect(screen).toContainText(
    'The file that holds your Ask chats is missing, so this version won’t open the archive.',
  )
  const access = await archiveAccess()
  expect(access).toMatchObject({
    state: 'needsRecovery',
    code: 'archive-store-missing',
  })
  expect(access.detail?.replaceAll('\\', '/')).toMatch(/derived\/agent\.db$/)
  await testInfo.attach('the Ask chats file is missing', {
    body: await page.screenshot({ fullPage: true }),
    contentType: 'image/png',
  })

  const make = screen.getByRole('button', { name: 'Make it empty' })
  await make.click()
  const password = screen.getByLabel('The archive’s current password')
  await expect(password).toBeVisible({ timeout: 60_000 })
  expect(existsSync(askFile)).toBe(false)
  await password.fill(expected.password)
  await make.click()
  await expect(
    screen.getByText('Done. Restart PathKeep to open the archive.'),
  ).toBeVisible({ timeout: 120_000 })
  expect(existsSync(askFile)).toBe(true)
  // Still PathKeep 0.5.0's form: bringing it up is the ordinary start's job.
  expect(readControl().archiveMode).toBe('Encrypted')

  await killAndRestartApp()
  await loadFresh(page, '/')
  await enterApp(page, expected.password)
  expect(await openArchiveVisitTotal()).toBe(expected.totalVisits)
  // The Ask chat PathKeep 0.5.0 had was in the file that went missing.
  const asked = await backend<{ conversations: unknown[] }>(
    'list_ai_conversations',
    { request: { limit: 20 } },
  )
  expect(asked.conversations).toEqual([])
  expect(readControl().archiveMode).toMatchObject({
    compatibility: { revision: 1 },
  })
})

test('a “Delete all data” PathKeep 0.5 left unfinished is finished only after the word is typed', async ({
  page,
}, testInfo) => {
  test.setTimeout(600_000)
  const expected = v05Expected()
  await page.goto('/')
  await enterApp(page, expected.password)
  const store = path.join(dataRoot(), 'archive', 'history-vault.db')
  expect(existsSync(store)).toBe(true)

  // What PathKeep 0.5's "Delete all data" leaves when it stops partway: its
  // record, no settings file (it deletes that first), and the rest.
  const marker = path.join(dataRoot(), '.pk-wipe-in-progress.json')
  rmSync(controlPath())
  writeFileSync(marker, JSON.stringify({ providerIds: [], schedule: null }))
  await killAndRestartApp()
  const screen = await openAccessScreen(page)
  await expect(
    screen.getByRole('heading', {
      name: 'A “Delete all data” from PathKeep 0.5 didn’t finish',
    }),
  ).toBeVisible()
  await expect(screen).toContainText(
    'Copy the data folder somewhere safe before you do anything else.',
  )
  expect(await archiveAccess()).toMatchObject({
    state: 'needsRecovery',
    code: 'archive-wipe-confirmation-required',
  })
  // Nothing else is offered for it, and the start deleted nothing.
  await expect(
    screen.getByRole('heading', { name: 'Restore from a safety copy' }),
  ).toHaveCount(0)
  const before = folderFingerprint()
  expect(existsSync(marker)).toBe(true)
  expect(existsSync(store)).toBe(true)
  await testInfo.attach('PathKeep 0.5’s unfinished deletion', {
    body: await page.screenshot({ fullPage: true }),
    contentType: 'image/png',
  })

  // Asked again, with the folder and the word; anything else isn't enough.
  await screen.getByRole('button', { name: 'Finish deleting…' }).click()
  const confirm = page.getByRole('dialog', {
    name: 'Finish deleting everything?',
  })
  await expect(
    confirm.locator('[data-path]').filter({ hasText: dataRoot() }),
  ).toHaveCount(1)
  const deleteForever = confirm.getByRole('button', { name: 'Delete forever' })
  const word = confirm.getByLabel('Type DELETE to confirm')
  await expect(deleteForever).toBeDisabled()
  await word.fill('delete')
  await expect(deleteForever).toBeDisabled()
  await testInfo.attach('finishing it, before the word', {
    body: await confirm.screenshot(),
    contentType: 'image/png',
  })
  await confirm.getByRole('button', { name: 'Cancel' }).click()
  await expect(confirm).toHaveCount(0)
  expect(folderFingerprint(), 'cancelling deleted nothing').toEqual(before)

  await screen.getByRole('button', { name: 'Finish deleting…' }).click()
  await confirm.getByLabel('Type DELETE to confirm').fill('DELETE')
  await confirm.getByRole('button', { name: 'Delete forever' }).click()

  // Setup again, as after "Delete all data". Where only the recovery
  // commands answered, the app restarts first (the launcher does it here).
  const welcome = page.getByRole('heading', {
    name: 'Keep what gets deleted automatically',
  })
  const restart = page.getByRole('button', { name: 'Restart PathKeep' })
  await expect(welcome.or(restart).first()).toBeVisible({ timeout: 120_000 })
  if (await restart.isVisible()) {
    await killAndRestartApp()
    await loadFresh(page, '/')
  }
  await expect(welcome).toBeVisible({ timeout: 60_000 })
  expect(existsSync(marker)).toBe(false)
  expect(existsSync(store)).toBe(false)
  expect(await archiveAccess()).toMatchObject({
    state: 'notInitialized',
    recoveryOnly: false,
  })
})
