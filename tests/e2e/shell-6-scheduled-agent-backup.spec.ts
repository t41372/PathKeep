/**
 * A scheduled backup saves Agent conversations too (`data-spaces.md` §4:
 * one schedule for every kind, each kind on its own clock). The OS wakes
 * the worker with `backup --due-only`; this spec runs that command the way
 * launchd or the task scheduler would, so it works where PathKeep installs
 * no scheduler (Linux) too.
 *
 * Proves, with Agent conversations on and a Claude Code conversation the
 * tool wrote since the last backup:
 * - once both kinds are due, each a minute after its own last backup, the
 *   worker's reply carries the conversation backup, started by the
 *   schedule, done, with the one new conversation; the browsing backup the
 *   same wake ran is in the reply too;
 * - the archive holds one conversation more, and every tool that is turned
 *   on was read, and no other;
 * - History, open in a window nobody touches while it runs, lists the new
 *   conversation on its own;
 * - the backup page lists the run, and its details say the schedule
 *   started it;
 * - the schedule's record of that wake keeps each kind's result apart:
 *   browsing history as its own backup ended, Agent conversations backed
 *   up with this run, and Agent conversations' last automatic success is
 *   this wake's; Settings › Schedule and background work › Details lists
 *   the wake with one line per kind.
 *
 * Adds the conversation to the fixture for the specs after this one
 * (`replaceAgents`); puts the saved interval back.
 */
import { execFile } from 'node:child_process'
import path from 'node:path'
import { promisify } from 'node:util'
import { expect, test } from '@playwright/test'
import { addAgentConversation } from '../../scripts/fixtures/synthetic-agents.mjs'
import type {
  AppSnapshot,
  BackupReport,
  ScheduleStatus,
} from '../../src/lib/types'
import { unlockIfLocked } from './support/app'
import {
  agentOverview,
  agentRunWhole,
  agentRuns,
  agentSources,
  count,
  newestRunRef,
  openBackupPage,
  type WireRun,
} from './support/agent-backup'
import {
  agentChat,
  chatRow,
  openHistory,
  savedChat,
} from './support/agent-chats'
import { backend, fixture, replaceAgents } from './support/fixture'

const exec = promisify(execFile)

