/**
 * The Agent space's Insights, for the agent-insights specs: the report run
 * through the backend the way the window runs one, read to its last frame
 * over the bridge (`/previews/{streamId}/events`), to check the screen
 * against; the saved choices; the page's parts; and the numbers written
 * the way the English screen writes them.
 */
import { expect, type Page, type TestInfo } from '@playwright/test'
import type {
  ExpectedPresence,
  ExpectedProject,
  WorkPiece,
} from '../../../scripts/fixtures/synthetic-agents.mjs'
import { resolveDesktopBridgeEnv } from '../../../scripts/pathkeep-dev-desktop-bridge.mjs'
import { wireProjectList } from './agent-projects'
import { unlockIfLocked } from './app'
import { backend, fixture } from './fixture'

export interface WireTokens {
  input: number
  cacheWrite: number
  cacheRead: number
  output: number
}

export interface WireOverview {
  agentBusyMs: number | null
  agentSummedMs: number | null
  /** Agent-hours over Agent work time; `null` when neither is known. */
  concurrency: number | null
  presentMs: number | null
  /** The person's messages with a time, and those without one. */
  timedHumanMessages: number
  undatedHumanMessages: number
  /**
   * Conversations by where their turn times come from: every turn's from
   * the tool, every turn's from the timestamps, some of each, or none known.
   */
  recordedDurationConversations: number
  derivedDurationConversations: number
  mixedDurationConversations: number
  unknownDurationConversations: number
  conversationCount: number
  subagentCount: number
  projectCount: number
  tokens: WireTokens | null
  conversationsWithUsage: number
  cost?: {
    totalUsd: number | null
    recordedUsd: number | null
    estimatedUsd: number | null
    availableEstimatedUsd: number | null
    recordedConversations: number
    estimatedConversations: number
    unpricedConversations: number
    includeEstimates: boolean
  }
  savedRoots: number
}

export interface WireCalendar {
  year: number
  currentYear: number
  days: {
    day: string
    busyMs: number | null
    active: boolean
    future: boolean
  }[]
  activeDays: number
  busiestDay: string | null
}

export interface WireBucket {
  /** Half open: `[bucketStart, bucketEnd)`. */
  bucketStart: number
  bucketEnd: number
  busyMs: number | null
  summedMs: number | null
}

export interface WireSeries {
  unit: 'hour' | 'day' | 'week' | 'month'
  buckets: WireBucket[]
}

export interface WireBreakdowns {
  longest: {
    conversationId: string
    title: string | null
    /** By the clock, its subagents' included. */
    agentMsInRange: number
    /** Agent-hours: its own time and each subagent's, added up. */
    summedAgentMsInRange: number | null
    /** Its own turns, without its subagents. */
    ownAgentMsInRange: number | null
  }[]
  /** Projects by Agent-hours, each subagent's time included. */
  topProjects: {
    project: { id: string } | null
    summedMs: number | null
    conversations: number
  }[]
  /** Tokens per model; a subagent's and an advisor's for their own model. */
  models: {
    model: string | null
    tokens: WireTokens | null
    primaryConversations: number
  }[]
}

export interface WireReport {
  started: { range: string; today: string; timeZone: string }
  overview: WireOverview
  series: WireSeries
  breakdowns: WireBreakdowns
  calendar: WireCalendar
}

export interface InsightsPreferences {
  range: 'today' | '7d' | '30d' | '90d' | '1y' | 'all'
  equivalent: 'nonstop' | 'workdays'
  showCost: boolean
  estimateCost: boolean
}

async function wireFrames(request: Record<string, unknown>) {
  const { devIpcUrl } = resolveDesktopBridgeEnv(process.env)
  const started = await backend<{ streamId: string }>('get_agent_insights', {
    request,
  })
  const response = await fetch(
    `${devIpcUrl}/previews/${encodeURIComponent(started.streamId)}/events`,
  )
  const frames = (await response.text())
    .split('\n')
    .filter((line) => line.startsWith('data:'))
    .map(
      (line) =>
        JSON.parse(line.slice('data:'.length)) as {
          type: string
          payload: unknown
        },
    )
  const end = frames.at(-1)
  if (end?.type !== 'finished')
    throw new Error(
      `The report did not finish: ${end?.type} ${JSON.stringify(end?.payload)}`,
    )
  return (type: string) =>
    frames.findLast((frame) => frame.type === type)?.payload
}

