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
 * it ran, and the person stopped the third.
 *
 * Proves, against the fixture's numbers (worked out from what it wrote,
 * see `CodexDesktopTasksScene`) and the backend's report for the same
 * choices:
 * - Insights for all time, filtered to the project, give the Agent work
 *   time and the split sum of the turns alone. The records at a task's
 *   start don't move the end of the turn before it, which Codex had ended,
 *   and a turn starts at the person's message, not at `task_started`;
 * - the year has no work on the days between the tasks, and each task's
 *   day has that task's work;
 * - ⓘ says how many conversations' turn times the tool recorded: none of
 *   one, since only some of this conversation's turns are recorded;
 * - the reader's info panel says how many turns' times the tool recorded:
 *   two of four, one for each task with a single message. The two turns of
 *   the task with the follow-up message are worked out from the timestamps.
 * Changes nothing in the archive; the saved range is put back.
 */
import { expect, test } from '@playwright/test'
import type { CodexDesktopTurn } from '../../scripts/fixtures/synthetic-agents.mjs'
import { agentChat, openChat, reader, savedChat } from './support/agent-chats'
import {
  dayCell,
  hoursText,
  kpi,
  openInsights,
  setPreferences,
  showYear,
  wireCalendar,
  wireInsights,
  wirePreferences,
} from './support/agent-insights'
import { wireProjectList } from './support/agent-projects'
import { backend, fixture } from './support/fixture'

interface WireInfo {
  own: {
    agentMs: number | null
    turns: number
    recordedTurns: number
    derivedTurns: number
    unknownDurationTurns: number
  }
}

function dayIn(ms: number, zone: string) {
  return new Intl.DateTimeFormat('en-CA', {
    timeZone: zone,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  }).format(ms)
}

/** Each turn's time on the day it falls on in `zone`, split at midnight. */
function workPerDay(turns: CodexDesktopTurn[], zone: string) {
  const days = new Map<string, number>()
  for (const turn of turns) {
    const end = turn.startedAt + turn.durationMs
    let at = turn.startedAt
    while (at < end) {
      // Midnight is on a whole minute in every zone.
      const next = Math.min(end, (Math.floor(at / 60_000) + 1) * 60_000)
      const day = dayIn(at, zone)
      days.set(day, (days.get(day) ?? 0) + next - at)
      at = next
    }
  }
  return days
}

/** Every day from `first` to `last` in `zone`, oldest first. */
function daysFrom(first: number, last: number, zone: string) {
  const days = new Set<string>()
  for (let at = first; at < last; at += 3_600_000) days.add(dayIn(at, zone))
  days.add(dayIn(last, zone))
  return [...days]
}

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
  const recorded = scene.recordedTurns
  expect(
    recorded > 0 && recorded < turns,
    'some turns recorded by the tool and some worked out',
  ).toBe(true)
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

    // Agent work time and the split sum add up the turns: minutes, not the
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
    const atOnce = Math.round((scene.summedMs / scene.agentWorkMs) * 10) / 10
    await expect(work).toContainText(
      `Summed ${hoursText(scene.summedMs)} · ${atOnce.toLocaleString('en-US')} at once on average`,
    )
    expect(report.overview.agentBusyMs).toBe(scene.agentWorkMs)
    expect(report.overview.agentSummedMs).toBe(scene.summedMs)

    // ⓘ counts conversations, and this one is recorded only in part.
    await work.getByRole('button', { name: 'How this is counted' }).hover()
    await expect(
      page.getByRole('tooltip').filter({ hasText: 'By the clock' }),
    ).toContainText(
      '0 of 1 conversation’s turn times were recorded by the tool',
    )
    await testInfo.attach('how Agent work time is counted', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
    await page.mouse.move(0, 0)
    expect(report.overview.recordedDurationConversations).toBe(0)
    expect(report.overview.mixedDurationConversations).toBe(1)

    // The year: every day from the first task to the last, in the zone
    // Insights count days in. The days between the tasks have none.
    const zone = report.started.timeZone
    const perDay = workPerDay(scene.turns, zone)
    const days = daysFrom(
      scene.turns[0].startedAt,
      scene.turns.at(-1)!.endedAt,
      zone,
    )
    // The first gap is over five days, so at least four whole days in any zone.
    expect(
      days.filter((day) => !perDay.has(day)).length,
      'whole idle days between the tasks',
    ).toBeGreaterThanOrEqual(4)
    const years = [...new Set(days.map((day) => Number(day.slice(0, 4))))]
    // Newest first: the calendar opens on this year and steps back.
    for (const year of years.reverse()) {
      await showYear(page, year)
      const calendar = page.getByRole('group', {
        name: `Agent work per day in ${year}`,
      })
      const wire = await wireCalendar({ year, projectId })
      for (const day of days.filter((d) => d.startsWith(`${year}-`))) {
        const busyMs = perDay.get(day) ?? 0
        const cell = dayCell({ day, busyMs, active: busyMs > 0, future: false })
        await expect(
          calendar.getByRole('button', { name: cell, exact: true }),
        ).toBeVisible()
        expect(
          wire.days.find((d) => d.day === day)?.busyMs ?? 0,
          `the backend's Agent work on ${day}`,
        ).toBe(busyMs)
      }
      await testInfo.attach(`the year ${year}`, {
        body: await calendar.screenshot(),
        contentType: 'image/png',
      })
    }

    // The reader counts turns: the tool recorded the two tasks with a
    // single message; the task with a follow-up is worked out.
    const chat = await savedChat(agentChat(scene.conversation))
    await openChat(page, chat.id)
    await reader(page)
      .getByRole('button', { name: 'Info', exact: true })
      .click()
    const panel = page.getByRole('complementary', {
      name: 'About this conversation',
    })
    await expect(panel).toContainText(
      `${recorded} of ${turns} turns’ times were recorded by the tool; the rest is worked out from the message times.`,
    )
    await testInfo.attach('the reader’s info panel', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
    const info = await backend<WireInfo>('get_agent_conversation_info', {
      request: { id: chat.id },
    })
    expect(info.own.turns).toBe(turns)
    expect(info.own.recordedTurns).toBe(recorded)
    expect(info.own.derivedTurns).toBe(turns - recorded)
    expect(info.own.unknownDurationTurns).toBe(0)
    expect(info.own.agentMs).toBe(scene.summedMs)
  } finally {
    await setPreferences(before)
  }
})
