/** Return from History to Home, then read the preceding year's heatmap. */
import { check, firstHome, go, homeLoaded } from '../screens.mjs'
export default async function run({ page, clock, facts }) {
  await go(page, 'browsing/history')
  await check(
    page
      .getByRole('listbox', { name: 'History timeline' })
      .getByRole('option')
      .first(),
  ).toBeVisible()
  await clock.arm('click', [firstHome])
  await page.getByRole('link', { name: 'Home', exact: true }).click()
  await clock.finish(
    'Home fully loaded',
    () => homeLoaded(page),
    'Home first content',
  )
  const previous = page.getByRole('button', { name: 'Previous year' })
  await clock.arm('click')
  await previous.click()
  const year = new Date().getUTCFullYear() - 1
  const visits = Object.entries(facts.calendar).reduce(
    (sum, [day, n]) => sum + (day.startsWith(year + '-') ? n : 0),
    0,
  )
  await clock.finish('previous year loaded', () =>
    check(
      page.getByText(visits.toLocaleString('en-US') + ' visits in ' + year),
    ).toBeVisible(),
  )
}
