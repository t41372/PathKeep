/**
 * Page summaries as one background task (Settings › Browsing history ›
 * "Page summaries", and the Background tasks page `#/tasks`), on an archive
 * of a few dozen pages from several sites, some visited more than once.
 *
 * Proves:
 * - switched on while background work is paused, all the pages wait as one
 *   row, "Fetch page summaries", which says how many are left and that you
 *   paused it. No page has a row of its own, and the "Insights and page
 *   details" queue doesn't count the pages as its own waiting work;
 * - the row's one button, "Cancel all", takes the row away and says how to
 *   queue the pages again; the switch stays on. "Fetch now" queues the same
 *   number of pages again, still as one row;
 * - switching "Page summaries" off takes the row out of Waiting, and
 *   switching it on brings it back;
 * - once background work goes on, the pages are handled without another
 *   press. "Done today" has one row for all of them, and it counts the pages
 *   that couldn't be read as that, not as summaries; so does the "Page
 *   summaries" row under "Queues and data". Nothing asks for a look, and it
 *   reads the same after a reload;
 * - a backup queues the pages it brings in that the archive didn't have, and
 *   only those: a page that was tried before isn't tried again because it was
 *   visited again. The counts grow by the new pages;
 * - "Cancel all" lasts: the pages it left don't come back when the page is
 *   opened again, when the app is killed and started again, when a later
 *   backup brings in other pages, or when background work goes on. One that
 *   is visited again comes back with the backup that brings the visit in;
 *   "Fetch now" brings back the rest.
 *
 * No website is contacted: the app the tests start refuses every page fetch
 * (`PATHKEEP_TEST_BLOCK_NETWORK`), so every page here is one that couldn't
 * be read, and the pages are on names no website can have (`.test`,
 * `.example`). That is why the archive is this file's own: the other specs'
 * archive has pages of real websites. What the page shows while a fetch is
 * running, and a page that does get a summary, are not covered: a refused
 * fetch ends at once.
 *
 * The two tests share the archive: the second goes on from the first. Runs
 * after `empty` on the empty data folder it leaves, and deletes all data at
 * the end, as a user does in Settings, so the specs after it find the folder
 * empty again. The Chrome profile is this file's own too: added to the
 * fixture's Chrome folder at the start, removed at the end.
 */
import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { expect, test, type Page } from '@playwright/test'
import {
  appendChromeVisits,
  writeChromeHistory,
} from '../../scripts/fixtures/synthetic-browsers.mjs'
import {
  lastBrowsingRun,
  waitForBrowsingRunAfter,
} from './support/agent-backup'
import { killAndRestartApp, unlockIfLocked } from './support/app'
import { browsingOnlyFirstRun, WELCOME } from './support/first-run'
import {
  backend,
  expectCount,
  fixture,
  openArchiveVisitTotal,
  type FixtureVisit,
} from './support/fixture'

/** The one task that stands for all the pages. */
const TASK = 'Fetch page summaries'
/** What a row for a single page was called. */
const ROW_PER_PAGE = /^Insights and page details · Page summar(y|ies)$/

/** Two sites with many pages, and five with one. */
const PAGES = [
  ...Array.from({ length: 23 }, (_, index) => ({
    url: `https://orchard-almanac.test/notes/${index + 1}`,
    title: `Orchard almanac, note ${index + 1}`,
  })),
  ...Array.from({ length: 11 }, (_, index) => ({
    url: `https://www.tide-tables.example/harbour/${index + 1}`,
    title: `Tide tables for harbour ${index + 1}`,
  })),
  ...['kiln', 'loom', 'forge', 'press', 'lathe'].map((craft) => ({
    url: `https://${craft}-workshop.example/start`,
    title: `Getting started at the ${craft}`,
  })),
]

/**
 * Every page once, then some again: the first few of each big site, and one
 * through a newsletter's link, which is the same page. A minute apart,
 * ending an hour ago.
 */
