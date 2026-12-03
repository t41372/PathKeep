/**
 * Agent work time of a Codex Desktop conversation whose tasks are days
 * apart (`agent-history.md` §1.4, §1.5, §2.2, §2.3, §4.7), on the archive
 * the agent projects left.
 *
 * The fixture's `codexDesktopTasks` conversation is alone in its project
 * and holds three tasks. Codex wrote its own window on each task's end
 * record. The second and third tasks start with the two records Codex
 * Desktop writes about the app's open page, before the person's message.
 * Those records are tool output, but nobody was working: the days before
 * them are idle. The second task also has a message the person sent while
 * it ran, a minute after the work before it had stopped, and the person
 * stopped the third.
 *
 * Proves, against the fixture's numbers (worked out from what it wrote,
 * see `CodexDesktopTasksScene`) and the backend's report for the same
 * choices:
 * - Insights for all time, filtered to the project, give the Agent work
 *   time and Agent-hours of the turns alone. The records at a task's
 *   start don't move the end of the turn before it, which Codex had ended,
 *   and the message sent while a task still ran stays in that task's turn,
 *   which keeps Codex's time;
 * - the year has no work on the days between the tasks, and each task's
 *   day has that task's work;
 * - ⓘ says how many conversations' turn times the tool recorded: one of
 *   one, since Codex timed every task;
 * - the reader gives one turn per task, each with one footer and Codex's
 *   time, and the message sent mid-task as the person's, in that task's
 *   turn; the context Codex labels as its own (AGENTS.md and the
 *   environment) is the tool's.
 * Changes nothing in the archive; the saved range is put back.
 */
import { expect, test } from '@playwright/test'
import {
  agentChat,
  durationText,
  infoRow,
  openChat,
  openInfo,
  rowText,
  personRows,
  toolRows,
  readerMenu,
  savedChat,
  turnFooters,
  wireInfo,
  wireTranscript,
} from './support/agent-chats'
import {
  expectCalendar,
  expectWorkHow,
  hoursText,
  kpi,
  openInsights,
  setPreferences,
  wireInsights,
  wirePreferences,
} from './support/agent-insights'
import { wireProjectList } from './support/agent-projects'
import { fixture } from './support/fixture'

test('Agent work time leaves out the idle days between a Codex Desktop conversation’s tasks', async ({
  page,
}, testInfo) => {
  test.setTimeout(240_000)
  const { agents } = fixture()
  const scene = agents.scenes.codexDesktopTasks
  const folder = agents.projects.find(
    (project) => project.key === scene.project,
  )!.folder
  const turns = scene.turns.length
  expect(turns, 'one turn per task').toBe(scene.tasks.length)
  expect(scene.recordedTurns, 'Codex timed every task').toBe(turns)
  const messages = scene.turns.reduce((sum, turn) => sum + turn.messages, 0)
  expect(messages, 'a message sent while a task ran').toBeGreaterThan(turns)
  const before = await wirePreferences()
  try {
    await setPreferences({ range: 'all' })

    // The project holds this conversation alone, so its numbers are the
    // conversation's.
    const project = (await wireProjectList()).items.find(
      (item) => item.mainFolder === folder,
    )
    expect(project, 'the conversation’s folder is a project').toBeDefined()
    expect(project!.conversationCount, 'only this conversation').toBe(1)
    const projectId = project!.id
    const report = await wireInsights({ range: 'all', projectId })
    expect(report.overview.conversationCount).toBe(1)

    // Agent work time and Agent-hours add up the turns: minutes, not the
    // days between the tasks.
    await openInsights(page, `?project=${encodeURIComponent(projectId)}`)
    await expect(page.getByText('Only this project:')).toContainText(
      project!.displayName,
    )
    const work = kpi(page, 'Agent work time')
    await expect(work).toBeVisible()
    await testInfo.attach('Insights of the project, all time', {
      body: await page.screenshot({ fullPage: true }),
      contentType: 'image/png',
    })
    await expect(work).toContainText(hoursText(scene.agentWorkMs))
    await expect(work).toContainText(`Agent-hours ${hoursText(scene.summedMs)}`)
    expect(report.overview.agentBusyMs).toBe(scene.agentWorkMs)
    expect(report.overview.agentSummedMs).toBe(scene.summedMs)

    // ⓘ counts conversations, and Codex timed every turn of this one.
    expect(report.overview.recordedDurationConversations).toBe(1)
    expect(report.overview.mixedDurationConversations).toBe(0)
    await expectWorkHow(page, report.overview)

    // The year: every day from the first task to the last, in the zone
    // Insights count days in. The days between the tasks have none.
    const { days, perDay } = await expectCalendar(page, testInfo, {
      pieces: scene.turns.map((turn) => ({
        start: turn.startedAt,
        end: turn.startedAt + turn.durationMs,
      })),
      projectId,
      zone: report.started.timeZone,
    })
    // The first gap is over five days, so at least four whole days in any zone.
    expect(
      days.filter((day) => !perDay.has(day)).length,
      'whole idle days between the tasks',
    ).toBeGreaterThanOrEqual(4)

    // The reader: one turn per task, each timed by Codex, and the message
    // sent mid-task in its task's turn.
    const chat = await savedChat(agentChat(scene.conversation))
    await openChat(page, chat.id)
    const panel = await openInfo(page)
    await expect(infoRow(panel, 'Agent work')).toContainText(
      'The turn times Codex recorded, added up',
    )
    await expect(infoRow(panel, 'Back and forth')).toContainText(
      `${turns} turns ·`,
    )
    await testInfo.attach('the reader’s info panel', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
    const info = await wireInfo(chat.id)
    expect(info.own.turns).toBe(turns)
    expect(info.own.messages).toBe(messages)
    expect(info.own.recordedTurns).toBe(turns)
    expect(info.own.derivedTurns).toBe(0)
    expect(info.own.unknownDurationTurns).toBe(0)
    expect(info.own.agentMs).toBe(scene.summedMs)
    expect(info.timeSource).toBe('recorded')

    const rows = await wireTranscript(chat.id)
    const footers = rows.flatMap((row) => (row.footer ? [row.footer] : []))
    expect(
      footers.map((footer) => [footer.durationSource, footer.facts.agentMs]),
      'one footer per task, with Codex’s time',
    ).toEqual(scene.turns.map((turn) => ['recorded', turn.durationMs]))
    const sent = scene.turns.flatMap((turn) => turn.prompts)
    const said = personRows(rows)
    expect(said.map(rowText), 'every message the person’s').toEqual(sent)
    // Codex labels the project's AGENTS.md and the environment as its own,
    // in one message with no other metadata.
    const context = toolRows(rows).map(rowText)
    expect(
      context,
      'the context Codex gave the model at each task is the tool’s',
    ).toContainEqual(
      expect.stringMatching(
        /^# AGENTS\.md instructions[^]*<environment_context>/,
      ),
    )
    expect(
      said.map(rowText).filter((text) => text.includes('AGENTS.md')),
    ).toEqual([])
    const perTurn = new Map<number | null, number>()
    for (const row of said)
      perTurn.set(row.turnOrdinal, (perTurn.get(row.turnOrdinal) ?? 0) + 1)
    expect(
      [...perTurn.values()],
      'each task’s messages in its one turn',
    ).toEqual(scene.turns.map((turn) => turn.messages))

    // On screen, the last task's footer has Codex's time.
    await readerMenu(page, 'Jump to the end')
    await expect(turnFooters(page).last()).toContainText(
      `This turn ${durationText(scene.turns.at(-1)!.durationMs)} ·`,
    )
  } finally {
    await setPreferences(before)
  }
})
