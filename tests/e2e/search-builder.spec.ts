/**
 * History's sort menu and Advanced search.
 *
 * Proves: "Oldest first" lists what a search finds by each page's first
 * visit and the row shows that visit, "Newest first" by each page's latest
 * visit, "Most visited" by its visits, with the count the order goes by on
 * the row; the order is kept in the URL, survives a reload and holds in
 * Regex mode, which ranks by visits too and where "Best match" can't be
 * picked and the menu says why. Scrolled to its end, a regex search lists
 * every page it matches once, in its order and with its visits, past the
 * first page of results, whether it reads only the pages that hold a word
 * of the pattern or walks every visit. Advanced
 * search's Words tab writes "all of", "any of" and "none of" as one query
 * that finds what Google would (tokio, and runtime or smol, but not google):
 * the page about smol alone, which an OR splitting the whole query would
 * also find, is not listed. Its Pattern tab turns the examples into regexes
 * that find exactly the fixture's matching pages, so typed punctuation is
 * escaped and "one of" and "anything up to the next /" mean what they say;
 * a pattern put together piece by piece does the same.
 */
import {
  expect,
  test,
  type Locator,
  type Page,
  type TestInfo,
} from '@playwright/test'
import { FIXTURE_SCENES } from '../../scripts/fixtures/synthetic-browsers.mjs'
import { unlockIfLocked } from './support/app'
import {
  archivedVisits,
  backend,
  expectCount,
  parseCount,
  type FixtureVisit,
} from './support/fixture'
import { searchFor } from './support/search-box'

interface FoundPage {
  title: string
  first: number
  last: number
  visits: number
}

/** The pages a search should find, worked out from the visits the fixture wrote. */
function pagesMatching(matches: (visit: FixtureVisit) => boolean) {
  const pages = new Map<string, FoundPage>()
  for (const visit of archivedVisits().filter(matches)) {
    const found = pages.get(visit.url)
    if (found) {
      found.first = Math.min(found.first, visit.at)
      found.last = Math.max(found.last, visit.at)
      found.visits += 1
    } else {
      pages.set(visit.url, {
        title: visit.title,
        first: visit.at,
        last: visit.at,
        visits: 1,
      })
    }
  }
  return [...pages.values()]
}

const words = (visit: FixtureVisit) =>
  `${visit.title} ${visit.url}`.toLowerCase()

interface Annotation {
  url: string
  notes: string
  tags: string[]
}

/**
 * Each address's note and tags as the archive holds them now. Full-text
 * search reads them too, and specs that ran earlier write some (history.spec
 * notes "runtime" on the Hacker News page).
 */
async function annotationWords() {
  const found = new Map<string, string>()
  let cursor: string | null = null
  do {
    const page: { items: Annotation[]; nextCursor: string | null } =
      await backend('list_url_annotations', { cursor })
    for (const item of page.items)
      found.set(item.url, `${item.notes} ${item.tags.join(' ')}`.toLowerCase())
    cursor = page.nextCursor
  } while (cursor)
  return found
}
const results = (page: Page) =>
  page.getByRole('listbox', { name: 'History results' }).getByRole('option')
const searchBox = (page: Page) =>
  page.getByRole('searchbox', { name: 'Search history' })
const builder = (page: Page) =>
  page.getByRole('dialog', { name: 'Advanced search' })
const preview = (page: Page) =>
  builder(page).getByRole('status', { name: 'Searches for' })

async function visit(page: Page, url: string) {
  await page.goto(url)
  await unlockIfLocked(page)
}

/** Waits for the exact "N pages · M visits · mode" line, then records both numbers. */
async function expectTotals(
  page: Page,
  testInfo: TestInfo,
  name: string,
  mode: 'Full text' | 'Regex',
  found: FoundPage[],
) {
  const want = {
    pages: found.length,
    visits: found.reduce((sum, page) => sum + page.visits, 0),
  }
  const pattern = new RegExp(`^([\\d,]+) pages? · ([\\d,]+) visits? · ${mode}$`)
  const header = page.getByText(new RegExp(`visits? · ${mode}$`))
  let actual = { pages: Number.NaN, visits: Number.NaN }
  await expect
    .poll(async () => {
      const match = (await header.innerText().catch(() => '')).match(pattern)
      actual = match
        ? { pages: parseCount(match[1]), visits: parseCount(match[2]) }
        : { pages: Number.NaN, visits: Number.NaN }
      return actual
    })
    .toEqual(want)
  await expectCount(testInfo, `${name}: pages`, actual.pages, want.pages)
  await expectCount(testInfo, `${name}: visits`, actual.visits, want.visits)
}

