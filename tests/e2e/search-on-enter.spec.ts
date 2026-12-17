/**
 * A search starts when it is asked for, and a search on screen stays put
 * (`ux-principles.md`「搜尋什麼時候開始」, `recall.md` §搜尋框).
 *
 * Proves, in History:
 * - typing, and an input method's Enter, search nothing; the timeline stays
 *   and the search button lights up; Enter then starts exactly one search,
 *   and the button stays usable on the words searched;
 * - new words leave the results on screen, with a line saying which words
 *   they are for; after Enter the old rows stay (marked busy) until the new
 *   search answers, and the list is never empty in between;
 * - scrolling to the end adds the next page under the first one: nothing
 *   starts over, and the first rows are still there;
 * - a backup that ends while results are on screen leaves them as they are
 *   and says newer changes aren't in them; Enter on the same words searches
 *   again (results never refresh by themselves) and finds the new page.
 * Neither box corrects or capitalizes what is typed in it.
 * And in ⌘K: typing filters the commands but searches nothing; Enter on
 * 「Search for “…”」 asks once; new words dim the answer until the next Enter;
 * words a command matches put it first, and Enter runs it.
 *
 * Every search is counted at the transport (`start_search`, `query_history`
 * on the dev IPC bridge). Proving that something does not happen needs a
 * wait: each such wait is longer than the old typing delay (250 ms) by far.
 */
import { expect, test, type Page } from '@playwright/test'
import { appendChromeVisits } from '../../scripts/fixtures/synthetic-browsers.mjs'
import {
  lastBrowsingRun,
  waitForBrowsingRunAfter,
} from './support/agent-backup'
import { countRequests } from './support/count-requests'
import { unlockIfLocked } from './support/app'
import { archivedVisits, fixture } from './support/fixture'
import { PART_ONE, PART_TWO } from './support/quillwort-pages'
import { expectLookupText, searchIndexCaughtUp } from './support/search-box'

/** Longer than any typing delay the app ever had; long enough to see a search start. */
const QUIET_MS = 1_500

async function openHistory(page: Page) {
  await page.goto('/#/browsing/history')
  await unlockIfLocked(page)
  const box = page.getByRole('searchbox', { name: 'Search history' })
  await expect(box).toBeVisible()
  return box
}

const results = (page: Page) =>
  page.getByRole('listbox', { name: 'History results' })

/**
 * Waits for the backup this click started, not for the text: an earlier
 * project's backup can have added as many visits and already say so.
 */
async function backUpFromBackupPage(page: Page, visits: number) {
  const before = await lastBrowsingRun()
  await page.goto('/#/browsing/backup')
  await unlockIfLocked(page)
  await page.getByRole('button', { name: 'Back up now' }).first().click()
  await waitForBrowsingRunAfter(before?.id)
  await expect(
    page
      .getByRole('heading', { name: 'Recent runs' })
      .locator('xpath=ancestor::*[.//li][1]')
      .getByRole('listitem')
      .first(),
  ).toContainText(new RegExp(`\\b${visits} new visits?`), { timeout: 60_000 })
}

function visitsOf(target: { url: string; title: string }, count: number) {
  const now = Date.now()
  return Array.from({ length: count }, (_, index) => ({
    ...target,
    at: now - (count - index) * 60_000,
    typed: false,
    duration: 30_000,
  }))
}

// Each test searches what the archive held before it started.
test.beforeEach(async () => {
  await searchIndexCaughtUp()
})