/**
 * A whole report (both parts) for `request`, as the backend answers it
 * now: the last section of each kind. Fails when the stream fails.
 */
export async function wireInsights(
  request: Record<string, unknown> = {},
): Promise<WireReport> {
  const last = await wireFrames({ ...request, part: 'both' })
  return {
    started: last('started') as WireReport['started'],
    overview: last('overview') as WireOverview,
    series: last('series') as WireSeries,
    breakdowns: last('breakdowns') as WireBreakdowns,
    calendar: last('calendar') as WireCalendar,
  }
}

/** One year of the calendar for `request` (`year` and the filters). */
export async function wireCalendar(request: Record<string, unknown> = {}) {
  const last = await wireFrames({ ...request, part: 'calendar' })
  return last('calendar') as WireCalendar
}

export function wirePreferences() {
  return backend<InsightsPreferences>('get_agent_insights_preferences', {
    request: {},
  })
}

export function setPreferences(patch: Partial<InsightsPreferences>) {
  return backend<InsightsPreferences>('set_agent_insights_preferences', {
    request: patch,
  })
}

export async function openInsights(page: Page, search = '') {
  await page.goto(`/#/agent/insights${search}`)
  await unlockIfLocked(page)
  await expect(insightsHeading(page)).toBeVisible()
}

export const insightsHeading = (page: Page) =>
  page.getByRole('heading', { name: /^Insights/, level: 1 })

/** A number under the title, by its label (not the conversations tile). */
export const kpi = (page: Page, label: string) =>
  page.getByRole('group', { name: label, exact: true })

/** The conversations tile, which is a link into History. */
export const conversationsTile = (page: Page) =>
  page.getByRole('link', {
    name: /^\d[\d,]* conversations?: open (it|them) in History$/,
  })

export const conversationsName = (n: number) =>
  n === 1
    ? '1 conversation: open it in History'
    : `${n.toLocaleString('en-US')} conversations: open them in History`

export const rangeToggle = (page: Page) =>
  page.getByRole('radiogroup', { name: 'Time range' })

export const filterButton = (page: Page) =>
  page.getByRole('button', {
    name: /^(Filter tools and projects|Filter \(\d+ conditions?\))$/,
  })

/** Opens the filter, presses a tool, closes it. */
export async function pickTool(page: Page, tool: string) {
  await filterButton(page).click()
  await page
    .getByRole('dialog')
    .getByRole('group', { name: 'Tools', exact: true })
    .getByRole('button', { name: tool, exact: true })
    .click()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toHaveCount(0)
}

/** "45 min", "3.5 h", "12 h": Agent time as the screen writes it. */
export function hoursText(ms: number) {
  const minutes = ms / 60_000
  if (minutes < 60) return `${Math.round(minutes)} min`
  const hours = minutes / 60
  const value = hours < 10 ? Math.round(hours * 10) / 10 : Math.round(hours)
  return `${value.toLocaleString('en-US')} h`
}

export const compact = (n: number) =>
  new Intl.NumberFormat('en-US', {
    notation: 'compact',
    maximumFractionDigits: 1,
  }).format(n)

export const usd = (value: number) =>
  new Intl.NumberFormat('en-US', {
    style: 'currency',
    currency: 'USD',
    maximumFractionDigits: value > 0 && value < 1 ? 4 : 2,
  }).format(value)

export const tokenSum = (tokens: WireTokens) =>
  tokens.input + tokens.cacheWrite + tokens.cacheRead + tokens.output

/** A calendar cell's name: its day and the Agent work on it. */
export function dayCell(day: WireCalendar['days'][number]) {
  if (day.active && day.busyMs === null)
    return `${day.day} · conversations, but no time on record`
  if (!day.busyMs) return `${day.day} · none`
  return `${day.day} · Agent work ${hoursText(day.busyMs)}`
}

export function coverageText(known: number, count: number) {
  return count === 1
    ? `${known} of 1 conversation has a usage record`
    : `${known} of ${count} conversations have a usage record`
}

