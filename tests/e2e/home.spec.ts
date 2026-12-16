/**
 * Home: "Things you keep coming back to" counts days, and the page reads as
 * one in every language.
 *
 * Proves: in English, 繁體中文 and 简体中文, "On this day" says in that
 * language which site each earlier year was mostly about, the one the fixture
 * has the most visits to on that day; a screen reader hears the notices' area
 * named in that language; and every date under the 30-day chart is whole:
 * none runs past the chart's edge, also in the part of the year whose dates
 * are widest. A search counts as something the user came back to only when it was
 * searched on more than one day, and the days it shows are the local days
 * with a search in its family, not how many ways it was worded. The families
 * are made by hand with the backend's rule (`support/search-words.ts`): a
 * search and its rewordings ("… v2", "… v2 eg"), and the fixture's two
 * Chinese searches together, kept apart per browser profile. Every search
 * thread in the archive is checked through the read Home uses, and the search
 * threads on Home itself show the same days.
 */
import { expect, test, type Page } from '@playwright/test'
import {
  archivedProfiles,
  archivedVisits,
  backend,
  fixture,
  localDay,
} from './support/fixture'
import { inLanguage } from './support/language'
import { siteOf } from './support/public-suffix'
import { searchFamilies } from './support/search-words'
import { expectWholeText } from './support/whole-text'

/** What Home says in each language, and the chart's dates on 16 December. */
const LANGUAGES = [
  {
    language: 'en',
    onThisDay: 'On this day',
    mostly: (site: string) => `Mostly browsing ${site}`,
    notices: /^Notifications/,
    trend: 'Last 30 days',
    dates: ['Nov 17', 'Nov 24', 'Dec 1', 'Dec 8', 'Dec 15'],
  },
  {
    language: 'zh-TW',
    onThisDay: '往年今日',
    mostly: (site: string) => `主要在看 ${site}`,
    notices: /^通知/,
    trend: '近 30 天瀏覽',
    dates: ['11月17日', '11月24日', '12月1日', '12月8日', '12月15日'],
  },
  {
    language: 'zh-CN',
    onThisDay: '往年今日',
    mostly: (site: string) => `主要在看 ${site}`,
    notices: /^通知/,
    trend: '近 30 天浏览',
    dates: ['11月17日', '11月24日', '12月1日', '12月8日', '12月15日'],
  },
] as const

const card = (page: Page, title: string) =>
  page
    .getByRole('heading', { name: title, exact: true })
    .locator('xpath=ancestor::section[1]')

/**
 * Each earlier year with visits on today's date, newest first, and the sites
 * visited most that day (more than one when they tie). Search result pages
 * are not sites.
 */
function thisDayInEarlierYears() {
  const today = localDay(Date.now())
  const years = new Map<string, Map<string, number>>()
  for (const visit of archivedVisits()) {
    const day = localDay(visit.at)
    if (day === today || day.slice(4) !== today.slice(4)) continue
    const sites = years.get(day.slice(0, 4)) ?? new Map<string, number>()
    years.set(day.slice(0, 4), sites)
    if (visit.term) continue
    const site = siteOf(visit.url)
    sites.set(site, (sites.get(site) ?? 0) + 1)
  }
  return [...years]
    .sort(([a], [b]) => Number(b) - Number(a))
    .map(([year, sites]) => ({
      year,
      most: [...sites]
        .filter(([, visits]) => visits === Math.max(...sites.values()))
        .map(([site]) => site),
    }))
}

for (const words of LANGUAGES) {
  test(`Home speaks ${words.language}`, async ({ page }, testInfo) => {
    const years = thisDayInEarlierYears()
    expect(years.length, 'earlier years with this date').toBeGreaterThan(0)
    await inLanguage(page, words.language, async () => {
      await page.goto('/#/browsing/home')
      const rows = card(page, words.onThisDay).getByRole('listitem')
      await expect(rows).toHaveCount(years.length, { timeout: 60_000 })
      await testInfo.attach(`On this day in ${words.language}`, {
        body: await card(page, words.onThisDay).screenshot(),
        contentType: 'image/png',
      })
      for (const [index, { year, most }] of years.entries()) {
        const lines = (await rows.nth(index).innerText())
          .split('\n')
          .map((line) => line.trim())
          .filter(Boolean)
        expect(lines[0]).toBe(year)
        expect(most.map(words.mostly)).toContain(lines[1])
      }
      await expect(
        page.getByRole('region', { name: words.notices }),
      ).toBeAttached()
    })
  })

  test(`the 30-day chart's dates are whole in ${words.language}`, async ({
    page,
  }, testInfo) => {
    // The chart ends today by the page's clock. On 16 December its first
    // date has two digits for the month and the day, as wide as they come.
    const december = new Date()
    december.setMonth(11, 16)
    december.setHours(12, 0, 0, 0)
    if (december.getTime() > Date.now())
      december.setFullYear(december.getFullYear() - 1)
    await page.clock.setFixedTime(december)
    await inLanguage(page, words.language, async () => {
      await page.goto('/#/browsing/home')
      const chart = card(page, words.trend)
      await expect(chart.locator('svg text')).toHaveText([...words.dates], {
        timeout: 60_000,
      })
      await testInfo.attach(`30 days in ${words.language}`, {
        body: await chart.screenshot(),
        contentType: 'image/png',
      })
      await expectWholeText(chart.locator('svg'))
    })
  })
}