test('typing searches nothing; Enter searches once, and the rows stay until the new ones come', async ({
  page,
}) => {
  const tokioPages = new Set(
    archivedVisits()
      .filter((visit) =>
        `${visit.title} ${visit.url}`.toLowerCase().includes('tokio'),
      )
      .map((visit) => visit.url),
  ).size
  expect(tokioPages, 'the fixture has several tokio pages').toBeGreaterThan(2)

  const box = await openHistory(page)
  await expectLookupText(box)
  const button = box
    .locator('..')
    .getByRole('button', { name: 'Search', exact: true })
  const timeline = page.getByRole('listbox', { name: 'History timeline' })
  await expect(timeline.getByRole('option').first()).toBeVisible()
  await expect(button).toBeDisabled()
  const starts = countRequests(page, 'start_search')

  // Typed one key at a time, as a person does; then the Enter an input
  // method sends while it composes (it picks a candidate, it doesn't search).
  await box.pressSequentially('tokio', { delay: 60 })
  await box.dispatchEvent('keydown', { key: 'Enter', isComposing: true })
  await box.dispatchEvent('keydown', { key: 'Enter', keyCode: 229 })
  await expect(button).toBeEnabled()
  await page.waitForTimeout(QUIET_MS)
  expect(starts, 'typing alone searched').toHaveLength(0)
  await expect(timeline.getByRole('option').first()).toBeVisible()
  expect(new URL(page.url()).hash).not.toContain('q=')

  await box.press('Enter')
  await expect(results(page).getByRole('option')).toHaveCount(tokioPages, {
    timeout: 30_000,
  })
  expect(starts).toHaveLength(1)
  expect(starts[0]).toContain('"tokio"')
  // Muted now, but Enter's twin: on these words it would search again.
  await expect(button).toBeEnabled()

  // New words: the results stay, and say whose they are.
  await box.fill('why I left tokio')
  await expect(
    page.getByText('Results for “tokio” · press Enter to search the new text', {
      exact: true,
    }),
  ).toBeVisible()
  await page.waitForTimeout(QUIET_MS)
  expect(starts).toHaveLength(1)
  await expect(results(page).getByRole('option')).toHaveCount(tokioPages)

  // Hold the next search at the transport: the old rows stay meanwhile.
  let release = () => {}
  const held = new Promise<void>((resolve) => (release = resolve))
  await page.route('**/commands/start_search', async (route) => {
    await held
    await route.continue()
  })
  // Notes it if the list is ever empty from here until the new rows land.
  await page.evaluate(() => {
    const watch = window as unknown as { emptied?: boolean }
    watch.emptied = false
    const check = () => {
      const list = document.querySelector(
        '[role="listbox"][aria-label="History results"]',
      )
      if (!list?.querySelector('[role="option"]')) watch.emptied = true
    }
    new MutationObserver(check).observe(document.body, {
      subtree: true,
      childList: true,
    })
  })
  await box.press('Enter')
  await expect.poll(() => starts.length).toBe(2)
  await expect(results(page)).toHaveAttribute('aria-busy', 'true')
  await expect(results(page).getByRole('option')).toHaveCount(tokioPages)
  await expect(
    page.getByText(/press Enter to search the new text/),
  ).toHaveCount(0)

  release()
  const answer = results(page).getByRole('option')
  await expect(answer).toHaveCount(1, { timeout: 30_000 })
  await expect(answer).toContainText('Hacker News · Why I left tokio')
  await expect(results(page)).not.toHaveAttribute('aria-busy', 'true')
  expect(
    await page.evaluate(
      () => (window as unknown as { emptied?: boolean }).emptied,
    ),
    'the list was empty while the new search started',
  ).toBe(false)
  await page.unroute('**/commands/start_search')

  // Esc empties the box and goes back to the timeline at once.
  await box.press('Escape')
  await expect(box).toHaveValue('')
  await expect(timeline.getByRole('option').first()).toBeVisible()
  expect(starts).toHaveLength(2)
})

