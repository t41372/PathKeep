/**
 * Search ranking, as recall.md states it: by score, then by the newest
 * matching visit.
 *
 * Proves: a word in one page's title lists that page above a page with the
 * word only in its address, although the other page was visited more often
 * and more recently; two pages with the same title list the one visited last
 * first; a misspelled search still needs every word, in any order; a search
 * with no exact match says so the moment it starts looking for similar
 * spellings (before any row, never "nothing found" while it looks), can be
 * stopped and searched again, labels what it finds, and says when nothing is
 * spelled close either, in History and in ⌘K alike (`recall.md`, user
 * decision 2026-12-14).
 *
 * The pages (`support/ranking-pages.ts`) go into Chrome's history and are
 * backed up like any other browsing. The typo search is held through a
 * debug-build bridge command (`debug_hold_similar_spellings`), because on
 * these few pages it ends in milliseconds.
 */
import { expect, test, type Page } from '@playwright/test'
import { appendChromeVisits } from '../../scripts/fixtures/synthetic-browsers.mjs'
import { backend, fixture } from './support/fixture'
import {
  IN_ADDRESS,
  IN_TITLE,
  NEWER_TWIN,
  OLDER_TWIN,
  RANKING_PAGES,
  rankingVisitCount,
} from './support/ranking-pages'
import { searchFor, searchIndexCaughtUp } from './support/search-box'

/** Searches History and waits for exactly these pages, in this order. */
async function expectOrder(page: Page, query: string, titles: string[]) {
  await page.goto('/#/browsing/history')
  await searchFor(
    page.getByRole('searchbox', { name: 'Search history' }),
    query,
  )
  await expect(
    page.getByRole('listbox', { name: 'History results' }).getByRole('option'),
  ).toHaveText(
    titles.map((title) => new RegExp(title)),
    { timeout: 30_000 },
  )
}

test('a title match ranks above an address match; the same title, newest first', async ({
  page,
}) => {
  const now = Date.now()
  const visits = RANKING_PAGES.flatMap((ranked) =>
    ranked.ago.map((ago) => ({
      url: ranked.url,
      title: ranked.title,
      at: now - ago,
      typed: false,
      duration: 30_000,
    })),
  ).sort((a, b) => a.at - b.at)
  appendChromeVisits(fixture().files['chrome:Default'], visits)
  await page.goto('/#/browsing/backup')
  await page.getByRole('button', { name: 'Back up now' }).first().click()
  await expect(
    page
      .getByRole('heading', { name: 'Recent runs' })
      .locator('xpath=ancestor::*[.//li][1]')
      .getByRole('listitem')
      .first(),
  ).toContainText(new RegExp(`\\b${rankingVisitCount()} new visits`), {
    timeout: 60_000,
  })
  // A search reads the index as it is when it starts: wait for these visits.
  await searchIndexCaughtUp()

  await expectOrder(page, 'lighthouse', [IN_TITLE.title, IN_ADDRESS.title])
  await expectOrder(page, 'ferry timetable', [
    NEWER_TWIN.title,
    OLDER_TWIN.title,
  ])
})

test('a misspelled search still needs every word, in any order', async ({
  page,
}) => {
  // The title has `journal` last, and another word between the two.
  await expectOrder(page, 'journal lighthhouse', [IN_TITLE.title])
  // `timetable` answers as written beside the typo; `weekly` is on neither page.
  await expectOrder(page, 'ferrry weekly OR timetable', [
    NEWER_TWIN.title,
    OLDER_TWIN.title,
  ])
  // Too short to be a typo and on no page, so the word has no way to answer.
  await page.goto('/#/browsing/history')
  await searchFor(
    page.getByRole('searchbox', { name: 'Search history' }),
    'lighthhouse zq',
  )
  await expect(page.getByText('Nothing found')).toBeVisible({
    timeout: 30_000,
  })
})

