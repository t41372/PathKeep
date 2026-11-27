/**
 * Conversations that copy earlier records, and responses that each need
 * their own price (`agent-history.md` §1.4, §1.7, §4.7, §4.8), on the
 * archive the agent projects left.
 *
 * `copies` puts five conversations in one project: a Codex Desktop thread,
 * a fork of it that starts with a copy of the thread's first task, and a
 * subagent the thread started, handed the history before its own records;
 * a Claude Code transcript in which a resumed session wrote the first
 * turn's records again with the same `uuid` and `timestamp`; a pi session
 * and a fork of it that holds a copy of the session's first turn.
 * `pricing` puts two in another: a Claude Code turn with fast mode on
 * US-only inference, an hour's cache writes and an advisor answering on
 * another model; a Codex Desktop thread with a task on the priority tier
 * and one whose prompt is past 272,000 tokens.
 *
 * Proves, against each scene's numbers (worked out from what it wrote and
 * the list prices of `standard-2026-11-26`, see `CopiesScene` and
 * `PricingScene`) and the backend's report for the same choices:
 * - Insights for all time, filtered to each project, count a copy once,
 *   where it was first written: Agent work time and Agent-hours, tokens,
 *   and the cost the tools recorded and the cost estimated, the subagent's
 *   own task included and the history it was handed not; the project list
 *   gives the same Agent-hours;
 * - the Codex fork's reader shows the copied task with the time the thread
 *   recorded for it; its info panel gives its own time, tokens and estimate,
 *   not the copied task's; the thread's gives its time with its
 *   subagent's, by the clock and in Agent-hours, and its subagent's tokens
 *   apart;
 *   the pi fork's gives the cost pi recorded for its own replies;
 * - the resumed Claude Code transcript shows each message once and each
 *   turn's own time, and its raw records mark each copy as one;
 * - the advisor's tokens count for its own model in Models, and each
 *   priced conversation's estimate names the price table it came from.
 * Changes nothing in the archive; the saved choices are put back.
 */
import { expect, test } from '@playwright/test'
import {
  agentChat,
  durationText,
  infoRow,
  openChat,
  openInfo,
  reader,
  readerMenu,
  savedChat,
  transcript,
  turnFooters,
  wireHeader,
  wireInfo,
} from './support/agent-chats'
import {
  compact,
  expectProjectInsights,
  setPreferences,
  tokenSum,
  usd,
  wirePreferences,
} from './support/agent-insights'
import { fixture } from './support/fixture'

const DERIVED =
  'Worked out from the message times (this version doesn’t record turn times)'