/** Each of these pages is listed once (and, with the totals, nothing else is). */
async function expectListed(page: Page, found: FoundPage[]) {
  for (const { title } of found)
    await expect(results(page).filter({ hasText: title }), title).toHaveCount(1)
}

/** The first rows, in order, are these pages. */
async function expectOrder(page: Page, titles: string[]) {
  for (const [index, title] of titles.entries())
    await expect(results(page).nth(index), `row ${index + 1}`).toContainText(
      title,
    )
}

/** Scrolls to the end until nothing more loads: every page of results is in the list. */
async function loadEveryPage(list: Locator) {
  let height = -1
  for (let step = 0; step < 200; step++) {
    const now = await list.evaluate((box) => {
      const scroller = box.parentElement!
      scroller.scrollTop = scroller.scrollHeight
      // While a page loads, the list ends in rows with no result in them.
      const loading = [...box.children].some(
        (row) => !row.querySelector('[role="option"]'),
      )
      return loading ? -1 : scroller.scrollHeight
    })
    if (now >= 0 && now === height) return
    height = now
    await list.page().waitForTimeout(300)
  }
}

/** The text of every row, top to bottom, read by scrolling down from the top. */
async function readEveryRow(list: Locator) {
  const rows = new Map<number, string>()
  for (let step = 0; step < 500; step++) {
    const view = await list.evaluate((box, first) => {
      const scroller = box.parentElement!
      if (first) scroller.scrollTop = 0
      const shown = [...box.children].map((row) => ({
        // The list only draws the rows near the screen, each at its offset.
        top: Number(
          /translateY\(([\d.]+)px\)/.exec(
            (row as HTMLElement).style.transform,
          )?.[1],
        ),
        text:
          row.querySelector<HTMLElement>('[role="option"]')?.innerText ?? '',
      }))
      const atEnd =
        scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 1
      scroller.scrollTop += scroller.clientHeight / 2
      return { shown, atEnd }
    }, step === 0)
    for (const row of view.shown) rows.set(row.top, row.text)
    if (view.atEnd) break
    await list.page().waitForTimeout(50)
  }
  return [...rows.entries()].sort(([a], [b]) => a - b).map(([, text]) => text)
}

/** Scrolled to its end, the list holds these pages once each, in this order, with their visits. */
async function expectEveryRow(
  page: Page,
  testInfo: TestInfo,
  name: string,
  want: FoundPage[],
) {
  const list = page.getByRole('listbox', { name: 'History results' })
  const titles = new Set(want.map((found) => found.title))
  const row = (title: string, visits: number) => `${title} (${visits})`
  let rows: string[] = []
  await expect
    .poll(
      async () => {
        await loadEveryPage(list)
        rows = (await readEveryRow(list)).map((text) => {
          const lines = text.split('\n').map((line) => line.trim())
          const visits = lines.find((line) => /^[\d,]+ visits?$/.test(line))
          return row(
            lines.find((line) => titles.has(line)) ?? lines.join(' / '),
            visits ? parseCount(visits) : Number.NaN,
          )
        })
        return rows
      },
      { timeout: 60_000, intervals: [1_000] },
    )
    .toEqual(want.map((found) => row(found.title, found.visits)))
  await testInfo.attach(name, {
    body: JSON.stringify(rows, null, 2),
    contentType: 'application/json',
  })
}

async function pickSort(page: Page, from: string, to: string) {
  await page.getByRole('button', { name: `Sort results: ${from}` }).click()
  await page.getByRole('menuitemradio', { name: new RegExp(`^${to}`) }).click()
  await expect(
    page.getByRole('button', { name: `Sort results: ${to}` }),
  ).toBeVisible()
}

const shortDay = (at: number) =>
  new Intl.DateTimeFormat('en', { month: 'short', day: 'numeric' }).format(
    new Date(at),
  )

