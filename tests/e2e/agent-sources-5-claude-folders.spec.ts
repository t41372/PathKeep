/**
 * Claude's folders on this computer that aren't all backed up
 * (`agent-history.md` §6), on the archive the specs before left: Claude
 * Code's own folder and the Claude app's are both approved.
 *
 * Proves:
 * - a folder of Claude Code's found here but not approved, while its other
 *   folder is backed up, is listed on its row: `1 folder not added`, and
 *   expanded its path, that it isn't backed up yet, and `Look at it…`. This
 *   is what someone sees who set up the Claude app's folder and started
 *   using Claude Code in the app afterwards, which keeps its conversations
 *   in Claude Code's own folder. A backup doesn't read it;
 * - `Look at it…` looks at that folder alone, `Add` approves it, the row
 *   stops listing it, and the next backup reads it;
 * - such a folder made while the page is open (Claude Code used here for
 *   the first time) is listed once the next backup ends, without opening
 *   the page again;
 * - a Claude transcript in the app's folder outside the folders PathKeep
 *   reads (where a newer app would keep a new kind of conversation) is
 *   said in a look at that folder, a backup ends as not having saved
 *   everything and its details say why; once it is gone, `Try again`
 *   finishes that backup.
 *
 * Puts back what it changed whatever happens: Claude Code's folder where
 * it was and approved, the transcript gone, nothing left to look at.
 */
