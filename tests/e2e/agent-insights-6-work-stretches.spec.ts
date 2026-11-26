/**
 * Agent work time of a Claude Code turn that is not one stretch of work
 * (`agent-history.md` §1.4, §1.5, §2.2, §4.7), on the archive the agent
 * projects left.
 *
 * Two conversations of one turn each, each alone in its project:
 * - `claudeDesktopWakes`, from the Claude desktop app, which records no
 *   turn times: a short answer; three days later a task notification
 *   wakes the agent; later that day an `isMeta` record after which it does
 *   nothing; four days later a message whose `promptSource` the prompt rule
 *   doesn't know, and work in which a `Write` call waits more than three
 *   hours for the person's approval;
 * - `claudeCliLoops`, from the CLI, whose `turn_duration` after each loop
 *   gives the loop's time: a little under the loop; counted from the
 *   person's message, so hours more than the loop; and a little under a
 *   loop that waited on `AskUserQuestion` for most of an hour.
 *
 * Proves, against each scene's numbers (worked out from what it wrote, see
 * `ClaudeDesktopWakesScene` and `ClaudeCliLoopsScene`) and the backend's
 * report for the same choices:
 * - Insights for all time, filtered to the project, give the turn's
 *   stretches as Agent work time and as the split sum: not the days
 *   between them, the wait for the approval or the question, or a CLI
 *   clock longer than its loop; with the tokens and the estimated cost of
 *   the turn's responses, and ⓘ says whether the tool recorded the time;
 * - the year has no work on the days between the wake-ups, and each day
 *   with a stretch has that stretch's time;
 * - the reader's turn footer and info panel give the same time, the turn
 *   and its tool calls, and where the time comes from.
 * Changes nothing in the archive; the saved choices are put back.
 */
import { expect, test, type Page, type TestInfo } from '@playwright/test'
import type {
  ClaudeCliLoopsScene,
  ClaudeDesktopWakesScene,
} from '../../scripts/fixtures/synthetic-agents.mjs'
import {
  agentChat,
  durationText,
  infoRow,
  openChat,
  openInfo,
  readerMenu,
  savedChat,
  turnFooters,
  wireInfo,
} from './support/agent-chats'
import {
  expectCalendar,
  expectProjectInsights,
  setPreferences,
  wirePreferences,
} from './support/agent-insights'
import { fixture } from './support/fixture'

/**
 * The scene's one turn in the reader: its footer's time, and the info
 * panel's time, where it comes from, the turn and its tool calls, the
 * tokens and the estimate, on screen and from the backend.
 */
async function expectTurn(
  page: Page,
  testInfo: TestInfo,
  scene: ClaudeDesktopWakesScene | ClaudeCliLoopsScene,
  source: string,
) {
  const { turn } = scene
  const chat = await savedChat(agentChat(scene.conversation))
  await openChat(page, chat.id)
  await readerMenu(page, 'Jump to the end')
  await expect(turnFooters(page).last()).toContainText(
    `This turn ${durationText(turn.agentMs)} ·`,
  )

  const panel = await openInfo(page)
  const work = infoRow(panel, 'Agent work')
  await expect(work).toContainText(durationText(turn.agentMs))
  await expect(work).toContainText(source)
  await expect(infoRow(panel, 'Back and forth')).toHaveText(
    `1 turn · ${turn.calls} tool call${turn.calls === 1 ? '' : 's'}`,
  )
  const tokens =
    turn.tokens.input +
    turn.tokens.cacheWrite +
    turn.tokens.cacheRead +
    turn.tokens.output
  await expect(panel).toContainText(tokens.toLocaleString('en-US'))
  await testInfo.attach(`the reader of ${scene.conversation}`, {
    body: await page.screenshot(),
    contentType: 'image/png',
  })

  const info = await wireInfo(chat.id)
  expect(info.own.agentMs).toBe(turn.agentMs)
  expect(info.own.turns).toBe(turn.turns)
  expect(info.own.calls).toBe(turn.calls)
  expect(info.own.recordedTurns).toBe(turn.source === 'recorded' ? 1 : 0)
  expect(info.own.derivedTurns).toBe(turn.source === 'derived' ? 1 : 0)
  expect(info.timeSource).toBe(turn.source)
  expect(info.own.tokens).toEqual(turn.tokens)
  expect(info.total.estimatedUsd ?? 0).toBeCloseTo(turn.estimatedUsd, 9)
}

test('a Claude desktop app turn the agent woke for days apart counts only its stretches', async ({
  page,
}, testInfo) => {
  test.setTimeout(240_000)
  const scene = fixture().agents.scenes.claudeDesktopWakes
  const before = await wirePreferences()
  try {
    await setPreferences({ range: 'all', showCost: true, estimateCost: true })
    const { project, report } = await expectProjectInsights(
      page,
      testInfo,
      scene,
    )

    // Two gaps of days, so at least four whole idle days in any zone.
    const { days, perDay } = await expectCalendar(page, testInfo, {
      pieces: scene.turn.pieces,
      projectId: project.id,
      zone: report.started.timeZone,
    })
    expect(
      days.filter((day) => !perDay.has(day)).length,
      'whole idle days between the wake-ups',
    ).toBeGreaterThanOrEqual(4)

    await expectTurn(
      page,
      testInfo,
      scene,
      'Worked out from the message times (this version doesn’t record turn times)',
    )
  } finally {
    await setPreferences(before)
  }
})

test('a Claude Code CLI turn of three loops counts each loop’s time, cut where the CLI’s clock runs longer', async ({
  page,
}, testInfo) => {
  test.setTimeout(240_000)
  const scene = fixture().agents.scenes.claudeCliLoops
  // One loop's clock runs past its loop, so the counted time is less than
  // the CLI's clocks added up.
  const clocks = scene.loops.reduce((sum, loop) => sum + loop.clockMs, 0)
  expect(scene.agentWorkMs).toBeLessThan(clocks)
  const before = await wirePreferences()
  try {
    await setPreferences({ range: 'all', showCost: true, estimateCost: true })
    const { project, report } = await expectProjectInsights(
      page,
      testInfo,
      scene,
    )
    await expectCalendar(page, testInfo, {
      pieces: scene.turn.pieces,
      projectId: project.id,
      zone: report.started.timeZone,
    })
    await expectTurn(
      page,
      testInfo,
      scene,
      'The turn times Claude Code recorded, added up',
    )
  } finally {
    await setPreferences(before)
  }
})