function visits(): FixtureVisit[] {
  const again = [...PAGES.slice(0, 6), ...PAGES.slice(23, 26)]
  const opened = [
    ...PAGES,
    ...again,
    ...again,
    { ...PAGES[7], url: `${PAGES[7].url}?utm_source=newsletter` },
  ]
  const end = Date.now() - 3_600_000
  return opened.map((page, index) => ({
    ...page,
    at: end - (opened.length - index) * 60_000,
    typed: index % 7 === 0,
    duration: 20_000,
  }))
}

/** `count` pages of a site the archive has nothing from. */
const newPages = (site: string, count: number) =>
  Array.from({ length: count }, (_, index) => ({
    url: `https://${site}/page/${index + 1}`,
    title: `${site}, page ${index + 1}`,
  }))

/** Pages opened just now, one after the other. */
function justNow(pages: { url: string; title: string }[]): FixtureVisit[] {
  const now = Date.now()
  return pages.map((page, index) => ({
    ...page,
    at: now - (pages.length - index) * 1_000,
    typed: false,
    duration: 500,
  }))
}

const fromNewsletter = (page: { url: string; title: string }) => ({
  ...page,
  url: `${page.url}?utm_source=newsletter`,
})

const FIRST_VISITS = visits()

/** The Chrome profile these pages are in, and what it takes to add one. */
const profile = {
  get folder() {
    return path.join(fixture().chromeUserDataRoot, 'Profile 2')
  },
  get history() {
    return path.join(this.folder, 'History')
  },
  get localState() {
    return path.join(fixture().chromeUserDataRoot, 'Local State')
  },
}
let originalLocalState = ''

test.describe.configure({ mode: 'serial' })

test.beforeAll(() => {
  originalLocalState = readFileSync(profile.localState, 'utf8')
  mkdirSync(profile.folder, { recursive: true })
  writeChromeHistory(profile.history, FIRST_VISITS)
  const state = JSON.parse(originalLocalState) as {
    profile: { info_cache: Record<string, unknown> }
  }
  state.profile.info_cache['Profile 2'] = {
    name: 'Reading',
    user_name: 'reading@example.test',
  }
  writeFileSync(profile.localState, JSON.stringify(state))
})

test.afterAll(() => {
  if (originalLocalState) writeFileSync(profile.localState, originalLocalState)
  rmSync(profile.folder, { recursive: true, force: true })
})

/** A group of the Background tasks page, by its title. */
const group = (page: Page, title: string) =>
  page.getByRole('region', { name: title, exact: true })

/** The rows a group has for the page summaries. */
const summaryRows = (page: Page, title: string) =>
  group(page, title)
    .getByRole('listitem')
    .filter({ has: page.getByText(TASK, { exact: true }) })

/** A row under "Queues and data", by its title. */
const queueRow = (page: Page, title: string) =>
  page
    .getByRole('region', { name: /^Queues and data/ })
    .locator('div.rounded-xl')
    .filter({
      has: page.locator('label').filter({ hasText: new RegExp(`^${title}$`) }),
    })

/** `text` with a number in front, not the end of a longer number. */
const counted = (count: number, text: string) =>
  new RegExp(`(?<!\\d)${count} ${text}`)

/** Opens an address as a new window would, with nothing kept from before. */
async function openFresh(page: Page, hash: string) {
  await page.goto(`/#${hash}`)
  await page.reload()
  await unlockIfLocked(page)
}

async function openTasks(page: Page) {
  await openFresh(page, '/tasks')
  await expect(
    page.getByRole('heading', { name: 'Background tasks', level: 1 }),
  ).toBeVisible()
}

/**
 * Turns a switch on or off, and waits until that is saved: the switch moves
 * before the app has answered.
 */
