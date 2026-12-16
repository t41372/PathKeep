/** Read both reports and each browsing drill-in. Check the selected dates and their data. */
import assert from 'node:assert/strict'
import { check, go } from '../screens.mjs'

export default async function run({ page, clock, facts, prepared, bridge }) {
  const main = page.getByRole('main')
  const counts = facts.drills
  const number = (n) => n.toLocaleString('en-US')
  const compact = new Intl.NumberFormat('en-US', {
    notation: 'compact',
    maximumFractionDigits: 1,
  })
  const tile = (label, value) =>
    check(
      main
        .getByRole('group', { name: label, exact: true })
        .getByText(String(value), { exact: true })
        .first(),
    ).toBeVisible()
  const today = new Date().toISOString().slice(0, 10)
  const start = new Date(Date.parse(today) - 364 * 86400_000)
    .toISOString()
    .slice(0, 10)
  const inYear = (days) =>
    Object.entries(days).reduce(
      (sum, [day, n]) => sum + (day >= start && day <= today ? n : 0),
      0,
    )
  async function screen(name, path, verify) {
    await clock.arm('hashchange')
    await go(page, path)
    await clock.finish(name, verify)
  }
  async function pastYear(name, command, verify) {
    const errorsBefore = bridge.httpErrors.length
    const button = main.getByText('1y', { exact: true })
    await clock.arm('click')
    await button.click()
    await check(button).toHaveAttribute('data-state', 'on')
    await clock.finish(name + ' past year', async () => {
      // A cached range can be ready without a POST. Let React publish its new scope,
      // and wait for a read only when the page actually sent one.
      await page.evaluate(
        () =>
          new Promise((ok) =>
            requestAnimationFrame(() => requestAnimationFrame(ok)),
          ),
      )
      await check.poll(() => bridge.commands[command]?.pending ?? 0).toBe(0)
      assert.deepEqual(
        bridge.httpErrors
          .slice(errorsBefore)
          .filter((e) => e.command === command),
        [],
      )
      await verify()
    })
  }
  const base = 'browsing/insights'
  await screen('browsing overview', base, () =>
    tile('Page visits', compact.format(facts.browsing.visits)),
  )
  // This is a scored, cross-day revisit offered by Insights. The seed puts the
  // page ID at the end of the title, with four visits for the first pages and five after.
  const refound = main
    .locator('a[href*="/insights/page/"][href*="scores="]')
    .first()
  const refoundPath = new URL(
    await refound.getAttribute('href'),
    page.url(),
  ).hash.slice(2)
  const refoundTitle = await refound
    .locator('span.truncate')
    .first()
    .innerText()
  const pageId = Number(refoundTitle.match(/ · (\d+)$/)?.[1])
  assert.ok(
    Number.isInteger(pageId) && pageId >= 1 && pageId <= facts.browsing.pages,
  )
  const refoundVisits =
    pageId <= 5 * facts.browsing.pages - facts.browsing.visits ? 4 : 5
  await pastYear('browsing', 'get_intelligence_primary_overview', () =>
    tile('Page visits', compact.format(inYear(facts.calendar))),
  )
  await screen('day', base + '/day/2026-12-04', () =>
    tile('Page visits', number(facts.calendar['2026-12-04'])),
  )
  await clock.arm('click')
  await main.getByRole('link', { name: 'Previous day' }).click()
  await clock.finish('previous day', () =>
    tile('Page visits', number(facts.calendar['2026-12-03'])),
  )
  await screen('site', base + '/site/site42.example', () =>
    tile('Page visits', number(counts.site)),
  )
  await pastYear('site', 'get_domain_deep_dive', () =>
    tile('Page visits', number(inYear(counts.siteDays))),
  )
  const search = () => tile('Times searched', number(counts.search))
  await screen('search detail', base + '/search/everyday%20fixture', search)
  await pastYear('search detail', 'get_query_family_detail', search)
  const detail = async () => {
    await check(
      main.getByRole('heading', { name: refoundTitle, exact: true }),
    ).toBeVisible()
    await tile('Visits', number(refoundVisits))
  }
  await screen('page', refoundPath, detail)
  await pastYear('page', 'get_refind_page_detail', detail)
  const conversations = (n) =>
    n
      ? check(
          main
            .getByRole('link', { name: /conversations?: open .* in History/i })
            .getByText(number(n), { exact: true }),
        ).toBeVisible()
      : check(
          main.getByText('No conversation had a turn in the past year.', {
            exact: true,
          }),
        ).toBeVisible()
  await screen('Agent overview', 'agent/insights', () =>
    conversations(prepared.agent.roots),
  )
  await clock.arm('click')
  await main.getByText('1 year', { exact: true }).click()
  await clock.finish('Agent past year', async () => {
    await check(main.getByRole('heading', { name: /Past year/ })).toBeVisible()
    await conversations(inYear(prepared.agent.activityDays))
  })
  await main
    .locator('[aria-label="Time range"]')
    .getByText('All time', { exact: true })
    .click()
  await check(main.getByRole('heading', { name: /All time/ })).toBeVisible()
  const reads = new Set([
    'get_intelligence_primary_overview',
    'get_intelligence_secondary_overview',
    'get_domain_deep_dive',
    'get_query_family_detail',
    'get_refind_page_detail',
    'get_agent_insights',
  ])
  assert.deepEqual(
    bridge.httpErrors.filter((error) => reads.has(error.command)),
    [],
  )
}
