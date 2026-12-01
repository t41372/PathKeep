/**
 * A tool's folder deleted and made again at the same path (`agent-history.md`
 * §6): the same path, a different folder, which PathKeep reads only once it
 * is approved again. Codex's folder is moved aside and copied back, so it
 * holds the same files in a new folder.
 *
 * A backup before the folder is replaced is the baseline the last backup
 * is compared with, so an earlier spec's leftovers do not decide this one.
 *
 * Proves:
 * - the backup ends as not having saved everything; Codex's folder is
 *   `root-changed`; its source row says why and offers "Look at it again…";
 * - "Try again" on that backup on the background tasks page, which the
 *   backend answers with `previewRequired`, opens the look at that folder
 *   on the backup page (`?renew=`) instead of a dead end;
 * - the look says it is a different folder; "Approve and back up" approves
 *   it (its `directoryToken` changes) and starts a backup that reads it
 *   and ends as the baseline did;
 * - the old backup still needs a look (it cannot be retried as it was), and
 *   Dismiss puts it away.
 *
 * And, looking at a folder with "Add another folder…" before adding it
 * (`agent-history.md` §6; nothing is added, so the specs after see the
 * sources as they were):
 * - a folder chosen as Codex's that holds files, but not in a layout Codex
 *   keeps its history in, says nothing in it is backed up and which folders
 *   to choose instead;
 * - a folder chosen as Pi's whose `sessions` is a link says PathKeep doesn't
 *   follow links and to choose the folder the link points to (POSIX only:
 *   making a link on Windows needs rights the test runner may not have).
 */