import { mkdirSync, renameSync, rmSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { expect, test, type Page } from '@playwright/test'
import {
  addAgentFolder,
  agentRun,
  agentRunWhole,
  agentSources,
  agentTasks,
  newestRunRef,
  openBackupPage,
  sourceRow,
  waitForRunAfter,
} from './support/agent-backup'
import { unlockIfLocked } from './support/app'
import { backend, fixture } from './support/fixture'

const UNADDED =
  'On this computer too, and not backed up yet. Looking at it only counts files; nothing is saved until you add it.'
const UNKNOWN_STORE_LOOK =
  'Some Claude conversations here are kept in a folder PathKeep doesn’t read yet, so they aren’t backed up. The rest are.'
const UNKNOWN_STORE_RUN =
  'The Claude app keeps some conversations in a folder PathKeep doesn’t read yet, so they weren’t saved.'

/** Approves every folder approved now except `rootId`, as another window would. */
async function dropFolder(rootId: string) {
  const { policyToken } = await backend<{ policyToken: string }>(
    'get_agent_settings',
    { request: {} },
  )
  const keep = (await agentSources()).flatMap((source) =>
    source.rootId && source.rootId !== rootId ? [source.rootId] : [],
  )
  await backend('update_agent_sources', {
    request: { expectedToken: policyToken, selectedRootIds: keep },
  })
}

async function backUpNow(page: Page) {
  const previous = await newestRunRef()
  await page.getByRole('button', { name: 'Back up now' }).click()
  return waitForRunAfter(previous)
}

const reads = async (runRef: string, folder: string) =>
  ((await agentRun(runRef)).roots ?? []).some(
    (root) => root.tool === 'claude-code' && root.path === folder,
  )

test('a Claude Code folder that isn’t added is listed, looked at and added', async ({
  page,
}, testInfo) => {
  const home = fixture().agents.roots['claude-code']
  const approved = (await agentSources()).find(
    (source) => source.tool === 'claude-code' && source.path === home,
  )
  expect(approved?.rootId).toBeTruthy()
  const baseline = (await lastAgentRun()).result
  await dropFolder(approved!.rootId!)
  let added = false
  try {
    await openBackupPage(page)
    const row = sourceRow(page, 'claude-code')
    await expect(row).toContainText('1 folder not added')
    await row
      .getByRole('button', { name: 'Claude Code: see what is kept' })
      .click()
    const unadded = row.locator('[data-unadded]')
    await expect(unadded).toHaveCount(1)
    await expect(unadded).toHaveAttribute('data-unadded', home)
    await expect(unadded).toContainText(home)
    await expect(unadded).toContainText(UNADDED)
    await testInfo.attach('Claude Code’s folder not added', {
      body: await row.screenshot(),
      contentType: 'image/png',
    })

    const before = await backUpNow(page)
    expect(await reads(before.runRef, home)).toBe(false)

    await row
      .getByRole('button', { name: `Look at ${home} before adding it` })
      .click()
    const dialog = page.getByRole('dialog', { name: 'Back up Claude Code' })
    await expect(dialog).toContainText(home, { timeout: 60_000 })
    await testInfo.attach('the look at that folder', {
      body: await dialog.screenshot(),
      contentType: 'image/png',
    })
    await dialog
      .getByRole('button', { name: 'Add', exact: true })
      .click({ timeout: 60_000 })
    await expect(dialog).toBeHidden()
    added = true
    await expect(row).not.toContainText('not added')
    expect(
      (await agentSources()).some(
        (source) => source.tool === 'claude-code' && source.path === home,
      ),
    ).toBe(true)

    const after = await backUpNow(page)
    expect(after.result).toBe(baseline)
    expect(await reads(after.runRef, home)).toBe(true)
  } finally {
    if (!added) await addAgentFolder(page, 'claude-code', home)
  }
})

test('a Claude Code folder made while the page is open is listed after the next backup', async ({
  page,
}, testInfo) => {
  const home = fixture().agents.roots['claude-code']
  const away = `${home}-away`
  const approved = (await agentSources()).find(
    (source) => source.tool === 'claude-code' && source.path === home,
  )
  expect(approved?.rootId).toBeTruthy()
  let moved = false
  try {
    await dropFolder(approved!.rootId!)
    renameSync(home, away)
    moved = true
    // The page has looked for Claude's folders, and Claude Code's isn't here.
    const looked = page.waitForResponse(
      (response) =>
        response.url().endsWith('/commands/detect_data_sources') &&
        (response.request().postData() ?? '').includes('agent-history'),
    )
    await openBackupPage(page)
    await looked
    const row = sourceRow(page, 'claude-code')
    await expect(row).toBeVisible()
    await expect(row).not.toContainText('not added')

    // Claude Code is used here for the first time: its folder is made.
    renameSync(away, home)
    moved = false
    await backUpNow(page)
    await expect(row).toContainText('1 folder not added', { timeout: 30_000 })
    await testInfo.attach('listed after the backup', {
      body: await row.screenshot(),
      contentType: 'image/png',
    })
  } finally {
    if (moved) renameSync(away, home)
    await addAgentFolder(page, 'claude-code', home)
  }
})

test('a conversation the Claude app keeps somewhere new is said, and the backup says it wasn’t saved', async ({
  page,
}, testInfo) => {
  const app = fixture().agents.roots['claude-desktop']
  const store = path.join(app, 'scratch-workspaces')
  const transcript = path.join(
    store,
    'w1/.claude/projects/-synthetic-w1/5a0c1f2e-9b7d-4c3a-8e21-6f4d2b9c7a10.jsonl',
  )
  const baseline = (await lastAgentRun()).result
  const attentionBefore = (await agentTasks('attention')).length
  mkdirSync(path.dirname(transcript), { recursive: true })
  writeFileSync(
    transcript,
    `${JSON.stringify({
      type: 'user',
      uuid: 'u1',
      sessionId: '5a0c1f2e-9b7d-4c3a-8e21-6f4d2b9c7a10',
      message: { role: 'user', content: 'kept somewhere new' },
    })}\n`,
  )
  try {
    // A look at the app's folder says it; nothing is added.
    await openBackupPage(page)
    await page.getByRole('button', { name: 'Add another folder…' }).click()
    const look = page.getByRole('dialog', { name: 'Add another folder' })
    await look.getByLabel('Folder', { exact: true }).fill(app)
    await look.getByLabel('It holds conversations of').click()
    await page.getByRole('option', { name: 'Claude Code', exact: true }).click()
    await look.getByRole('button', { name: 'Look at it' }).click()
    await expect(look).toContainText(UNKNOWN_STORE_LOOK, { timeout: 60_000 })
    await testInfo.attach('the look at the app’s folder', {
      body: await look.screenshot(),
      contentType: 'image/png',
    })
    await page.keyboard.press('Escape')
    await expect(look).toBeHidden()

    const run = await backUpNow(page)
    expect(run.result).toBe('partial')
    const detail = await agentRunWhole(run.runRef)
    expect(
      detail.warnings?.filter((w) => w.code === 'claude-unknown-store'),
    ).toEqual([expect.objectContaining({ tool: 'claude-code', path: store })])
    await page.getByRole('button', { name: 'See what happened' }).click()
    const sheet = page.getByRole('dialog')
    await expect(
      sheet.getByRole('region', { name: 'Not saved' }),
    ).toContainText(UNKNOWN_STORE_RUN)
    await testInfo.attach('the backup’s details', {
      body: await sheet.screenshot(),
      contentType: 'image/png',
    })
    await page.keyboard.press('Escape')

    // Gone again: trying that backup again finishes it, and nothing is left to look at.
    rmSync(store, { recursive: true, force: true })
    await page.goto('/#/tasks')
    await unlockIfLocked(page)
    const task = page
      .locator('section[data-task-group="attention"]')
      .locator(`li[data-run-ref="${run.runRef}"]`)
    await task
      .getByRole('button', { name: 'Try “Back up Agent conversations” again' })
      .click()
    const retried = await waitForRunAfter(run.runRef)
    expect(retried.result).toBe(baseline)
    await expect(task).toHaveCount(0)
    expect((await agentTasks('attention')).length).toBe(attentionBefore)
  } finally {
    rmSync(store, { recursive: true, force: true })
  }
})

/** The newest conversation backup, which this spec's backups end like. */
async function lastAgentRun() {
  const ref = await newestRunRef()
  expect(ref).toBeTruthy()
  return agentRun(ref)
}
