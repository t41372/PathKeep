/**
 * Home's alerts (archive.md: a failing automatic backup and an archive
 * password at risk must not stay hidden in Backup or Security).
 *
 * Proves:
 * - With the archive as first-run left it (encrypted, its password in the
 *   keychain, no automatic-backup trouble) Home shows no alerts.
 * - A failed automatic backup, recorded the way the scheduled worker records
 *   it, shows on Home with what it means and leads to the automatic-backup
 *   card in Settings › Schedule and background work; once a later
 *   run succeeds, the alert is gone.
 * - Taking the password out of the keychain in Settings → Security shows on
 *   Home that only the user has it. "Save it in the keychain" leads back to
 *   Security, and saving it there clears the alert. On a computer with no
 *   keychain (the test keyring made unavailable) neither that alert nor the
 *   one saying the keychain is gone links to Security, where nothing can fix
 *   it. Taken out again, "I keep it safe" clears it for good, also after a
 *   reload.
 * - A scheduled wake records each kind's result apart (`agent-history.md`
 *   §6). When browsing history didn't save everything and Agent
 *   conversations were backed up, Home's alert names browsing history, once;
 *   a later wake where only Agent conversations backed up (browsing wasn't
 *   due) keeps it; Settings › Schedule and background work › Details names
 *   the kind under Problems and lists each kind's result under the wake; a
 *   wake where both backed up clears it.
 *
 * - A browser the system won't let PathKeep read is named, whichever it is
 *   and however many others are read: Chrome's folder closed while Firefox
 *   is read (before, only Safari was ever named, and only when no browser
 *   was found). Home names Google Chrome and leads to Backup, whose notice
 *   names it with the way to allow it (macOS: Full Disk Access; elsewhere
 *   its folder, named under each chosen profile). Once it can be read again,
 *   a rescan clears both. Not checked where the account reads folders closed
 *   to it (root).
 *
 * Leaves the password in the keychain: the restart project reopens the
 * archive from it. Removes the wakes it records, so the ledger is as the
 * first test left it.
 */