test('the sort menu orders results by first or latest visit and keeps the order', async ({
  page,
}, testInfo) => {
  const notes = await annotationWords()
  const found = pagesMatching((visit) =>
    `${words(visit)} ${notes.get(visit.url) ?? ''}`.includes('tokio'),
  )
  const byFirst = [...found].sort((a, b) => a.first - b.first)
  const byLatest = [...found].sort((a, b) => b.last - a.last)
  const byVisits = [...found].sort(
    (a, b) => b.visits - a.visits || b.last - a.last,
  )
  const top = (pages: FoundPage[]) => pages.slice(0, 5).map((p) => p.title)
  expect(found.length, 'enough pages to see an order').toBeGreaterThan(5)
  // Whether these pages' orders differ from each other depends on the day the
  // fixture was made, so nothing is claimed about that here: the three pages
  // at the end of this test are made so that theirs always do.

  await visit(page, '/#/browsing/history?q=tokio')
  await expectTotals(page, testInfo, 'tokio', 'Full text', found)

  await pickSort(page, 'Best match', 'Oldest first')
  await expect(page).toHaveURL(/[?&]sort=oldest(&|$)/)
  await expectOrder(page, top(byFirst))
  // The row shows the page's first visit, not its latest.
  await expect(results(page).first()).toContainText(shortDay(byFirst[0].first))

  await pickSort(page, 'Oldest first', 'Most visited')
  await expect(page).toHaveURL(/[?&]sort=visits(&|$)/)
  await expectOrder(page, top(byVisits))
  // The count on the row is the one the order goes by.
  await expect(results(page).first()).toContainText(
    `${byVisits[0].visits.toLocaleString('en-US')} visits`,
  )

  await pickSort(page, 'Most visited', 'Newest first')
  await expect(page).toHaveURL(/[?&]sort=newest(&|$)/)
  await expectOrder(page, top(byLatest))

  await page.reload()
  await unlockIfLocked(page)
  await expect(
    page.getByRole('button', { name: 'Sort results: Newest first' }),
  ).toBeVisible()
  await expectOrder(page, top(byLatest))

  // A regex has no best match: the order holds, and the menu says why.
  await page.getByRole('radio', { name: 'Regex' }).click()
  await expectTotals(page, testInfo, 'regex tokio', 'Regex', found)
  await page.getByRole('button', { name: 'Sort results: Newest first' }).click()
  await expect(
    page.getByRole('menuitemradio', { name: /^Best match/ }),
  ).toBeDisabled()
  await expect(
    page.getByText(
      'A regex either matches or it doesn’t, so there’s no best match.',
    ),
  ).toBeVisible()
  await page.getByRole('menuitemradio', { name: /^Oldest first/ }).click()
  await expectOrder(page, top(byFirst))
  await pickSort(page, 'Oldest first', 'Most visited')
  await expectOrder(page, top(byVisits))
  await pickSort(page, 'Most visited', 'Oldest first')

  await page.getByRole('radio', { name: 'Full text' }).click()
  await expect(
    page.getByRole('button', { name: 'Sort results: Oldest first' }),
  ).toBeVisible()
  await expectOrder(page, top(byFirst))

  // Three pages made so that the orders cannot stand in for one another
  // (`FIXTURE_SCENES.sortOrders`): by first visit, by latest visit, by the
  // latest visit backwards and by number of visits are four different orders.
  // An order sorted by the wrong date, or by the right one the wrong way
  // round, shows here whatever day the fixture was made.
  const { word } = FIXTURE_SCENES.sortOrders
  const three = pagesMatching((visit) => words(visit).includes(word))
  const titles = (pages: FoundPage[]) => pages.map((found) => found.title)
  const oldest = titles([...three].sort((a, b) => a.first - b.first))
  const newest = titles([...three].sort((a, b) => b.last - a.last))
  const mostVisited = titles([...three].sort((a, b) => b.visits - a.visits))
  expect(three).toHaveLength(3)
  expect(
    new Set(
      [oldest, newest, [...newest].reverse(), mostVisited].map((order) =>
        order.join(' | '),
      ),
    ).size,
    'the four orders differ',
  ).toBe(4)
  await visit(page, `/#/browsing/history?q=${word}`)
  await expectTotals(page, testInfo, word, 'Full text', three)
  await pickSort(page, 'Best match', 'Oldest first')
  await expectOrder(page, oldest)
  await pickSort(page, 'Oldest first', 'Most visited')
  await expectOrder(page, mostVisited)
  await pickSort(page, 'Most visited', 'Newest first')
  await expectOrder(page, newest)
})