test('a scheduled wake backs up Agent conversations too', async ({
  page,
  context,
}, testInfo) => {
  test.setTimeout(420_000)
  const { config, recentRuns } = await backend<AppSnapshot>('app_snapshot')
  // The shortest interval PathKeep allows: a minute after its last backup,
  // each kind is due again.
  await backend('save_config', { config: { ...config, dueAfterHours: 1 / 60 } })
  try {
    const before = await agentOverview()
    const previous = await newestRunRef()

    // The tool writes a conversation after the last backup.
    const known = new Set(fixture().agents.conversations.map((c) => c.key))
    const agents = addAgentConversation(fixture().agents, 'claude-code')
    const added = agents.conversations.find((c) => !known.has(c.key))!
    replaceAgents(agents)

    // History, open and left alone while the schedule runs.
    const history = await context.newPage()
    await openHistory(history)

    // Each kind keeps its own clock: conversations count from the end of
    // their last backup, browsing history from the start of its last one
    // (the spec before this one may have just run it).
    const last = Math.max(
      0,
      ...(await agentRuns()).map((run) => run.finishedAt ?? 0),
      ...recentRuns.map((run) => Date.parse(run.startedAt)),
    )
    const wait = last + 61_000 - Date.now()
    if (wait > 0) await page.waitForTimeout(wait)

    const target = (
      await exec('rustc', ['--print', 'host-tuple'])
    ).stdout.trim()
    const extension = process.platform === 'win32' ? '.exe' : ''
    const worker = path.resolve(
      'src-tauri/binaries',
      `pathkeep-worker-${target}${extension}`,
    )
    const { stdout } = await exec(worker, ['backup', '--due-only'], {
      timeout: 300_000,
    })
    await testInfo.attach('scheduled worker reply', {
      body: stdout,
      contentType: 'application/json',
    })
    const report = JSON.parse(stdout) as BackupReport & {
      agentHistory?: WireRun
    }
    expect(report.dueSkipped, 'the browsing backup ran').toBe(false)
    const run = report.agentHistory
    expect(run, 'the reply carries the conversation backup').toBeDefined()
    expect(run!.runRef).not.toBe(previous)
    expect(run!.trigger).toBe('scheduled')
    expect(run!.result).toBe('success')

    // One conversation more, read from every tool that is on.
    const detail = await agentRunWhole(run!.runRef)
    expect(count(detail.summary.newRoots)).toBe(1)
    const after = await agentOverview()
    expect(count(after.roots)).toBe(count(before.roots) + 1)
    const turnedOn = [
      ...new Set(
        (await agentSources())
          .filter((source) => source.enabled)
          .map((source) => source.tool),
      ),
    ].sort()
    expect((detail.perTool ?? []).map((tool) => tool.tool).sort()).toEqual(
      turnedOn,
    )
    const chat = await savedChat(agentChat(added.key))

    // The window that was left open lists it on its own: it is the newest.
    await expect(chatRow(history, chat.id)).toBeVisible({ timeout: 30_000 })
    await testInfo.attach('History after the scheduled backup', {
      body: await history.screenshot(),
      contentType: 'image/png',
    })

    // The backup page lists it; its details say the schedule started it.
    await openBackupPage(page)
    await page.getByRole('button', { name: /^Recent backups/ }).click()
    await page
      .locator(`li[data-run-ref="${run!.runRef}"]`)
      .getByRole('button', { name: /^Details of the backup at / })
      .click()
    const sheet = page.getByRole('dialog')
    await expect(
      sheet
        .locator('dt', { hasText: /^Started by$/ })
        .locator('xpath=following-sibling::dd[1]'),
    ).toHaveText('Scheduled')
    await testInfo.attach('the scheduled run’s details', {
      body: await sheet.screenshot(),
      contentType: 'image/png',
    })
    await page.keyboard.press('Escape')

    // The schedule's record keeps each kind's result apart; this wake is
    // the newest it has.
    const schedule = await backend<ScheduleStatus>('schedule_status', {
      platform: null,
    })
    const wake = schedule.recentAttempts?.[0]
    const agentPart = wake?.kindResults.find(
      (result) => result.kind === 'agent-history',
    )
    expect(agentPart?.runRef, 'the newest wake is this one').toBe(run!.runRef)
    expect(agentPart?.outcome).toBe('success')
    const browsingOutcome =
      report.run?.status === 'partial' ? 'partial' : 'success'
    expect(
      wake?.kindResults.find((result) => result.kind === 'browsing')?.outcome,
    ).toBe(browsingOutcome)
    expect(schedule.lastScheduledSuccessByKind?.['agent-history']).toBe(
      wake?.finishedAt,
    )

    // Its details list the wake with one line per kind (read afresh: the
    // scheduler's status is otherwise kept for a minute).
    await page.goto('/#/settings/background')
    await page.reload()
    await unlockIfLocked(page)
    const card = page
      .getByRole('heading', { name: 'Automatic backup' })
      .locator('xpath=ancestor::section[1]')
    await card.getByRole('button', { name: 'Details' }).click()
    const details = page.getByRole('dialog', {
      name: 'Automatic backup details',
    })
    const kinds = details
      .getByRole('list', { name: 'Each kind of data in this run' })
      .first()
    await expect(kinds.locator('li[data-kind="browsing"]')).toHaveText(
      `Browsing history: ${browsingOutcome === 'partial' ? 'Backup incomplete' : 'Backed up'}`,
    )
    await expect(kinds.locator('li[data-kind="agent-history"]')).toHaveText(
      'Agent conversations: Backed up',
    )
    await testInfo.attach('the wake in the schedule’s details', {
      body: await details.screenshot(),
      contentType: 'image/png',
    })
    await page.keyboard.press('Escape')
  } finally {
    const latest = await backend<AppSnapshot>('app_snapshot')
    await backend('save_config', {
      config: { ...latest.config, dueAfterHours: config.dueAfterHours },
    })
  }
})