test('the next page comes under the first; nothing starts over', async ({
  page,
}) => {
  const visits = archivedVisits()
  const pages = new Set(visits.map((visit) => visit.url)).size
  expect(pages, 'more pages than one page of results').toBeGreaterThan(100)
  expect(
    visits.every((visit) => visit.url.startsWith('https://')),
    'every fixture URL contains the word',
  ).toBe(true)

  const box = await openHistory(page)
  const starts = countRequests(page, 'start_search')
  const nextPages = countRequests(page, 'next_search_page')
  await box.fill('https')
  await box.press('Enter')

  // Counted and sorted: the first page is final. Earlier tests in this
  // project add pages of their own, so the count is at least the fixture's.
  const settled = page.getByText(/^[\d,]+ pages · [\d,]+ visits · Full text$/)
  await expect(settled).toBeVisible({ timeout: 30_000 })
  const shown = Number(
    (await settled.innerText()).split(' ')[0].replaceAll(',', ''),
  )
  expect(shown).toBeGreaterThanOrEqual(pages)
  const list = results(page)
  const rows = list.getByRole('option')
  // textContent, the text toHaveText compares (innerText adds line breaks).
  const first = (await rows.first().textContent()) ?? ''
  const rowHeight = await rows
    .first()
    .locator('..')
    .evaluate((element) => element.getBoundingClientRect().height)

  // At least the second page's rows under the first page's hundred.
  const scroller = list.locator('..')
  await expect
    .poll(
      async () => {
        await scroller.evaluate((element) =>
          element.scrollTo({ top: element.scrollHeight }),
        )
        return list.evaluate(
          (element) => element.getBoundingClientRect().height,
        )
      },
      { timeout: 30_000 },
    )
    .toBeGreaterThanOrEqual(Math.min(shown, 200) * rowHeight)
  expect(nextPages.length).toBeGreaterThan(0)
  expect(starts, 'the search started over').toHaveLength(1)

  await scroller.evaluate((element) => element.scrollTo({ top: 0 }))
  await expect(rows.first()).toHaveText(first)
  await expect(list).not.toHaveAttribute('aria-busy', 'true')
  expect(starts).toHaveLength(1)
})

test('a backup that ends under the results leaves them; Enter on the same words searches again', async ({
  page,
}) => {
  const chrome = fixture().files['chrome:Default']
  appendChromeVisits(chrome, visitsOf(PART_ONE, PART_ONE.visits))
  await backUpFromBackupPage(page, PART_ONE.visits)
  // A search reads the index as it is when it starts.
  await searchIndexCaughtUp()

  const box = await openHistory(page)
  const starts = countRequests(page, 'start_search')
  await box.fill('quillwort')
  await box.press('Enter')
  const rows = results(page).getByRole('option')
  await expect(rows).toHaveCount(1, { timeout: 30_000 })
  await expect(rows).toContainText(PART_ONE.title)
  expect(starts).toHaveLength(1)

  // The second part is browsed, and backed up from ⌘K: History stays open.
  appendChromeVisits(chrome, visitsOf(PART_TWO, PART_TWO.visits))
  const before = await lastBrowsingRun()
  await page.keyboard.press('ControlOrMeta+k')
  const palette = page.getByRole('dialog', { name: 'Search and commands' })
  await palette.getByRole('combobox').fill('back up now')
  await palette
    .getByRole('group', { name: 'Actions' })
    .getByRole('option', { name: 'Back up now', exact: true })
    .click()
  await expect(palette).toBeHidden()

  // Once the backup ends and the index has its visits, the screen says so.
  // The line comes as soon as the index holds anything the results don't,
  // and a backup reaches the index in more than one write: Enter between
  // two of them searches part of it, and the line comes back. So the backup
  // and the index are waited for, not the line.
  await waitForBrowsingRunAfter(before?.id)
  await searchIndexCaughtUp()
  const notice = page
    .getByRole('status')
    .filter({ hasText: 'Newer changes aren’t in these results.' })
  await expect(notice).toBeVisible({ timeout: 30_000 })
  await expect(rows).toHaveCount(1)
  await expect(rows).toContainText(PART_ONE.title)
  await expect(results(page)).not.toHaveAttribute('aria-busy', 'true')
  expect(starts, 'the search started over by itself').toHaveLength(1)

  // Enter on the words on screen searches them again, as "Search again" does.
  await expect(box).toHaveValue('quillwort')
  await box.press('Enter')
  await expect.poll(() => starts.length).toBe(2)
  await expect(rows).toHaveCount(2, { timeout: 30_000 })
  await expect(rows.filter({ hasText: PART_ONE.title })).toHaveCount(1)
  await expect(rows.filter({ hasText: PART_TWO.title })).toHaveCount(1)
  await expect(notice).toHaveCount(0)
  expect(starts).toHaveLength(2)
})