async function turn(page: Page, name: string, on: boolean) {
  const control = page.getByRole('switch', { name, exact: true })
  await expect(control).toBeChecked({ checked: !on })
  const saved = page.waitForResponse((response) =>
    /\/commands\/(save_config|set_content_fetch_settings)$/.test(
      response.url(),
    ),
  )
  await control.click()
  expect((await saved).ok(), `“${name}” saved`).toBe(true)
  await expect(control).toBeChecked({ checked: on })
}

const pauseWork = async (page: Page, paused: boolean) => {
  await openFresh(page, '/settings/background')
  await turn(page, 'Run background work', !paused)
}

const turnSummaries = async (page: Page, on: boolean) => {
  await openFresh(page, '/settings/browsing')
  await turn(page, 'Page summaries', on)
}

/** All the pages wait as one row, and no page has a row of its own. */
async function expectOneRowWaiting(page: Page, pages: number) {
  // Everything that waits: if there is more, the report lists the rows.
  const waiting = group(page, 'Waiting').getByRole('listitem')
  await expect(waiting).toHaveText([new RegExp(TASK)])
  await expect(waiting.getByText(TASK, { exact: true })).toBeVisible()
  await expect(waiting).toContainText(counted(pages, 'pages left'))
  await expect(waiting).toContainText('You paused it')
  await expect(page.getByText(ROW_PER_PAGE)).toHaveCount(0)
}

/**
 * The one row for these pages, among whatever else waits: a backup leaves
 * Insights work waiting too while background work is paused.
 */
async function expectPagesLeft(page: Page, pages: number) {
  const waiting = summaryRows(page, 'Waiting')
  await expect(waiting).toHaveCount(1, { timeout: 30_000 })
  await expect(waiting).toContainText(counted(pages, 'pages left'))
  // Not on its way to a larger number.
  await page.waitForTimeout(2_000)
  await expect(waiting).toHaveCount(1)
  await expect(waiting).toContainText(counted(pages, 'pages left'))
}

/** No row waits for the page summaries, nor turns up a moment later. */
async function expectNoneWaiting(page: Page) {
  await expect(
    page.getByText('Nothing is running now.', { exact: true }),
  ).toBeVisible()
  await expect(summaryRows(page, 'Waiting')).toHaveCount(0)
  // A group still loading isn't drawn either.
  await page.waitForTimeout(2_000)
  await expect(summaryRows(page, 'Waiting')).toHaveCount(0)
  await expect(page.getByText(ROW_PER_PAGE)).toHaveCount(0)
}

/** Unfolds a group until it has no rows left to show. */
async function showAll(page: Page, title: string) {
  const rows = group(page, title).getByRole('listitem')
  const more = group(page, title).getByRole('button', { name: 'Show more' })
  while (await more.isVisible()) {
    const shown = await rows.count()
    await more.click()
    await expect.poll(() => rows.count()).toBeGreaterThan(shown)
  }
}

/** `pages` were handled today, none could be read, and one row says so. */
async function expectAllHandled(page: Page, pages: number) {
  const done = summaryRows(page, 'Done today')
  await expect(done).toHaveCount(1, { timeout: 180_000 })
  await expect(done).toContainText(counted(pages, 'pages couldn’t be read'), {
    timeout: 180_000,
  })
  await expect(done).toContainText(counted(0, 'summaries fetched today'))
  for (const title of ['Waiting', 'Running', 'Needs a look'])
    await expect(summaryRows(page, title)).toHaveCount(0)

  // Still one with every row of today unfolded.
  await showAll(page, 'Done today')
  await expect(done).toHaveCount(1)
  await expect(page.getByText(ROW_PER_PAGE)).toHaveCount(0)

  const summaries = queueRow(page, 'Page summaries')
  await expect(summaries).toContainText(counted(0, 'pages have a summary\\.'))
  await expect(summaries).toContainText(
    counted(pages, 'pages couldn’t be read\\.'),
  )
}

const cancelAll = async (page: Page) => {
  await summaryRows(page, 'Waiting')
    .getByRole('button', { name: `Cancel every page left in “${TASK}”` })
    .click()
}