test('a regex search lists every page it matches once, in order, through its last page', async ({
  page,
}, testInfo) => {
  // Four lists of more than a page each, and each read waits for its rows.
  test.setTimeout(300_000)
  // Every address in the fixture starts with "https". `^ht` has no three
  // letters in a row for the search index to look up, so the search walks
  // every visit; `https?:` has "http", so it reads only the pages that hold
  // it. Either finds more pages than one page of results holds.
  for (const pattern of ['^ht', 'https?:']) {
    const regex = new RegExp(pattern, 'i')
    const found = pagesMatching(
      (visit) => regex.test(visit.url) || regex.test(visit.title),
    )
    expect(found.length, 'more pages than a page of results').toBeGreaterThan(
      100,
    )

    await visit(page, '/#/browsing/history')
    // The mode switch shows once there is a search.
    await searchFor(searchBox(page), 'tokio')
    await page.getByRole('radio', { name: 'Regex' }).click()
    await searchFor(searchBox(page), pattern)
    await expectTotals(page, testInfo, `regex ${pattern}`, 'Regex', found)
    await expectEveryRow(
      page,
      testInfo,
      `regex ${pattern}, newest first`,
      [...found].sort((a, b) => b.last - a.last),
    )
    await pickSort(page, 'Newest first', 'Most visited')
    await expectEveryRow(
      page,
      testInfo,
      `regex ${pattern}, most visited`,
      [...found].sort((a, b) => b.visits - a.visits || b.last - a.last),
    )
  }
})

test('Advanced search writes all, any and none of these words as one query', async ({
  page,
}, testInfo) => {
  const notes = await annotationWords()
  const has = (visit: FixtureVisit, word: string) =>
    `${words(visit)} ${notes.get(visit.url) ?? ''}`.includes(word)
  const want = pagesMatching(
    (visit) =>
      has(visit, 'tokio') &&
      (has(visit, 'runtime') || has(visit, 'smol')) &&
      !has(visit, 'google'),
  )
  // Read with OR splitting the whole query ("tokio runtime", or "smol"), the
  // same text would also find pages about smol alone.
  const splitWhole = pagesMatching(
    (visit) =>
      ((has(visit, 'tokio') && has(visit, 'runtime')) || has(visit, 'smol')) &&
      !has(visit, 'google'),
  )
  expect(want.length).toBeGreaterThan(0)
  expect(splitWhole.length).toBeGreaterThan(want.length)
  const smolOnly = splitWhole.find(
    (page) => !want.some((other) => other.title === page.title),
  )!

  await visit(page, '/#/browsing/history')
  await page.getByRole('button', { name: 'Advanced search' }).click()
  const form = builder(page)
  await form.getByLabel('All of these words', { exact: true }).fill('tokio')
  await form
    .getByLabel('Any of these words', { exact: true })
    .fill('runtime smol')
  await form.getByLabel('None of these words', { exact: true }).fill('google')
  const query = 'tokio runtime OR smol -google'
  await expect(preview(page)).toHaveText(query)
  await form.getByRole('button', { name: 'Search', exact: true }).click()
  await expect(form).toBeHidden()

  await expect(searchBox(page)).toHaveValue(query)
  await expectTotals(page, testInfo, 'words', 'Full text', want)
  await expectListed(page, want)
  await expect(results(page).filter({ hasText: smolOnly.title })).toHaveCount(0)

  // A word that starts and ends with a slash stays a word, not a regex.
  await page.getByRole('button', { name: 'Advanced search' }).click()
  await form.getByRole('button', { name: 'Clear', exact: true }).click()
  await form.getByLabel('All of these words', { exact: true }).fill('/docs/')
  await expect(preview(page)).toHaveText('"/docs/"')
  await form.getByRole('button', { name: 'Search', exact: true }).click()
  await expect(page.getByRole('radio', { name: 'Full text' })).toBeChecked()
  await expect(page.getByText(/visits? · Full text$/)).toBeVisible()
})