import {
  cpSync,
  existsSync,
  mkdirSync,
  renameSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs'
import path from 'node:path'
import { expect, test, type Page } from '@playwright/test'
import type { AgentTool } from '../../scripts/fixtures/synthetic-agents.mjs'
import {
  agentRunWhole,
  agentSources,
  agentTasks,
  newestRunRef,
  openBackupPage,
  sourceRow,
  waitForRunAfter,
  type WireRunDetail,
} from './support/agent-backup'
import { TOOL_NAMES } from './support/agent-tools'
import { unlockIfLocked } from './support/app'
import { fixture } from './support/fixture'

const REPLACED =
  'Its folder was replaced by a different one since it was approved, so PathKeep didn’t read it. Look at it again before backing it up.'

const LAYOUT =
  'This folder has files, but they aren’t laid out the way Codex keeps its history, so nothing in it is backed up. Choose Codex’s own folder, or its sessions or archived_sessions folder.'

const LINKED =
  'Pi’s sessions folder here is a link, and PathKeep doesn’t follow links, so nothing in it is backed up. Choose the folder the link points to instead.'

/**
 * "Add another folder…": looks at `folder` as `tool`'s and returns the
 * dialog with the look's row for it; nothing is added.
 */
async function lookAtFolder(page: Page, tool: AgentTool, folder: string) {
  await openBackupPage(page)
  await page.getByRole('button', { name: 'Add another folder…' }).click()
  const dialog = page.getByRole('dialog', { name: 'Add another folder' })
  await dialog.getByLabel('Folder', { exact: true }).fill(folder)
  await dialog.getByLabel('It holds conversations of').click()
  await page
    .getByRole('option', { name: TOOL_NAMES[tool], exact: true })
    .click()
  await dialog.getByRole('button', { name: 'Look at it' }).click()
  return { dialog, row: dialog.locator(`tr[data-tool="${tool}"]`) }
}

const codexToken = async () =>
  (await agentSources()).find(
    (source) => source.tool === 'codex' && source.rootId,
  )?.directoryToken

/** How the run read Codex, by tool or by its folder (whichever it lists). */
const codexInRun = (detail: WireRunDetail) => [
  detail.perTool?.find((item) => item.tool === 'codex')?.availability,
  detail.roots?.find((item) => item.tool === 'codex')?.availability,
]

test('a folder made again at the same path is approved again, and backed up', async ({
  page,
}, testInfo) => {
  // Three whole Agent backups, each 30–45 s with the suite's index delay: on macOS the run
  // took 121 s against the default 120 s (Linux 96 s), with every backup finishing.
  test.setTimeout(240_000)
  const root = fixture().agents.roots.codex
  const aside = `${root}.before-replace`
  const attentionBefore = (await agentTasks('attention')).length
  const tokenBefore = await codexToken()
  expect(tokenBefore, 'the approved Codex folder has a token').toBeDefined()

  await openBackupPage(page)
  const before = await newestRunRef()
  await page.getByRole('button', { name: 'Back up now' }).click()
  const baseline = await waitForRunAfter(before)

  renameSync(root, aside)
  cpSync(aside, root, {
    recursive: true,
    preserveTimestamps: true,
    verbatimSymlinks: true,
  })
  let approved = false
  try {
    await page.getByRole('button', { name: 'Back up now' }).click()
    const run = await waitForRunAfter(baseline.runRef)
    expect(run.result).toBe('partial')
    expect(codexInRun(await agentRunWhole(run.runRef))).toContain(
      'root-changed',
    )

    // Its row says why, and offers to look again.
    const codex = sourceRow(page, 'codex')
    await expect(codex).toContainText('Needs a look')
    await codex.getByRole('button', { name: 'Codex: see what is kept' }).click()
    await expect(codex).toContainText(REPLACED)
    await expect(
      codex.getByRole('button', { name: 'Look at it again…' }),
    ).toBeVisible()
    await testInfo.attach('Codex’s row with its folder replaced', {
      body: await page.screenshot({ fullPage: true }),
      contentType: 'image/png',
    })

    // "Try again" cannot run it as it was: it opens the look instead.
    await page.goto('/#/tasks')
    await unlockIfLocked(page)
    const task = page
      .locator('section[data-task-group="attention"]')
      .locator(`li[data-run-ref="${run.runRef}"]`)
    await task
      .getByRole('button', { name: 'Try “Back up Agent conversations” again' })
      .click()
    await expect(page).toHaveURL(/#\/agent\/backup\?renew=/)
    const look = page.getByRole('dialog', {
      name: 'Look at Codex’s folder again',
    })
    await expect(look).toBeVisible()
    await expect(
      look.getByText(
        'This is a different folder from the one you approved. Approve it to back it up from now on.',
      ),
    ).toBeVisible({ timeout: 60_000 })
    await testInfo.attach('the look at the replaced folder', {
      body: await look.screenshot(),
      contentType: 'image/png',
    })
    const beforeNew = await newestRunRef()
    await look.getByRole('button', { name: 'Approve and back up' }).click()
    await expect(look).toBeHidden()
    approved = true
    await expect(page).not.toHaveURL(/renew=/)

    // Approved again, and backed up.
    await expect.poll(codexToken).not.toBe(tokenBefore)
    const fresh = await waitForRunAfter(beforeNew)
    expect(fresh.trigger).toBe('manual')
    expect(fresh.result).toBe(baseline.result)
    expect(codexInRun(await agentRunWhole(fresh.runRef))).not.toContain(
      'root-changed',
    )
    await expect(sourceRow(page, 'codex')).not.toContainText('Needs a look')

    // The old attempt still needs a look; Dismiss puts it away.
    await page.goto('/#/tasks')
    await unlockIfLocked(page)
    await expect(task).toBeVisible()
    await task
      .getByRole('button', {
        name: 'Dismiss “Back up Agent conversations” from Needs a look',
      })
      .click()
    await expect(task).toHaveCount(0)
    expect(await agentTasks('attention')).toHaveLength(attentionBefore)
  } finally {
    if (approved) {
      rmSync(aside, { recursive: true, force: true })
    } else if (existsSync(aside)) {
      // Put the approved folder back for the specs after this one.
      rmSync(root, { recursive: true, force: true })
      renameSync(aside, root)
    }
  }
})

test('a chosen folder that holds nothing PathKeep backs up says why before it is added', async ({
  page,
}, testInfo) => {
  const home = fixture().agents.home
  // Files, but not where Codex keeps its history: a notes folder someone
  // picked by mistake.
  const notes = path.join(home, 'codex-notes')
  // Pi's folder whose `sessions` is a link to the real sessions elsewhere.
  const linked = path.join(home, 'pi-linked')
  const target = path.join(home, 'pi-linked-target')
  const sourcesBefore = (await agentSources()).map((source) => source.rootId)
  try {
    mkdirSync(notes, { recursive: true })
    writeFileSync(
      path.join(notes, 'ideas.jsonl'),
      `${JSON.stringify({ note: 'not a Codex rollout' })}\n`,
    )
    const codex = await lookAtFolder(page, 'codex', notes)
    await expect(codex.row).toContainText(LAYOUT, { timeout: 60_000 })
    await testInfo.attach('a Codex folder in a layout PathKeep doesn’t know', {
      body: await codex.dialog.screenshot(),
      contentType: 'image/png',
    })
    await page.keyboard.press('Escape')
    await expect(codex.dialog).toBeHidden()

    if (process.platform !== 'win32') {
      mkdirSync(target, { recursive: true })
      writeFileSync(
        path.join(target, 'session.jsonl'),
        `${JSON.stringify({ type: 'session', version: 3, id: 'linked' })}\n`,
      )
      mkdirSync(linked, { recursive: true })
      symlinkSync(target, path.join(linked, 'sessions'))
      const pi = await lookAtFolder(page, 'pi', linked)
      await expect(pi.row).toContainText(LINKED, { timeout: 60_000 })
      await testInfo.attach('a Pi folder whose sessions is a link', {
        body: await pi.dialog.screenshot(),
        contentType: 'image/png',
      })
      await page.keyboard.press('Escape')
      await expect(pi.dialog).toBeHidden()
    }

    // Looking adds nothing.
    expect((await agentSources()).map((source) => source.rootId)).toEqual(
      sourcesBefore,
    )
  } finally {
    for (const folder of [notes, linked, target])
      rmSync(folder, { recursive: true, force: true })
  }
})