const fetchNow = async (page: Page) => {
  await queueRow(page, 'Page summaries')
    .getByRole('button', { name: 'Fetch now' })
    .click()
}

/** The browser gets `added`, and the person backs up. */
async function browseAndBackUp(page: Page, added: FixtureVisit[]) {
  appendChromeVisits(profile.history, added)
  const before = await lastBrowsingRun()
  await openFresh(page, '/browsing/backup')
  await page.getByRole('button', { name: 'Back up now' }).first().click()
  await waitForBrowsingRunAfter(before?.id)
  await expect(
    page
      .getByRole('heading', { name: 'Recent runs' })
      .locator('xpath=ancestor::*[.//li][1]')
      .getByRole('listitem')
      .first(),
  ).toContainText(new RegExp(`\\b${added.length} new visits`), {
    timeout: 60_000,
  })
}

test('all the pages waiting for a summary are one task, from the switch to done', async ({
  page,
}, testInfo) => {
  test.setTimeout(600_000)
  expect(
    process.env.PATHKEEP_TEST_BLOCK_NETWORK,
    'the app must refuse to fetch pages before this switches it on',
  ).toBe('1')

  await test.step('an archive of these pages only, with nothing left to do', async () => {
    await browsingOnlyFirstRun(page, /Google Chrome\s*Reading/)
    await expectCount(
      testInfo,
      'visits in the archive, all of them to made-up names',
      await openArchiveVisitTotal(),
      FIRST_VISITS.length,
    )
    await openTasks(page)
    await expect(
      page
        .getByRole('list', { name: 'Insights data' })
        .locator('li[data-module="visit-derived-facts"]'),
    ).toContainText('Up to date', { timeout: 120_000 })
    await expect(queueRow(page, 'Insights and page details')).toContainText(
      'Nothing running.',
      { timeout: 120_000 },
    )
  })

  await test.step('switched on while background work is paused: one row waits', async () => {
    await pauseWork(page, true)
    await turnSummaries(page, true)
    // For the report: what the backend holds, beside what the page says.
    await testInfo.attach('pages the backend has queued', {
      body: JSON.stringify({
        expected: PAGES.length,
        actual: (
          await backend<{ queuedJobs: number }>('get_content_fetch_settings')
        ).queuedJobs,
      }),
      contentType: 'application/json',
    })

    await openTasks(page)
    await expectOneRowWaiting(page, PAGES.length)
    // The queue below has nothing of its own to do.
    const insights = queueRow(page, 'Insights and page details')
    await expect(insights).toContainText('Nothing running.')
    await expect(insights.locator('li[data-job-state="queued"]')).toHaveCount(0)
  })

  await test.step('“Cancel all” takes the row away and leaves the switch on', async () => {
    const buttons = summaryRows(page, 'Waiting').getByRole('button')
    await expect(buttons).toHaveCount(1)
    await expect(buttons).toHaveText('Cancel all')
    await expect(buttons).toHaveAccessibleName(
      `Cancel every page left in “${TASK}”`,
    )
    await buttons.click()
    await expect(
      page.getByText(
        'Cancelled the pages left. “Fetch now” queues them again.',
        { exact: true },
      ),
    ).toBeVisible()
    await expectNoneWaiting(page)

    await openFresh(page, '/settings/browsing')
    await expect(
      page.getByRole('switch', { name: 'Page summaries', exact: true }),
    ).toBeChecked()
    await openTasks(page)
    await expectNoneWaiting(page)
  })

  await test.step('“Fetch now” queues the same pages again', async () => {
    await fetchNow(page)
    await expectOneRowWaiting(page, PAGES.length)
  })

  await test.step('off, the row leaves Waiting; on, it is back', async () => {
    await turnSummaries(page, false)
    await openTasks(page)
    await expectNoneWaiting(page)

    await turnSummaries(page, true)
    await openTasks(page)
    await expectOneRowWaiting(page, PAGES.length)
  })

  await test.step('background work goes on: every page is handled, as one row done today', async () => {
    await pauseWork(page, false)

    // From here on this only looks.
    await openTasks(page)
    await expectAllHandled(page, PAGES.length)
    await openTasks(page)
    await expectAllHandled(page, PAGES.length)
  })
})

