/**
 * Agent work time with subagents (`agent-history.md` §1.4, §1.5, §2.2,
 * §2.4, §4.7), on the archive the agent projects left. A subagent is the
 * same session working: by the clock its time counts once where it
 * overlaps another agent's; in Agent-hours it counts as an agent of its
 * own.
 *
 * Three conversations, each alone in its project:
 * - `parallel`: a Claude Code CLI turn from 10:00 to 11:00 that sends three
 *   subagents in one response at 10:10, each working until 10:50;
 * - `unsettled`: a Claude Code CLI conversation whose subagent, sent to
 *   work in the background, writes that it is waiting (a reply with no
 *   `stop_reason`) and nothing more for 30 hours, until a task
 *   notification wakes it for two minutes; then its parent is told and
 *   answers;
 * - `codex`: a Codex Desktop thread whose ten-minute task starts a
 *   subagent a minute in that works 24 minutes, long after the task ended.
 *
 * Proves, against each scene's numbers (worked out from what it wrote, see
 * `SubagentTimeScene`) and the backend's answers for the same choices:
 * - Insights for all time, filtered to the project, give Agent work time
 *   by the clock and Agent-hours with every agent's tokens and estimated
 *   cost, and ⓘ says how many agents worked at once; By project and the
 *   project list give the Agent-hours;
 * - the year calendar and the last 30 days, day by day, give the family's
 *   time by the clock and its Agent-hours: the subagent's 30 hours without
 *   a record are on no day;
 * - Longest conversations ranks the conversation by its time with its
 *   subagents, by the clock, and adds its Agent-hours;
 * - History sorted by Agent time and the reader's header give that time;
 *   the info panel gives it with the Agent-hours and its own time under
 *   it; the turn footer gives its own turn;
 * - each subagent, listed under its parent and opened from the transcript,
 *   gives its own time.
 * Changes nothing in the archive; the saved choices are put back.
 */
import {
  expect,
  test,
  type Locator,
  type Page,
  type TestInfo,
} from '@playwright/test'
import type {
  ExpectedConversation,
  ExpectedSubagent,
  SubagentFamilyScene,
  WorkPiece,
} from '../../scripts/fixtures/synthetic-agents.mjs'
import {
  agentChat,
  chatRow,
  durationText,
  infoRow,
  openHistory,
  openInfo,
  reader,
  readerMenu,
  readerRow,
  readerTitle,
  savedChat,
  turnFooters,
  wireChildren,
  wireInfo,
  wireList,
} from './support/agent-chats'
import {
  expectCalendar,
  expectProjectInsights,
  hoursText,
  setPreferences,
  wireInsights,
  wirePreferences,
} from './support/agent-insights'
import { fixture } from './support/fixture'

/** The time of `pieces` inside `[from, to)`. */
function msWithin(pieces: readonly WorkPiece[], from: number, to: number) {
  return pieces.reduce(
    (sum, { start, end }) =>
      sum + Math.max(0, Math.min(end, to) - Math.max(start, from)),
    0,
  )
}

const escaped = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')

/**
 * The scene's project in Insights: the numbers for all time, By project,
 * the project list, Longest conversations, the year calendar and each day
 * of the last 30, against the family's time by the clock and each agent's
 * pieces. Returns the project and the saved conversation.
 */
