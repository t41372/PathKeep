/**
 * Messages sent while the agent worked, messages a program sent, and the
 * time the person was there (`agent-history.md` §1.1, §1.4, §1.6), on the
 * archive the agent projects left.
 *
 * `turnsAndPresence` puts each situation in a project of its own:
 * - `codexFollowUp`: a Codex Desktop thread of two tasks; ten minutes into
 *   the first the person sent another message while it ran, and six
 *   minutes after Codex ended it they started the second;
 * - `claudeQueued`: a Claude Code CLI turn in which the person typed a
 *   message nine minutes in, which Claude Code queued
 *   (`queued_command`, `commandMode` `prompt`, no origin);
 * - `reading`: two Claude Code conversations whose long reply the person
 *   answered six minutes after it in one and forty minutes after in the
 *   other;
 * - `programs`: `codex exec`, Codex run by Claude Code, `claude -p`, a
 *   scheduled Cowork task, and a `claude -p` session the person went on
 *   with in the CLI before a script sent one more message.
 *
 * Proves, against each scene's numbers (worked out from what it wrote, see
 * `TurnsAndPresenceScene`) and the backend's report for the same choices:
 * - a message the person sent while the agent worked stays in that turn:
 *   Codex's task is one turn with Codex's time and one footer, Claude
 *   Code's queued message is shown in place as the person's, and both
 *   count as the person's messages without adding a turn or time;
 * - Time you were there runs from the person's first message to the end
 *   of the work their last one falls in, at most 15 minutes past it, and
 *   adds the time from a reply to the person's answer when that comes
 *   within 15 minutes; its ⓘ says so;
 * - a program's messages are not the person's: they count no message and
 *   no time the person was there, a program's message after a reply adds
 *   no reading time, and the turns, work, tokens and cost of those
 *   conversations still count.
 * Changes nothing in the archive; the saved choices are put back.
 */
import { expect, test } from '@playwright/test'
import {
  agentChat,
  durationText,
  openChat,
  personRows,
  sentRows,
  readerMenu,
  readerRow,
  savedChat,
  turnFooters,
  wireInfo,
  wireTranscript,
  type WireRow,
} from './support/agent-chats'
import {
  expectPresence,
  expectProjectInsights,
  setPreferences,
  wirePreferences,
} from './support/agent-insights'
import { fixture } from './support/fixture'

/** The key the reader puts on every row of a turn (`data-turn`). */
const turnOf = (row: WireRow) => `${row.sourceId}:${row.turnOrdinal}`

const textOf = (row: WireRow) =>
  row.parts
    .filter((part) => part.kind === 'text')
    .map((part) => part.text)
    .join('')
    .trim()

let before: Awaited<ReturnType<typeof wirePreferences>>

test.beforeEach(async () => {
  before = await wirePreferences()
  await setPreferences({ range: 'all', showCost: true, estimateCost: true })
})

test.afterEach(async () => {
  await setPreferences(before)
})

