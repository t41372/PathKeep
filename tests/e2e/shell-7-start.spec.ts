/**
 * How the window gets from opening the archive to its screens, however the
 * reads around it go (`data-spaces.md` §1, `ui-review-guardrails.md`: no
 * frozen spinner), on the archive the agent projects left.
 *
 * Proves:
 * - a window told it went offline while the archive opens (the Wi-Fi
 *   dropped just then, as the system tells it) still opens it, Home shows
 *   what it read, and a search of the whole archive finds its page: every
 *   read and action goes to PathKeep's own backend on this computer, so
 *   nothing waits for the network;
 * - when the backend can't say which kinds of data are on, the window
 *   opens on the kinds on by default and stays there: the frame isn't
 *   taken down and put up again while the list is asked for again;
 * - the space it stands in with then isn't one the person chose: the next
 *   launch opens the space used last, also when the frame's next ask brings
 *   the list back while the window still stands in. Chosen in the switcher,
 *   it is the one the next launch opens.
 *
 * Changes nothing: what these do to the window ends with its page.
 */
import { expect, test, type Page } from '@playwright/test'
import { unlockIfLocked } from './support/app'
import { searchFor } from './support/search-box'

const BOOT = 'Opening your archive…'
const PAGE_TITLE = 'Hacker News · Why I left tokio'

const rail = (page: Page) =>
  page.getByRole('navigation', { name: 'Main navigation' })
const switcher = (page: Page) =>
  page.getByRole('button', { name: /^Switch data type\. Now: / })

test('offline while the archive opens: it opens, and reads still answer', async ({
  page,
}, testInfo) => {
  // Hold the window at its first question, so the offline event comes while
  // the archive is opening.
  let release = () => {}
  const held = new Promise<void>((resolve) => (release = resolve))
  await page.route('**/commands/app_lock_status', async (route) => {
    await held
    await route.continue()
  })
  await page.goto('/')
  await expect(page.getByText(BOOT)).toBeVisible()
  await page.evaluate(() => window.dispatchEvent(new Event('offline')))
  release()
  await unlockIfLocked(page)
  await page.unroute('**/commands/app_lock_status')

  // Home shows what it read.
  const comingBack = page
    .getByRole('heading', { name: 'Things you keep coming back to' })
    .locator('xpath=ancestor::section[1]')
    .getByRole('link')
    .filter({ hasText: /\d+ days? · / })
  await expect(comingBack.first()).toBeVisible({ timeout: 60_000 })

  // A search of the whole archive, still offline.
  await rail(page).getByRole('link', { name: 'History', exact: true }).click()
  await searchFor(
    page.getByRole('searchbox', { name: 'Search history' }),
    'tokio',
  )
  await expect(page.getByText(PAGE_TITLE).first()).toBeVisible({
    timeout: 60_000,
  })
  await testInfo.attach('found while the window is offline', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('a kind list the backend can’t give: the defaults, and the frame stays', async ({
  page,
}, testInfo) => {
  let asked = 0
  await page.route('**/commands/list_data_kinds', (route) => {
    asked += 1
    return route.abort('failed')
  })
  await page.goto('/')
  await unlockIfLocked(page)
  const main = page.locator('main')
  await expect(main).toBeVisible()
  await expect(
    rail(page).getByRole('link', { name: 'History', exact: true }),
  ).toBeVisible()
  await main.evaluate((element) => {
    ;(element as HTMLElement & { firstSeen?: true }).firstSeen = true
  })
  const before = asked
  // Long enough for the frame to have been put up again many times over:
  // each time is one failed read.
  await page.waitForTimeout(3_000)
  expect(
    await main.evaluate(
      (element) => (element as HTMLElement & { firstSeen?: true }).firstSeen,
    ),
    'the same frame as before',
  ).toBe(true)
  expect(
    asked - before,
    'the kind list isn’t asked for over and over',
  ).toBeLessThanOrEqual(2)
  await testInfo.attach('the window on the kinds on by default', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('the space shown while the kind list can’t be read is remembered only once chosen', async ({
  page,
}, testInfo) => {
  // The space used last: Agent conversations.
  await page.goto('/#/agent/insights')
  await unlockIfLocked(page)
  await expect(switcher(page)).toHaveAccessibleName(
    'Switch data type. Now: Agent conversations',
  )
  const spaces = page.getByRole('menu')
  const relaunch = async () => {
    await page.goto('about:blank')
    await page.goto('/#/')
    await unlockIfLocked(page)
  }
  /**
   * A launch whose first ask for the kind list fails: `#/` opens the kinds
   * on by default, and the frame's next ask brings the list back while the
   * window stands in. Ends with the switcher open on that answer.
   */
  const launchWithoutTheList = async () => {
    let failed = false
    await page.route('**/commands/list_data_kinds', (route) => {
      if (failed) return route.continue()
      failed = true
      return route.abort('failed')
    })
    const back = page.waitForResponse(
      (response) =>
        response.url().endsWith('/commands/list_data_kinds') && response.ok(),
    )
    await relaunch()
    await back
    await page.unroute('**/commands/list_data_kinds')
    expect(failed, 'the first ask failed').toBe(true)
    await expect(page).toHaveURL(/#\/browsing\/home$/)
    await switcher(page).click()
    await expect(
      spaces.getByRole('menuitemradio', { name: /Agent conversations/ }),
    ).toBeVisible()
    // Still the space the window stood in with: nobody chose another. The
    // open menu hides the switcher from the accessibility tree; the menu is
    // labelled by it.
    await expect(spaces).toHaveAccessibleName(
      'Switch data type. Now: Browsing history',
    )
    await expect(
      spaces.getByRole('menuitemradio', { name: /Browsing history/ }),
    ).toBeChecked()
    await expect(page).toHaveURL(/#\/browsing\/home$/)
  }

  // Nothing chosen: the next launch opens the space used last.
  await launchWithoutTheList()
  await page.keyboard.press('Escape')
  await relaunch()
  await expect(page).toHaveURL(/#\/agent\/insights$/)
  await expect(switcher(page)).toHaveAccessibleName(
    'Switch data type. Now: Agent conversations',
  )

  // Browsing history chosen in the switcher, though the window is already
  // on its page: the next launch opens it.
  await launchWithoutTheList()
  await testInfo.attach('the list back: the switcher on the stand-in', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await spaces.getByRole('menuitemradio', { name: /Browsing history/ }).click()
  await relaunch()
  await expect(page).toHaveURL(/#\/browsing\/home$/)
  await expect(switcher(page)).toHaveAccessibleName(
    'Switch data type. Now: Browsing history',
  )
})