test('a copy counts once, where it was first written', async ({
  page,
}, testInfo) => {
  test.setTimeout(300_000)
  const scene = fixture().agents.scenes.copies
  const { codex, claude, pi } = scene
  const before = await wirePreferences()
  try {
    await setPreferences({ range: 'all', showCost: true, estimateCost: true })
    const { project } = await expectProjectInsights(page, testInfo, scene)
    expect(project.summedAgentMs, 'the project list’s Agent-hours').toBe(
      scene.summedMs,
    )

    // The Codex fork: its own task only. The copy of the thread's first
    // task, written again after its header, is the thread's.
    const fork = await savedChat(agentChat(codex.fork.conversation))
    await openChat(page, fork.id)
    // The reader still shows the copied task, with the time Codex recorded
    // for it in the thread, beside the fork's own task.
    for (const piece of [codex.origin.pieces[0], ...codex.fork.pieces])
      await expect(
        turnFooters(page).filter({
          hasText: `This turn ${durationText(piece.end - piece.start)} ·`,
        }),
      ).toHaveCount(1)
    let panel = await openInfo(page)
    const forkWork = infoRow(panel, 'Agent work')
    await expect(forkWork).toContainText(durationText(codex.fork.agentMs))
    await expect(forkWork).toContainText(
      'The turn times Codex recorded, added up',
    )
    await expect(panel).toContainText(
      tokenSum(codex.fork.tokens).toLocaleString('en-US'),
    )
    await expect(infoRow(panel, 'Estimate')).toContainText(
      usd(codex.fork.estimatedUsd),
    )
    await testInfo.attach('the Codex fork’s info panel', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
    const forkInfo = await wireInfo(fork.id)
    expect(forkInfo.own.turns).toBe(codex.fork.turns)
    expect(forkInfo.own.agentMs).toBe(codex.fork.agentMs)
    expect(forkInfo.timeSource).toBe(codex.fork.source)
    expect(forkInfo.own.tokens).toEqual(codex.fork.tokens)
    expect(forkInfo.total.estimatedUsd ?? 0).toBeCloseTo(
      codex.fork.estimatedUsd,
      9,
    )

    // The thread: its time with its subagent's (by the clock its own, the
    // subagent working inside its task; the Agent-hours both), and its
    // subagent's tokens beside its own, from the subagent's first record of
    // its own.
    const origin = await savedChat(agentChat(codex.origin.conversation))
    await openChat(page, origin.id)
    panel = await openInfo(page)
    const originWork = infoRow(panel, 'Agent work')
    // The time by the clock first, then the line about its subagents.
    await expect(originWork).toHaveText(
      new RegExp(`^${durationText(codex.family.agentMs)}\\s*With its`),
    )
    await expect(originWork).toContainText(
      `With its subagents. Agent-hours ${durationText(codex.family.summedAgentMs)}; without subagents ${durationText(codex.origin.agentMs)}`,
    )
    const subagentTokens = tokenSum(codex.subagent.tokens)
    await expect(panel).toContainText(
      `Subagents used ${compact(subagentTokens)} of them`,
    )
    await expect(infoRow(panel, 'Estimate')).toContainText(
      usd(codex.origin.estimatedUsd + codex.subagent.estimatedUsd),
    )
    const originInfo = await wireInfo(origin.id)
    expect(originInfo.own.agentMs).toBe(codex.origin.agentMs)
    expect(originInfo.total.agentMs).toBe(codex.family.agentMs)
    expect(originInfo.total.summedAgentMs).toBe(codex.family.summedAgentMs)
    expect(originInfo.own.tokens).toEqual(codex.origin.tokens)
    expect(originInfo.subagentTokens).toBe(subagentTokens)
    expect(tokenSum(originInfo.total.tokens!)).toBe(
      tokenSum(codex.origin.tokens) + subagentTokens,
    )

    // The resumed Claude Code transcript: each message once, each turn
    // with its own time.
    const replay = await savedChat(agentChat(claude.conversation))
    await openChat(page, replay.id)
    for (const text of [...claude.prompts, ...claude.replies])
      await expect(
        transcript(page).getByText(text, { exact: true }),
        text,
      ).toHaveCount(1)
    for (const piece of claude.pieces)
      await expect(
        turnFooters(page).filter({
          hasText: `This turn ${durationText(piece.end - piece.start)} ·`,
        }),
      ).toHaveCount(1)
    await testInfo.attach('the resumed transcript', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
    const replayInfo = await wireInfo(replay.id)
    expect(replayInfo.own.turns).toBe(claude.turns)
    expect(replayInfo.own.calls).toBe(claude.calls)
    expect(replayInfo.own.agentMs).toBe(claude.agentMs)
    expect(replayInfo.own.tokens).toEqual(claude.tokens)

    // Its raw records keep every line the tool wrote, and mark the copies.
    const header = await wireHeader(replay.id)
    expect(header.physicalRecords).toBe(claude.records)
    await readerMenu(page, `Raw records (${claude.records})`)
    const raw = reader(page).getByRole('region', { name: 'Raw records' })
    for (const { line, of } of claude.replayed) {
      const name = `Show record #${line + 1}`
      await expect(
        raw.locator('[data-index]').filter({
          has: page.getByRole('button', { name, exact: true }),
        }),
      ).toContainText(`A copy of #${of + 1}`)
    }
    await testInfo.attach('the resumed transcript’s raw records', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })

    // The pi fork: the cost pi recorded for its own replies, not for the
    // copied turn.
    const piFork = await savedChat(agentChat(pi.fork.conversation))
    await openChat(page, piFork.id)
    panel = await openInfo(page)
    const piWork = infoRow(panel, 'Agent work')
    await expect(piWork).toContainText(durationText(pi.fork.agentMs))
    await expect(piWork).toContainText(DERIVED)
    await expect(infoRow(panel, 'Cost')).toContainText(usd(pi.fork.recordedUsd))
    await testInfo.attach('the pi fork’s info panel', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
    const piInfo = await wireInfo(piFork.id)
    expect(piInfo.own.agentMs).toBe(pi.fork.agentMs)
    expect(piInfo.own.tokens).toEqual(pi.fork.tokens)
    expect(piInfo.own.recordedUsd ?? 0).toBeCloseTo(pi.fork.recordedUsd, 9)
  } finally {
    await setPreferences(before)
  }
})

test('each response is priced for its model, speed, cache and tier', async ({
  page,
}, testInfo) => {
  test.setTimeout(240_000)
  const scene = fixture().agents.scenes.pricing
  const { claude, codex } = scene
  const before = await wirePreferences()
  try {
    await setPreferences({ range: 'all', showCost: true, estimateCost: true })
    const { report } = await expectProjectInsights(page, testInfo, scene)

    // The advisor's tokens count for its model; the rest of the Claude
    // turn's for the turn's.
    const models = report.breakdowns.models
    const row = (model: string) => models.find((item) => item.model === model)
    const opus = { ...claude.tokens }
    for (const kind of Object.keys(opus) as (keyof typeof opus)[])
      opus[kind] -= claude.advisor.tokens[kind]
    expect(row(claude.advisor.model)?.tokens).toEqual(claude.advisor.tokens)
    expect(row(claude.advisor.model)?.primaryConversations).toBe(0)
    expect(row('claude-opus-5-5')?.tokens).toEqual(opus)
    expect(row('gpt-6.2-astra')?.tokens).toEqual(codex.tokens)
    const card = page
      .getByRole('heading', { name: 'Models', exact: true })
      .locator('xpath=ancestor::section[1]')
    await expect(
      card.getByRole('listitem').filter({ hasText: claude.advisor.model }),
    ).toContainText('main model of 0 conversations')
    await testInfo.attach('Models of the project', {
      body: await card.screenshot(),
      contentType: 'image/png',
    })

    // Each conversation's estimate, from the same price table.
    for (const conversation of [claude, codex]) {
      const chat = await savedChat(agentChat(conversation.conversation))
      await openChat(page, chat.id)
      const panel = await openInfo(page)
      const estimate = infoRow(panel, 'Estimate')
      await expect(estimate).toContainText(usd(conversation.estimatedUsd))
      await expect(estimate).toContainText(`(${scene.priceTable})`)
      await expect(infoRow(panel, 'Agent work')).toContainText(
        durationText(conversation.agentMs),
      )
      await testInfo.attach(`the info panel of ${conversation.conversation}`, {
        body: await page.screenshot(),
        contentType: 'image/png',
      })
      const info = await wireInfo(chat.id)
      expect(info.own.tokens).toEqual(conversation.tokens)
      expect(info.total.estimatedUsd ?? 0).toBeCloseTo(
        conversation.estimatedUsd,
        9,
      )
      expect(info.own.agentMs).toBe(conversation.agentMs)
    }
  } finally {
    await setPreferences(before)
  }
})