test('Advanced search turns pieces into a regex that finds exactly the matching pages', async ({
  page,
}, testInfo) => {
  const matching = (regex: RegExp) =>
    pagesMatching((visit) => regex.test(visit.url) || regex.test(visit.title))
  // Unescaped, `item?id=` would ask for "iteid=" or "itemid=", and find nothing.
  const hackerNews = matching(/news\.ycombinator\.com\/item\?id=\d+/i)
  const githubThreads = matching(
    /github\.com\/[^/]+\/[^/]+\/(?:pull|issues)\/\d+/i,
  )
  const docsPages = matching(/docs\.rs\/[^/]+\/latest\//i)
  // A piece ending in a space keeps it: "Rust " is not "Rust" ("smol - Rust").
  const rustWord = matching(/rust /i)
  for (const found of [hackerNews, githubThreads, docsPages, rustWord])
    expect(found.length).toBeGreaterThan(0)
  expect(rustWord.length).toBeLessThan(matching(/rust/i).length)

  await visit(page, '/#/browsing/history')
  await page.getByRole('button', { name: 'Advanced search' }).click()
  await builder(page).getByRole('tab', { name: 'Pattern' }).click()
  await builder(page)
    .getByRole('button', { name: 'Hacker News threads' })
    .click()
  await expect(preview(page)).toHaveText(
    'news\\.ycombinator\\.com/item\\?id=\\d+',
  )
  await builder(page)
    .getByRole('button', { name: 'Search', exact: true })
    .click()
  await expect(searchBox(page)).toHaveValue(
    'news\\.ycombinator\\.com/item\\?id=\\d+',
  )
  await expect(page.getByRole('radio', { name: 'Regex' })).toBeChecked()
  await expectTotals(page, testInfo, 'Hacker News threads', 'Regex', hackerNews)
  await expectListed(page, hackerNews)

  // In Regex mode the form opens on Pattern.
  await page.getByRole('button', { name: 'Advanced search' }).click()
  await builder(page)
    .getByRole('button', { name: 'GitHub pull requests and issues' })
    .click()
  await expect(preview(page)).toHaveText(
    'github\\.com/[^/]+/[^/]+/(?:pull|issues)/\\d+',
  )
  await builder(page)
    .getByRole('button', { name: 'Search', exact: true })
    .click()
  await expectTotals(page, testInfo, 'GitHub threads', 'Regex', githubThreads)
  await expectListed(page, githubThreads)

  // Piece by piece: docs.rs/, anything up to the next /, then /latest/.
  await page.getByRole('button', { name: 'Advanced search' }).click()
  const form = builder(page)
  await form.getByRole('button', { name: 'Clear', exact: true }).click()
  await form.getByLabel('Piece 1: This text').fill('docs.rs/')
  await form.getByRole('button', { name: 'Add a piece' }).click()
  await page
    .getByRole('menuitem', { name: 'Anything up to the next /' })
    .click()
  await form.getByRole('button', { name: 'Add a piece' }).click()
  await page.getByRole('menuitem', { name: 'This text' }).click()
  await form.getByLabel('Piece 3: This text').fill('/latest/')
  await expect(preview(page)).toHaveText('docs\\.rs/[^/]+/latest/')
  await form.getByRole('button', { name: 'Search', exact: true }).click()
  await expectTotals(page, testInfo, 'docs.rs pieces', 'Regex', docsPages)
  await expectListed(page, docsPages)

  await page.getByRole('button', { name: 'Advanced search' }).click()
  await form.getByRole('button', { name: 'Clear', exact: true }).click()
  await form.getByLabel('Piece 1: This text').fill('Rust ')
  await form.getByRole('button', { name: 'Search', exact: true }).click()
  // The box trims what it holds, so the pattern comes wrapped in slashes.
  await expect(searchBox(page)).toHaveValue('/Rust /')
  await expectTotals(
    page,
    testInfo,
    'a piece ending in a space',
    'Regex',
    rustWord,
  )
})