import {
  chmodSync,
  mkdirSync,
  readdirSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs'
import path from 'node:path'
import { expect, test, type Page } from '@playwright/test'
import { fixture } from './support/fixture'

/** first-run's; security.spec changes it later. */
const ARCHIVE_PASSWORD = 'correct horse battery'

const alerts = (page: Page) =>
  page.getByRole('region', { name: 'Needs your attention' })

/** Home, read afresh: the scheduler's status is otherwise kept for a minute. */
async function openHome(page: Page) {
  await page.goto('/#/')
  await page.reload()
  // The page has loaded once its stat cards are there.
  await expect(page.getByText('Saved visits', { exact: true })).toBeVisible()
}

const attemptsDirectory = () =>
  path.join(fixture().dirs.projectRoot, 'schedule', 'attempts')

/** One run of the scheduled worker, as it records it in the attempt ledger. */
function recordScheduledRun(
  id: string,
  at: Date,
  outcome: 'failed' | 'success',
) {
  const directory = attemptsDirectory()
  mkdirSync(directory, { recursive: true })
  writeFileSync(
    path.join(directory, `attempt-${id}.json`),
    JSON.stringify({
      id,
      startedAt: at.toISOString(),
      finishedAt: new Date(at.getTime() + 2_000).toISOString(),
      outcome,
      phase: outcome === 'failed' ? 'backup' : 'finished',
      reasonCode: outcome === 'failed' ? 'backup-failed' : 'backup-succeeded',
      detail:
        outcome === 'failed' ? 'Chrome history could not be copied' : null,
      runId: null,
    }),
  )
}

type KindOutcome = 'success' | 'partial' | 'skipped'

/**
 * One wake of the scheduled worker as it records it now: each kind's part
 * apart, and the wake's own outcome from them (partial when something was
 * saved and something missed, else success when a kind backed up).
 */
function recordScheduledWake(
  id: string,
  at: Date,
  kinds: { browsing: KindOutcome; agent: KindOutcome },
) {
  const part = (kind: 'browsing' | 'agent-history', outcome: KindOutcome) => ({
    kind,
    outcome,
    savedOrConfirmed: outcome !== 'skipped',
    missed: outcome === 'partial',
    reasonCode:
      outcome === 'success'
        ? 'backup-succeeded'
        : outcome === 'partial'
          ? 'backup-incomplete'
          : 'not-due',
    runRef: null,
  })
  const results = [
    part('browsing', kinds.browsing),
    part('agent-history', kinds.agent),
  ]
  const directory = attemptsDirectory()
  mkdirSync(directory, { recursive: true })
  writeFileSync(
    path.join(directory, `attempt-${id}.json`),
    JSON.stringify({
      id,
      startedAt: at.toISOString(),
      finishedAt: new Date(at.getTime() + 2_000).toISOString(),
      outcome: results.some((result) => result.missed) ? 'partial' : 'success',
      phase: 'finished',
      reasonCode: null,
      detail: null,
      runId: null,
      kindResults: results,
    }),
  )
}

/** The test keyring answers as a keychain that isn't there, or is again. */
function keychainAvailable(available: boolean) {
  const marker = path.join(fixture().dirs.keyring, 'unavailable')
  if (available) rmSync(marker, { force: true })
  else writeFileSync(marker, '')
}

async function keychainSwitch(page: Page) {
  await page.goto('/#/settings/security')
  return page.getByRole('switch', { name: 'Save password in the keychain' })
}

async function takeOutOfKeychain(page: Page) {
  const toggle = await keychainSwitch(page)
  await expect(toggle).toBeChecked()
  await toggle.click()
  // The key is gone and the setting saved; the switch turns off last.
  await expect(toggle).not.toBeChecked()
}

async function saveInKeychain(page: Page) {
  const toggle = page.getByRole('switch', {
    name: 'Save password in the keychain',
  })
  await toggle.click()
  const dialog = page.getByRole('dialog', {
    name: 'Save password in the keychain',
  })
  await dialog.getByLabel('Archive password').fill(ARCHIVE_PASSWORD)
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(dialog).toBeHidden()
  await expect(toggle).toBeChecked()
}

test('Home shows what needs fixing and where, and nothing once it is fixed', async ({
  page,
}) => {
  await openHome(page)
  await expect(alerts(page)).toHaveCount(0)

  // A scheduled backup that just failed. Home reports the newest run, and
  // schedule-refresh has already put a real successful one in the ledger,
  // so this failure has to come after it.
  recordScheduledRun('e2e-1', new Date(Date.now() - 2_000), 'failed')
  await openHome(page)
  const failed = alerts(page).getByRole('listitem').filter({
    hasText: 'The last automatic backup failed',
  })
  await expect(failed).toContainText(
    'New history is not saved until this is fixed.',
  )
  await failed.getByRole('link', { name: 'Open schedule settings' }).click()
  await expect(page).toHaveURL(/#\/settings\/background$/)

  // The next run went through.
  recordScheduledRun('e2e-2', new Date(Date.now() - 1_000), 'success')
  await openHome(page)
  await expect(alerts(page)).toHaveCount(0)

  try {
    // The keychain the password is kept in goes away (as on a Linux without
    // a secret service). Nothing in PathKeep brings it back, so no link.
    keychainAvailable(false)
    await openHome(page)
    const gone = alerts(page).getByRole('listitem').filter({
      hasText: 'The keychain isn’t available',
    })
    await expect(gone).toContainText('asks for it every time it starts')
    await expect(gone.getByRole('link')).toHaveCount(0)
    keychainAvailable(true)
    await openHome(page)
    await expect(alerts(page)).toHaveCount(0)

    // The password leaves the keychain: only the user has it now.
    await takeOutOfKeychain(page)
    await openHome(page)
    const risk = alerts(page).getByRole('listitem').filter({
      hasText: 'Only you have the archive password',
    })
    await expect(risk).toBeVisible()
    await risk.getByRole('link', { name: 'Save it in the keychain' }).click()
    await expect(page).toHaveURL(/#\/settings\/security$/)
    await saveInKeychain(page)
    await openHome(page)
    await expect(alerts(page)).toHaveCount(0)

    // Out again, on a computer with no keychain: Security can't save it, so
    // Home doesn't send the user there.
    await takeOutOfKeychain(page)
    keychainAvailable(false)
    await openHome(page)
    const nowhere = alerts(page).getByRole('listitem').filter({
      hasText: 'Only you have the archive password',
    })
    await expect(nowhere).toContainText(
      'this computer has no keychain to save its password in',
    )
    await expect(nowhere.getByRole('link')).toHaveCount(0)
    await expect(await keychainSwitch(page)).toBeDisabled()
    await expect(
      page.getByText('The system keychain is not available on this computer.'),
    ).toBeVisible()
    keychainAvailable(true)
    await openHome(page)
    await expect(
      alerts(page).getByRole('link', { name: 'Save it in the keychain' }),
    ).toBeVisible()

    // The user says they keep it safe.
    await alerts(page)
      .getByRole('listitem')
      .filter({ hasText: 'Only you have the archive password' })
      .getByRole('button', { name: 'I keep it safe' })
      .click()
    await expect(alerts(page)).toHaveCount(0)
    await openHome(page)
    await expect(alerts(page)).toHaveCount(0)
  } finally {
    // The rest of the suite reopens the archive from the keychain.
    keychainAvailable(true)
    const toggle = await keychainSwitch(page)
    await expect(toggle).toBeVisible()
    if (!(await toggle.isChecked())) await saveInKeychain(page)
  }
})

test('a kind that needs a look after an automatic backup is named, and another kind’s success leaves it', async ({
  page,
}, testInfo) => {
  const ids = ['e2e-kinds-1', 'e2e-kinds-2', 'e2e-kinds-3']
  // Newer than every wake the test before recorded.
  const now = Date.now()
  const incomplete =
    'The last automatic backup of browsing history was incomplete'
  try {
    await openHome(page)
    await expect(alerts(page)).toHaveCount(0)

    // Browsing history didn't save everything; Agent conversations did.
    recordScheduledWake(ids[0], new Date(now - 900), {
      browsing: 'partial',
      agent: 'success',
    })
    await openHome(page)
    const named = alerts(page).getByRole('listitem')
    await expect(named).toHaveCount(1)
    await expect(named).toContainText(incomplete)
    await expect(named).toContainText(
      'Open the latest run for details, then try backing up again.',
    )

    // A later wake backs up only Agent conversations (browsing wasn't due):
    // browsing still needs a look.
    recordScheduledWake(ids[1], new Date(now - 600), {
      browsing: 'skipped',
      agent: 'success',
    })
    await openHome(page)
    await expect(alerts(page).getByRole('listitem')).toHaveCount(1)
    await expect(alerts(page)).toContainText(incomplete)

    // The schedule's details name the kind, and list each kind's part of
    // the newest wake.
    await alerts(page)
      .getByRole('link', { name: 'Open schedule settings' })
      .click()
    await expect(page).toHaveURL(/#\/settings\/background$/)
    await page
      .getByRole('heading', { name: 'Automatic backup' })
      .locator('xpath=ancestor::section[1]')
      .getByRole('button', { name: 'Details' })
      .click()
    const details = page.getByRole('dialog', {
      name: 'Automatic backup details',
    })
    await expect(details.locator('li[data-issue-kind="browsing"]')).toHaveText(
      new RegExp(`^${incomplete}`),
    )
    await expect(details.locator('li[data-issue-kind]')).toHaveCount(1)
    const newest = details
      .getByRole('list', { name: 'Each kind of data in this run' })
      .first()
    await expect(newest.locator('li[data-kind="browsing"]')).toHaveText(
      'Browsing history: Not due yet',
    )
    await expect(newest.locator('li[data-kind="agent-history"]')).toHaveText(
      'Agent conversations: Backed up',
    )
    await testInfo.attach('the schedule’s details naming the kind', {
      body: await details.screenshot(),
      contentType: 'image/png',
    })
    await page.keyboard.press('Escape')

    // Both kinds back up: nothing needs a look.
    recordScheduledWake(ids[2], new Date(now - 300), {
      browsing: 'success',
      agent: 'success',
    })
    await openHome(page)
    await expect(alerts(page)).toHaveCount(0)
  } finally {
    for (const id of ids)
      rmSync(path.join(attemptsDirectory(), `attempt-${id}.json`), {
        force: true,
      })
  }
  await openHome(page)
  await expect(alerts(page)).toHaveCount(0)
})

test('a browser the system refuses is named on Home and in Backup, and both clear once it can be read', async ({
  page,
}) => {
  const chrome = fixture().chromeUserDataRoot
  const mode = statSync(chrome).mode & 0o777
  const mac = process.platform === 'darwin'
  const sources = page
    .getByRole('heading', { name: 'Sources' })
    .locator('xpath=ancestor::section[1]')
  const notice = sources.getByText(
    mac
      ? 'Allow Full Disk Access to back up Google Chrome'
      : 'PathKeep can’t read Google Chrome',
    { exact: true },
  )
  const refusedAlert = alerts(page)
    .getByRole('listitem')
    .filter({ hasText: 'PathKeep can’t read Google Chrome' })
  chmodSync(chrome, 0o000)
  try {
    let closed = true
    try {
      readdirSync(chrome)
      closed = false
    } catch {
      // Closed to this account, as intended.
    }
    test.skip(
      !closed,
      'This account reads folders closed to it (root), so access can’t be refused here.',
    )

    await openHome(page)
    await expect(refusedAlert).toContainText(
      mac
        ? 'macOS keeps their history from PathKeep until it has Full Disk Access'
        : 'The system doesn’t let PathKeep open their folders',
    )
    await expect(alerts(page)).not.toContainText('Safari')
    if (mac) {
      // The fix is in System Settings, so the alert's button opens that. A
      // test doesn't open it on the computer it runs on: the button is
      // there, and Backup is opened by its address.
      await expect(
        refusedAlert.getByRole('button', { name: 'Open System Settings' }),
      ).toBeVisible()
      await page.goto('/#/browsing/backup')
    } else {
      await refusedAlert.getByRole('link', { name: 'Open Backup' }).click()
    }
    await expect(page).toHaveURL(/#\/browsing\/backup$/)
    await expect(notice).toBeVisible()
    if (mac) {
      await expect(sources.getByRole('button', { name: 'Grant' })).toBeVisible()
    }
    // Both chosen Chrome profiles stay listed and say why; Firefox is read.
    // The browser's own row holds its profiles' rows, so it is left out.
    for (const profile of ['Personal', 'Work']) {
      const row = sources
        .getByRole('listitem')
        .filter({
          has: page.getByRole('switch', {
            name: `Back up Google Chrome ${profile}`,
          }),
        })
        .filter({ hasNot: page.getByRole('list') })
      await expect(row).toContainText(
        mac
          ? 'macOS keeps this history from PathKeep until it has Full Disk Access.'
          : `PathKeep isn’t allowed to read ${chrome}.`,
      )
    }
    await expect(
      sources.getByRole('switch', { name: 'Back up Firefox default-release' }),
    ).toBeChecked()
  } finally {
    chmodSync(chrome, mode)
  }

  // Readable again: a rescan finds Chrome, and nothing names it any more.
  await sources.getByRole('button', { name: 'Rescan' }).first().click()
  await expect(notice).toBeHidden()
  await openHome(page)
  await expect(refusedAlert).toBeHidden()
})