test('a backup queues only the pages it brings in, and what “Cancel all” left stays cancelled', async ({
  page,
}) => {
  test.setTimeout(900_000)
  /** Pages tried so far; grows as this goes on. */
  let tried = PAGES.length

  const fresh = newPages('cloud-atlas.test', 5)
  await test.step('a backup brings in new pages: they wait, the ones tried before don’t', async () => {
    await pauseWork(page, true)
    await browseAndBackUp(
      page,
      justNow([
        ...fresh,
        // Two of the new pages again, one of them through another link.
        fresh[0],
        fromNewsletter(fresh[1]),
        // Pages in the archive already, all of them tried.
        PAGES[0],
        PAGES[30],
        fromNewsletter(PAGES[12]),
      ]),
    )
    await openTasks(page)
    await expectPagesLeft(page, fresh.length)
    await expect(summaryRows(page, 'Waiting')).toContainText('You paused it')
    await expect(page.getByText(ROW_PER_PAGE)).toHaveCount(0)
  })

  await test.step('background work goes on: the counts grow by the new pages', async () => {
    await pauseWork(page, false)
    tried += fresh.length
    await openTasks(page)
    await expectAllHandled(page, tried)
    await openTasks(page)
    await expectAllHandled(page, tried)
  })

  const cancelled = newPages('granite-field.example', 6)
  await test.step('“Cancel all”: the pages don’t come back when the page is opened again', async () => {
    await pauseWork(page, true)
    await browseAndBackUp(page, justNow(cancelled))
    await openTasks(page)
    await expectPagesLeft(page, cancelled.length)
    await cancelAll(page)
    await expectNoneWaiting(page)
    await openTasks(page)
    await expectNoneWaiting(page)
  })

  await test.step('nor when the app is started again', async () => {
    await killAndRestartApp()
    await openTasks(page)
    // Time for what the app does when it starts.
    await page.waitForTimeout(5_000)
    await expectNoneWaiting(page)
  })

  const later = newPages('paper-lantern.test', 4)
  // One of the cancelled pages is visited again, so it counts as new.
  const visitedAgain = cancelled[2]
  const brought = later.length + 1
  await test.step('nor with a later backup, which queues what was visited since', async () => {
    await browseAndBackUp(page, justNow([...later, visitedAgain]))
    await openTasks(page)
    await expectPagesLeft(page, brought)
  })

  await test.step('nor when background work goes on', async () => {
    await pauseWork(page, false)
    tried += brought
    await openTasks(page)
    await expectAllHandled(page, tried)
    await openTasks(page)
    await expectAllHandled(page, tried)
  })

  await test.step('“Fetch now” brings them back', async () => {
    await pauseWork(page, true)
    await openTasks(page)
    await expectNoneWaiting(page)
    await fetchNow(page)
    await expectPagesLeft(page, cancelled.length - 1)

    await pauseWork(page, false)
    tried += cancelled.length - 1
    await openTasks(page)
    await expectAllHandled(page, tried)
  })

  // Leave the data folder as it was found, the way a user deletes it.
  await openFresh(page, '/settings/storage')
  await page.getByRole('button', { name: 'Delete…' }).click()
  const dialog = page.getByRole('dialog', { name: 'Delete all data?' })
  await dialog.getByRole('textbox').fill('DELETE')
  await dialog.getByRole('button', { name: 'Delete forever' }).click()
  await expect(page.getByRole('heading', { name: WELCOME })).toBeVisible({
    timeout: 60_000,
  })
})