test('a search with no exact match says so at once, and its typo search can be stopped', async ({
  page,
}) => {
  const box = () => page.getByRole('searchbox', { name: 'Search history' })
  const rows = page
    .getByRole('listbox', { name: 'History results' })
    .getByRole('option')
  const line = (text: string) => page.getByText(text, { exact: true })
  // Words on a page answer as they are, without the line.
  await expectOrder(page, 'lighthouse', [IN_TITLE.title, IN_ADDRESS.title])
  await expect(page.getByText(/^No exact match/)).toHaveCount(0)
  // Rows a typo search found are never shown as exact matches.
  await expectOrder(page, 'journal lighthhouse', [IN_TITLE.title])
  await expect(
    line(
      'No exact match for “journal lighthhouse”. These pages have a similar spelling.',
    ),
  ).toBeVisible()

  await backend('debug_hold_similar_spellings', { held: true })
  try {
    await page.goto('/#/browsing/history')
    await searchFor(box(), 'ferrry timetable')
    await expect(
      line(
        'No exact match for “ferrry timetable”. Looking for pages with a similar spelling…',
      ),
    ).toBeVisible({ timeout: 30_000 })
    await expect(line('Nothing found')).toHaveCount(0)
    await page
      .getByRole('button', { name: 'Stop looking for similar spellings' })
      .click()
    await expect(
      line(
        'Looking for pages spelled like “ferrry timetable” stopped before it found any.',
      ),
    ).toBeVisible()
    await expect(rows).toHaveCount(0)
  } finally {
    await backend('debug_hold_similar_spellings', { held: false })
  }
  await page.getByRole('button', { name: 'Search again' }).click()
  await expect(rows).toHaveText(
    [NEWER_TWIN.title, OLDER_TWIN.title].map((title) => new RegExp(title)),
    { timeout: 30_000 },
  )
  await expect(
    line(
      'No exact match for “ferrry timetable”. These pages have a similar spelling.',
    ),
  ).toBeVisible()

  // Nothing is spelled close to `zq` either, and the empty state says so.
  await page.goto('/#/browsing/history')
  await searchFor(box(), 'lighthhouse zq')
  await expect(
    line(
      'No visits match “lighthhouse zq”, and no page has a similar spelling. Try fewer words, or another search mode.',
    ),
  ).toBeVisible({ timeout: 30_000 })

  // ⌘K labels them too.
  await page.keyboard.press('ControlOrMeta+k')
  const palette = page.getByRole('dialog', { name: 'Search and commands' })
  const input = palette.getByRole('combobox')
  const found = palette.getByRole('group', { name: 'Pages' })
  const said = (text: string) => found.getByText(text, { exact: true })
  await input.fill('journal lighthhouse')
  await input.press('Enter')
  await expect(found.getByRole('option', { name: IN_TITLE.title })).toBeVisible(
    { timeout: 30_000 },
  )
  await expect(
    said(
      'No exact match for “journal lighthhouse”. These pages have a similar spelling.',
    ),
  ).toBeVisible()

  // And says it the moment it starts looking, and stops when asked.
  await backend('debug_hold_similar_spellings', { held: true })
  try {
    await input.fill('ferrry timetable')
    await input.press('Enter')
    await expect(
      said(
        'No exact match for “ferrry timetable”. Looking for pages with a similar spelling…',
      ),
    ).toBeVisible({ timeout: 30_000 })
    await found
      .getByRole('button', { name: 'Stop looking for similar spellings' })
      .click()
    await expect(
      said(
        'Looking for pages spelled like “ferrry timetable” stopped before it found any.',
      ),
    ).toBeVisible()
    await expect(
      found.getByRole('option', { name: NEWER_TWIN.title }),
    ).toHaveCount(0)
  } finally {
    await backend('debug_hold_similar_spellings', { held: false })
  }
  await found.getByRole('button', { name: 'Search again' }).click()
  // The twins share a title, so both rows answer to it.
  await expect(
    found.getByRole('option', { name: NEWER_TWIN.title }),
  ).toHaveCount(2, { timeout: 30_000 })
  await expect(
    said(
      'No exact match for “ferrry timetable”. These pages have a similar spelling.',
    ),
  ).toBeVisible()

  await input.fill('lighthhouse zq')
  await input.press('Enter')
  await expect(
    said('No page matches “lighthhouse zq”, and none has a similar spelling.'),
  ).toBeVisible({ timeout: 30_000 })
  await page.keyboard.press('Escape')
  await expect(palette).toBeHidden()
})