/** Days per search family (named by its first wording), per profile. */
function searchDays() {
  return new Map(
    archivedProfiles.map((profile) => [
      profile as string,
      new Map(
        searchFamilies(fixture().visitsByProfile[profile]).map((family) => [
          family.anchor,
          family.days,
        ]),
      ),
    ]),
  )
}

interface Thread {
  anchorType: string
  anchorId: string
  anchorLabel: string
  distinctDays: number
}

test('searches come back on several days, counted in days', async ({
  page,
}, testInfo) => {
  const expected = searchDays()
  const today = new Date()
  const end = `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, '0')}-${String(today.getDate()).padStart(2, '0')}`
  const { data } = await backend<{ data: { items: Thread[] } }>(
    'get_reopened_investigations',
    { request: { dateRange: { start: '1900-01-01', end }, limit: 1000 } },
  )
  const searches = data.items.filter(
    (item) => item.anchorType === 'query_family',
  )
  const checked = searches.map((item) => {
    // The family id is `family:<profile>:<n>`.
    const profile = item.anchorId.slice(
      'family:'.length,
      item.anchorId.lastIndexOf(':'),
    )
    return {
      label: item.anchorLabel,
      profile,
      days: item.distinctDays,
      expected: expected.get(profile)?.get(item.anchorLabel)?.size,
    }
  })
  await testInfo.attach('search threads, all time', {
    body: JSON.stringify(checked, null, 2),
    contentType: 'application/json',
  })
  expect(checked.length, 'search threads in the archive').toBeGreaterThan(0)
  for (const thread of checked) {
    expect(thread.days, `${thread.label} (${thread.profile})`).toBe(
      thread.expected,
    )
    expect(thread.days).toBeGreaterThan(1)
  }

  await page.goto('/')
  const rows = page
    .getByRole('heading', { name: 'Things you keep coming back to' })
    .locator('xpath=ancestor::section[1]')
    .getByRole('link')
    .filter({ hasText: /\d+ days? · / })
  await expect(rows.first()).toBeVisible({ timeout: 60_000 })
  for (const row of await rows.all()) {
    const text = (await row.innerText()).replace(/\s+/g, ' ')
    const marker = text.search(/\d+ days? · /)
    const label = text.slice(0, marker).trim()
    const days = Number(text.slice(marker).match(/^(\d+)/)?.[1])
    const options = checked.filter((thread) => thread.label === label)
    if (options.length === 0) continue // a page the user reopened
    expect(
      options.map((thread) => thread.days),
      label,
    ).toContain(days)
  }
})

test('a search, its rewordings and another wording of it are one family', async () => {
  // What the fixture means, whatever the grouping rule: each search and its
  // "v2" rewordings are one thing, and so are 台北天氣 and 台北天氣預報 with
  // theirs; a rule that splits them shows the same search twice on Home.
  const familyOf = async (query: string, profileId: string) => {
    const { data } = await backend<{
      data: { families: { familyId: string }[] }
    }>('get_search_families', { request: { query, profileId } })
    return data.families.map((family) => family.familyId)
  }
  for (const profile of archivedProfiles) {
    const terms = new Set(
      fixture()
        .visitsByProfile[profile].filter((visit) => visit.term)
        .map((visit) => visit.term!),
    )
    const groups = new Map<string, string[]>()
    for (const term of terms) {
      const topic = term
        .replace(/ v2( eg)?$/, '')
        .replace(/^台北天氣預報$/, '台北天氣')
      groups.set(topic, [...(groups.get(topic) ?? []), term])
    }
    for (const [topic, wordings] of groups) {
      if (wordings.length < 2) continue
      const families = new Set<string>()
      for (const wording of wordings)
        for (const id of await familyOf(wording, profile)) families.add(id)
      expect(
        families.size,
        `${topic} (${profile}): ${wordings.join(' / ')}`,
      ).toBe(1)
    }
  }
})