/** Steps the year calendar back until it shows `year`. */
export async function showYear(page: Page, year: number) {
  // The calendar is a skeleton until its year arrives (again after the
  // time zone changes): read which year it shows only once it is drawn,
  // and after each step wait for the year before.
  const calendar = page.getByRole('group', {
    name: /^Agent work per day in \d{4}$/,
  })
  for (let step = 0; step < 5; step += 1) {
    await expect(calendar).toBeVisible()
    const shown = Number((await calendar.getAttribute('aria-label'))?.slice(-4))
    expect(
      shown,
      'the calendar starts at or after that year',
    ).toBeGreaterThanOrEqual(year)
    if (shown === year) return
    await page.getByRole('button', { name: 'Previous year' }).click()
    await expect(calendar).toHaveAttribute(
      'aria-label',
      `Agent work per day in ${shown - 1}`,
    )
  }
  await expect(
    page.getByRole('group', { name: `Agent work per day in ${year}` }),
  ).toBeVisible()
}

/** A search parameter of the hash route (`#/agent/chats?day=…`). */
export function hashParams(page: Page) {
  const hash = new URL(page.url()).hash
  const at = hash.indexOf('?')
  return new URLSearchParams(at < 0 ? '' : hash.slice(at + 1))
}

/** The day `ms` falls on in `zone`, as the report names days. */
export function dayIn(ms: number, zone: string) {
  return new Intl.DateTimeFormat('en-CA', {
    timeZone: zone,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  }).format(ms)
}