test('⌘K searches the archive on Enter only; commands filter as you type', async ({
  page,
}) => {
  await openHistory(page)
  // ⌘K's pages come from History's search stream.
  const asked = countRequests(page, 'start_search', 'quillwort')

  await page.keyboard.press('ControlOrMeta+k')
  const palette = page.getByRole('dialog', { name: 'Search and commands' })
  const box = palette.getByRole('combobox')
  await expectLookupText(box)
  await box.pressSequentially('quillwort', { delay: 60 })
  const searchRow = palette.getByRole('option', {
    name: 'Search for “quillwort”',
  })
  await expect(searchRow).toHaveAttribute('aria-selected', 'true')
  await page.waitForTimeout(QUIET_MS)
  expect(asked, 'typing searched the archive').toHaveLength(0)
  await expect(palette.getByRole('group', { name: 'Pages' })).toHaveCount(0)

  await box.press('Enter')
  const found = palette.getByRole('group', { name: 'Pages' })
  await expect(found.getByRole('option', { name: PART_ONE.title })).toBeVisible(
    { timeout: 30_000 },
  )
  await expect(
    found.getByRole('option', { name: PART_TWO.title }),
  ).toBeVisible()
  expect(asked).toHaveLength(1)

  // More words: the answer stays, dimmed, until Enter.
  await box.pressSequentially(' two', { delay: 60 })
  await expect(
    palette.getByText(
      'Results for “quillwort” · press Enter to search the new text',
      { exact: true },
    ),
  ).toBeVisible()
  await page.waitForTimeout(QUIET_MS)
  expect(asked).toHaveLength(1)
  await expect(
    found.getByRole('option', { name: PART_ONE.title }),
  ).toBeVisible()

  await expect(
    palette.getByRole('option', { name: 'Search for “quillwort two”' }),
  ).toHaveAttribute('aria-selected', 'true')
  await box.press('Enter')
  await expect(found.getByRole('option', { name: PART_ONE.title })).toHaveCount(
    0,
    { timeout: 30_000 },
  )
  await expect(
    found.getByRole('option', { name: PART_TWO.title }),
  ).toBeVisible()
  expect(asked).toHaveLength(2)
  await page.keyboard.press('Escape')
  await expect(palette).toBeHidden()

  // Words a command matches: it comes first, and Enter runs it without
  // searching the archive (⌘K is a quick way to commands first).
  const anyQuery = [
    ...['start_search', 'query_history'].map((command) =>
      countRequests(page, command),
    ),
  ]
  await page.keyboard.press('ControlOrMeta+k')
  await box.pressSequentially('settings', { delay: 60 })
  await expect(
    palette
      .getByRole('group', { name: 'Go to' })
      .getByRole('option', { name: 'Settings', exact: true }),
  ).toHaveAttribute('aria-selected', 'true')
  await expect(
    palette.getByRole('option', { name: 'Search for “settings”' }),
  ).toBeVisible()
  await box.press('Enter')
  await expect(palette).toBeHidden()
  await expect(page).toHaveURL(/#\/settings/)
  await page.waitForTimeout(QUIET_MS)
  expect(
    anyQuery.flat(),
    'a matching command searched the archive',
  ).toHaveLength(0)
})