async function expectFamilyInsights(
  page: Page,
  testInfo: TestInfo,
  scene: SubagentFamilyScene,
  agents: readonly ExpectedConversation[],
) {
  const { family } = scene
  const { project, report } = await expectProjectInsights(page, testInfo, scene)
  expect(project.subagentCount).toBe(scene.subagents)
  expect(project.summedAgentMs, 'the project list’s Agent-hours').toBe(
    scene.summedMs,
  )
  const [top] = report.breakdowns.topProjects
  expect(top.project?.id).toBe(project.id)
  expect(top.summedMs).toBe(scene.summedMs)
  await expect(
    page
      .getByRole('heading', { name: 'By project', exact: true })
      .locator('xpath=ancestor::section[1]'),
  ).toContainText(hoursText(scene.summedMs))

  // Longest conversations: by the clock, its subagents' included; the
  // Agent-hours beside the turns.
  const chat = await savedChat(agentChat(scene.conversation))
  expect(report.breakdowns.longest).toHaveLength(1)
  const [longest] = report.breakdowns.longest
  expect(longest.conversationId).toBe(chat.id)
  expect(longest.agentMsInRange).toBe(family.agentMs)
  expect(longest.summedAgentMsInRange).toBe(family.summedAgentMs)
  expect(longest.ownAgentMsInRange).toBe(family.ownAgentMs)
  const row = page
    .getByRole('heading', { name: 'Longest conversations' })
    .locator('xpath=ancestor::section[1]')
    .getByRole('link')
  await expect(row).toHaveCount(1)
  await expect(row).toContainText(hoursText(family.agentMs))
  await expect(row).toContainText(
    `· Agent-hours ${hoursText(family.summedAgentMs)}`,
  )

  await expectCalendar(page, testInfo, {
    pieces: family.pieces,
    projectId: project.id,
    zone: report.started.timeZone,
  })

  // The last 30 days, a bar a day, which hold the whole scene: each day's
  // time by the clock and its Agent-hours, from the bar's own bounds.
  const days = await wireInsights({ range: '30d', projectId: project.id })
  expect(days.series.unit).toBe('day')
  expect(days.overview.agentBusyMs).toBe(family.agentMs)
  expect(days.overview.agentSummedMs).toBe(family.summedAgentMs)
  for (const bucket of days.series.buckets) {
    const at = new Date(bucket.bucketStart).toISOString()
    expect(bucket.busyMs ?? 0, `Agent work time from ${at}`).toBe(
      msWithin(family.pieces, bucket.bucketStart, bucket.bucketEnd),
    )
    expect(bucket.summedMs ?? 0, `Agent-hours from ${at}`).toBe(
      agents.reduce(
        (sum, agent) =>
          sum + msWithin(agent.pieces, bucket.bucketStart, bucket.bucketEnd),
        0,
      ),
    )
  }
  return { project, chat }
}

/**
 * The conversation in History, sorted by Agent time within its project:
 * the row's time, the reader's header, the info panel (by the clock, then
 * the Agent-hours and its own time) and its one turn's footer, on screen
 * and from the backend.
 */
async function expectFamilyReader(
  page: Page,
  testInfo: TestInfo,
  scene: SubagentFamilyScene,
  projectId: string,
  chatId: string,
) {
  const { family, parent } = scene
  const [summary] = await wireList({ projectId })
  expect(summary.id).toBe(chatId)
  expect(summary.agentMs).toBe(family.agentMs)
  expect(summary.summedAgentMs).toBe(family.summedAgentMs)
  expect(summary.ownAgentMs).toBe(family.ownAgentMs)
  await openHistory(
    page,
    `?project=${encodeURIComponent(projectId)}&sort=agentTime&chat=${encodeURIComponent(chatId)}`,
  )
  await expect(readerTitle(page)).toBeVisible()
  await expect(chatRow(page, chatId)).toContainText(hoursText(family.agentMs))
  await expect(reader(page).locator('header')).toContainText(
    `Agent ${durationText(family.agentMs)}`,
  )

  const info = await wireInfo(chatId)
  expect(info.own.agentMs).toBe(parent.agentMs)
  expect(info.total.agentMs).toBe(family.agentMs)
  expect(info.total.summedAgentMs).toBe(family.summedAgentMs)
  const panel = await openInfo(page)
  const work = infoRow(panel, 'Agent work')
  await expect(work).toHaveText(
    new RegExp(`^${escaped(durationText(family.agentMs))}\\s*With its`),
  )
  await expect(work).toContainText(
    `With its subagents. Agent-hours ${durationText(family.summedAgentMs)}; without subagents ${durationText(parent.agentMs)}`,
  )
  await testInfo.attach(`the info panel of ${scene.conversation}`, {
    body: await page.screenshot(),
    contentType: 'image/png',
  })

  await readerMenu(page, 'Jump to the end')
  await expect(turnFooters(page).last()).toContainText(
    `This turn ${durationText(parent.agentMs)} ·`,
  )
}

/**
 * Each subagent under its parent, from the backend: its own time, on its
 * card and in its own info.
 */
async function expectChildren(
  chatId: string,
  subagents: readonly (ExpectedSubagent & { title?: string })[],
) {
  const children = await wireChildren(chatId)
  expect(children).toHaveLength(subagents.length)
  for (const sub of subagents) {
    const child =
      subagents.length === 1
        ? children[0]
        : children.find((c) => c.title === sub.title)
    const name = `the subagent ${sub.title ?? sub.conversation}`
    expect(child, name).toBeDefined()
    expect(child!.agentMs, `${name}, on its card`).toBe(sub.agentMs)
    const info = await wireInfo(child!.id)
    expect(info.own.agentMs, `${name}, its own`).toBe(sub.agentMs)
    expect(info.total.summedAgentMs, `${name}, its Agent-hours`).toBe(
      sub.agentMs,
    )
  }
}