test('a message sent while a Codex task runs stays in that task’s turn', async ({
  page,
}, testInfo) => {
  test.setTimeout(240_000)
  const scene = fixture().agents.scenes.turnsAndPresence.codexFollowUp
  const messages = scene.turns.flatMap((turn) => turn.messages)
  const followUp = scene.turns[0].messages[1]

  // The project: two turns timed by Codex, three messages of the person's,
  // and the time they were there from the first message to the end of the
  // second task, the six minutes between the tasks spent reading.
  const { report } = await expectProjectInsights(page, testInfo, scene)
  await expectPresence(page, report.overview, scene)

  const chat = await savedChat(agentChat(scene.conversation))
  const info = await wireInfo(chat.id)
  expect(info.own.turns, 'one turn per task').toBe(scene.turns.length)
  expect(info.own.messages, 'the message sent mid-task included').toBe(
    messages.length,
  )
  expect(info.own.recordedTurns).toBe(scene.turns.length)
  expect(info.own.derivedTurns).toBe(0)
  expect(info.timeSource).toBe('recorded')

  // One footer per task, with the time Codex recorded for it.
  const rows = await wireTranscript(chat.id)
  expect(
    rows.flatMap((row) =>
      row.footer ? [[row.footer.durationSource, row.footer.facts.agentMs]] : [],
    ),
  ).toEqual(scene.turns.map((turn) => ['recorded', turn.durationMs]))
  const said = sentRows(rows, messages)
  expect(said.map(textOf), 'every message the person’s').toEqual(messages)
  expect(turnOf(said[1]), 'the follow-up in the first task’s turn').toBe(
    turnOf(said[0]),
  )
  expect(turnOf(said[2])).not.toBe(turnOf(said[0]))

  // On screen: the follow-up is the person's, in the first task's turn.
  await openChat(page, chat.id)
  const row = await readerRow(page, followUp)
  await expect(row).toContainText('You ·')
  await expect(row).toHaveAttribute('data-turn', turnOf(said[0]))
  await testInfo.attach('the message sent while the task ran', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await readerMenu(page, 'Jump to the end')
  await expect(turnFooters(page).last()).toContainText(
    `This turn ${durationText(scene.turns[1].durationMs)} ·`,
  )
})

test('a message Claude Code queued while it worked is the person’s, in that turn', async ({
  page,
}, testInfo) => {
  test.setTimeout(240_000)
  const scene = fixture().agents.scenes.turnsAndPresence.claudeQueued

  // One turn; the queued message keeps the person there until the reply.
  const { report } = await expectProjectInsights(page, testInfo, scene)
  await expectPresence(page, report.overview, scene)

  const chat = await savedChat(agentChat(scene.conversation))
  const info = await wireInfo(chat.id)
  expect(info.own.turns).toBe(1)
  expect(info.own.messages, 'the queued message included').toBe(2)
  expect(info.own.agentMs).toBe(scene.agentWorkMs)

  // Shown where it was queued, after the work before it and before the
  // reply, in the prompt's turn, with one footer for the turn.
  const rows = await wireTranscript(chat.id)
  const said = personRows(rows)
  expect(said.map(textOf)).toEqual([scene.prompt, scene.queued])
  const queued = said[1]
  expect(queued.at).toBe(scene.queuedAt)
  expect(turnOf(queued)).toBe(turnOf(said[0]))
  const footers = rows.filter((row) => row.footer !== null)
  expect(footers).toHaveLength(1)
  const place = rows.indexOf(queued)
  expect(rows.indexOf(said[0])).toBeLessThan(place - 1)
  expect(place).toBeLessThan(rows.indexOf(footers[0]))
  expect(
    rows.slice(place + 1).some((row) => row.role === 'assistant'),
    'the agent went on after it',
  ).toBe(true)

  await openChat(page, chat.id)
  const row = await readerRow(page, scene.queued)
  await expect(row).toContainText('You ·')
  await expect(row).toHaveAttribute('data-turn', turnOf(said[0]))
  await testInfo.attach('the queued message', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await readerMenu(page, 'Jump to the end')
  await expect(turnFooters(page)).toHaveCount(1)
  await expect(turnFooters(page)).toContainText(
    `This turn ${durationText(scene.agentWorkMs)} ·`,
  )
})

test('the time spent reading a reply counts when the answer comes within 15 minutes', async ({
  page,
}, testInfo) => {
  test.setTimeout(240_000)
  const scene = fixture().agents.scenes.turnsAndPresence.reading

  // Both conversations together: the six minutes before one answer count,
  // the forty before the other don't.
  const { report } = await expectProjectInsights(page, testInfo, scene)
  await expectPresence(page, report.overview, scene)

  for (const one of [scene.answered, scene.late]) {
    const chat = await savedChat(agentChat(one.conversation))
    const info = await wireInfo(chat.id)
    expect(info.own.turns, one.conversation).toBe(2)
    expect(info.own.messages, one.conversation).toBe(2)
    const said = personRows(await wireTranscript(chat.id))
    expect(said).toHaveLength(2)
    expect(said[1].at, 'the answer').toBe(one.repliedAt)
  }
})

test('messages a program sent are not the person’s, and its work still counts', async ({
  page,
}, testInfo) => {
  test.setTimeout(300_000)
  const scene = fixture().agents.scenes.turnsAndPresence.programs

  // Every run's turns, work, tokens and cost count in the project; only
  // the one message the person typed in the CLI counts as theirs.
  const { report } = await expectProjectInsights(page, testInfo, scene)
  await expectPresence(page, report.overview, scene)

  for (const run of scene.runs) {
    const chat = await savedChat(agentChat(run.conversation))
    const info = await wireInfo(chat.id)
    expect(info.own.messages, `${run.conversation}: the person’s`).toBe(
      run.messages,
    )
    expect(info.own.turns, run.conversation).toBe(run.turns)
    expect(info.own.agentMs, run.conversation).toBe(run.agentMs)
  }
})