/** Each piece's time on the day it falls on in `zone`, split at midnight. */
export function workPerDay(pieces: readonly WorkPiece[], zone: string) {
  const days = new Map<string, number>()
  for (const { start, end } of pieces) {
    let at = start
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
export function daysFrom(first: number, last: number, zone: string) {
  const days = new Set<string>()
  for (let at = first; at < last; at += 3_600_000) days.add(dayIn(at, zone))
  days.add(dayIn(last, zone))
  return [...days]
}

/** The project a scene's conversations are alone in, from the backend. */
export async function sceneProject(scene: ExpectedProject) {
  const folder = fixture().agents.projects.find(
    (project) => project.key === scene.project,
  )!.folder
  const project = (await wireProjectList()).items.find(
    (item) => item.mainFolder === folder,
  )
  expect(project, `${scene.project} is a project`).toBeDefined()
  expect(project!.conversationCount, 'the scene’s conversations only').toBe(
    scene.conversations,
  )
  return project!
}

/**
 * Insights for all time, filtered to a scene's project, from the backend
 * and on screen, against what the scene says they count: Agent work time
 * and Agent-hours, how many conversations' turn times the tools
 * recorded, the tokens, and the cost, split into what the tools recorded
 * and what the price table estimates. Needs the range on all time and
 * both cost switches on.
 */
export async function expectProjectInsights(
  page: Page,
  testInfo: TestInfo,
  scene: ExpectedProject,
) {
  const project = await sceneProject(scene)
  const report = await wireInsights({ range: 'all', projectId: project.id })
  const overview = report.overview
  expect(overview.conversationCount).toBe(scene.conversations)
  expect(overview.subagentCount).toBe(scene.subagents)
  expect(overview.agentBusyMs).toBe(scene.agentWorkMs)
  expect(overview.agentSummedMs).toBe(scene.summedMs)
  expect(overview.recordedDurationConversations).toBe(
    scene.recordedConversations,
  )
  expect(overview.derivedDurationConversations).toBe(
    scene.conversations - scene.recordedConversations,
  )
  expect(overview.conversationsWithUsage).toBe(scene.conversations)
  expect(overview.tokens).toEqual(scene.tokens)
  const cost = overview.cost!
  expect(cost.includeEstimates).toBe(true)
  expect(cost.unpricedConversations).toBe(0)
  expect(cost.estimatedUsd ?? 0).toBeCloseTo(scene.estimatedUsd, 9)
  expect(cost.recordedUsd ?? 0).toBeCloseTo(scene.recordedUsd, 9)

  await openInsights(page, `?project=${encodeURIComponent(project.id)}`)
  await expect(page.getByText('Only this project:')).toContainText(
    project.displayName,
  )
  await expect(conversationsTile(page)).toHaveAccessibleName(
    conversationsName(scene.conversations),
  )
  const work = kpi(page, 'Agent work time')
  await expect(work).toContainText(hoursText(scene.agentWorkMs))
  await expect(work).toContainText(`Agent-hours ${hoursText(scene.summedMs)}`)
  await expect(kpi(page, 'Tokens')).toContainText(
    compact(tokenSum(scene.tokens)),
  )
  // A kind of cost nobody has is a dash, not $0.
  const money = (value: number) => (value === 0 ? '—' : usd(value))
  const costTile = kpi(page, 'Cost (at API prices)')
  await expect(costTile).toContainText(
    usd(scene.recordedUsd + scene.estimatedUsd),
  )
  await expect(costTile).toContainText(
    `Recorded ${money(scene.recordedUsd)} · estimated ${money(scene.estimatedUsd)}`,
  )
  await testInfo.attach(`Insights of ${scene.project}, all time`, {
    body: await page.screenshot({ fullPage: true }),
    contentType: 'image/png',
  })

  // ⓘ: how many agents worked at once on average, and how many
  // conversations' turn times the tools recorded.
  await expectWorkHow(page, overview)
  return { project, report }
}

/**
 * The Agent work time tile's ⓘ on the open Insights page against the
 * report it shows: the average number of agents working at once
 * (Agent-hours over Agent work time), only when the report has one, and
 * how many of the conversations' turn times the tools recorded.
 */
export async function expectWorkHow(page: Page, overview: WireOverview) {
  const work = kpi(page, 'Agent work time')
  await work.getByRole('button', { name: 'How this is counted' }).hover()
  const how = page.getByRole('tooltip').filter({ hasText: 'by the clock' })
  await expect(how).toContainText(
    'Agent-hours: each agent’s time, added up; each subagent counts as an agent of its own.',
  )
  // Under 1.05 the agents mostly took turns, and the tile leaves the average out.
  if (overview.concurrency === null || overview.concurrency < 1.05) {
    await expect(how).not.toContainText('averaged')
  } else {
    expect(overview.concurrency).toBeCloseTo(
      overview.agentSummedMs! / overview.agentBusyMs!,
      9,
    )
    const atOnce = Math.round(overview.concurrency * 10) / 10
    await expect(how).toContainText(
      `During that time, agents working at once averaged ${atOnce.toLocaleString('en-US')}.`,
    )
  }
  const n = overview.conversationCount
  await expect(how).toContainText(
    `${overview.recordedDurationConversations} of ${n} ${n === 1 ? 'conversation’s' : 'conversations’'} turn times were recorded by the tool`,
  )
  await page.mouse.move(0, 0)
}

/** What the Time you were there tile's ⓘ says (`agent-history.md` §1.6). */
export const PRESENCE_HOW =
  'Estimate: your messages are put in a row, and those 15 minutes or less apart count as one stretch; the last one runs until the agent has answered, at most 15 minutes. When you reply within 15 minutes of the agent finishing, the time you spent reading counts too. Messages a program sent (such as codex exec) don’t count.'

/**
 * The Time you were there tile on the open Insights page against what a
 * scene says: the person's messages, all with a time, and the time they
 * were there, from the backend and on screen, and its ⓘ.
 */
export async function expectPresence(
  page: Page,
  overview: WireOverview,
  scene: ExpectedPresence,
) {
  expect(overview.timedHumanMessages, 'the person’s messages').toBe(
    scene.messages,
  )
  expect(overview.undatedHumanMessages).toBe(0)
  expect(overview.presentMs, 'the time the person was there').toBe(
    scene.presentMs,
  )
  const present = kpi(page, 'Time you were there')
  await expect(present).toContainText(hoursText(scene.presentMs))
  await present.getByRole('button', { name: 'How this is counted' }).hover()
  await expect(
    page.getByRole('tooltip').filter({ hasText: 'your messages are put' }),
  ).toContainText(PRESENCE_HOW)
  await page.mouse.move(0, 0)
}

/**
 * The year calendar of a project against `pieces`: every day from the
 * first piece to the last, in the report's zone, has the pieces' time on
 * that day, on screen and from the backend; a day without one has none.
 * Returns the days and the work on each.
 */
export async function expectCalendar(
  page: Page,
  testInfo: TestInfo,
  {
    pieces,
    projectId,
    zone,
  }: {
    pieces: readonly WorkPiece[]
    projectId: string
    zone: string
  },
) {
  const perDay = workPerDay(pieces, zone)
  const days = daysFrom(pieces[0].start, pieces.at(-1)!.end, zone)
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
  return { days, perDay }
}