/**
 * A subagent opened from its card in the transcript's `row`: the card's
 * and the sheet's time.
 */
async function expectSubagentSheet(
  page: Page,
  testInfo: TestInfo,
  row: Locator,
  sub: ExpectedSubagent & { title: string },
) {
  // A card's title carries the subagent's id; the call beside it does not.
  const card = row
    .getByRole('button')
    .filter({ has: page.locator('[data-part^="title:"]'), hasText: sub.title })
  await expect(card).toContainText(durationText(sub.agentMs))
  await card.click()
  const sheet = page.getByRole('dialog')
  await expect(sheet.getByRole('heading', { name: sub.title })).toBeVisible()
  // "subagent · its type · its model · its time · its tokens"
  await expect(sheet).toHaveAccessibleDescription(
    new RegExp(` · ${escaped(durationText(sub.agentMs))}( · |$)`),
  )
  await testInfo.attach(`the subagent ${sub.title}`, {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await page.keyboard.press('Escape')
  await expect(sheet).toHaveCount(0)
}

test('three Claude Code subagents working at once count once by the clock and each in Agent-hours', async ({
  page,
}, testInfo) => {
  test.setTimeout(300_000)
  const scene = fixture().agents.scenes.subagentTime.parallel
  const { family, parent, children } = scene
  // The hour once by the clock; the hour and three times 40 minutes added up.
  expect(family.agentMs).toBe(parent.agentMs)
  expect(family.summedAgentMs).toBe(
    parent.agentMs + children.reduce((sum, c) => sum + c.agentMs, 0),
  )
  const before = await wirePreferences()
  try {
    await setPreferences({ range: 'all', showCost: true, estimateCost: true })
    const { project, chat } = await expectFamilyInsights(
      page,
      testInfo,
      scene,
      [parent, ...children],
    )
    await expectFamilyReader(page, testInfo, scene, project.id, chat.id)
    await expectChildren(chat.id, children)

    // Sent together, so the cards are folded under one row.
    const sent = await readerRow(page, `Sent ${children.length} subagents`)
    // The folded row adds up these subagents' own time: their agent-hours.
    await expect(sent).toContainText(
      `Agent-hours ${durationText(children.reduce((sum, c) => sum + c.agentMs, 0))}`,
    )
    await sent
      .getByRole('button', {
        name: new RegExp(`^Sent ${children.length} subagents`),
      })
      .click()
    await expectSubagentSheet(page, testInfo, sent, children[1])
  } finally {
    await setPreferences(before)
  }
})

test('a Claude Code subagent woken 30 hours after it stopped counts its two stretches, not the hours between', async ({
  page,
}, testInfo) => {
  test.setTimeout(300_000)
  const scene = fixture().agents.scenes.subagentTime.unsettled
  const { parent, subagent } = scene
  expect(subagent.pieces).toHaveLength(2)
  expect(subagent.agentMs).toBeLessThan(subagent.wokenAt - subagent.stoppedAt)
  // The subagent's own time first: its two stretches.
  await expectChildren((await savedChat(agentChat(scene.conversation))).id, [
    subagent,
  ])
  const before = await wirePreferences()
  try {
    await setPreferences({ range: 'all', showCost: true, estimateCost: true })
    const { project, chat } = await expectFamilyInsights(
      page,
      testInfo,
      scene,
      [parent, subagent],
    )
    await expectFamilyReader(page, testInfo, scene, project.id, chat.id)
    const sent = await readerRow(page, subagent.title)
    await expectSubagentSheet(page, testInfo, sent, subagent)
  } finally {
    await setPreferences(before)
  }
})

test('a Codex Desktop subagent that works on after its thread’s task ended adds that time by the clock', async ({
  page,
}, testInfo) => {
  test.setTimeout(300_000)
  const scene = fixture().agents.scenes.subagentTime.codex
  const { family, parent, subagent } = scene
  // The subagent ends after the thread's task: by the clock more than the
  // thread's own time, less than both added up.
  expect(subagent.pieces[0].end).toBeGreaterThan(parent.pieces[0].end)
  expect(family.agentMs).toBeGreaterThan(parent.agentMs)
  expect(family.agentMs).toBeLessThan(family.summedAgentMs)
  const before = await wirePreferences()
  try {
    await setPreferences({ range: 'all', showCost: true, estimateCost: true })
    const { project, chat } = await expectFamilyInsights(
      page,
      testInfo,
      scene,
      [parent, subagent],
    )
    await expectFamilyReader(page, testInfo, scene, project.id, chat.id)
    await expectChildren(chat.id, [subagent])
  } finally {
    await setPreferences(before)
  }
})
