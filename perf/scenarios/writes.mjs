/**
 * Writes the person makes and waits on: star the newest page from History's
 * detail panel, then rename the first Agent conversation from the reader.
 * Both screens turn at once and save after, so each write has two
 * milestones: shown (the page clock) and saved (from the click to the
 * command's answer, timed here). Samples alternate starring and unstarring.
 */
import { check, go } from '../screens.mjs'

export default async function run({ page, clock, prepared, milestones }) {
  const timed = async (name, command, act) => {
    const answered = page.waitForResponse(
      (response) =>
        response.url().endsWith('/commands/' + command) && response.ok(),
    )
    const start = performance.now()
    await act()
    await answered
    milestones[name] = performance.now() - start
  }

  // History is open; the newest page's details.
  await page
    .getByRole('listbox', { name: 'History timeline' })
    .getByRole('option')
    .first()
    .click()
  const detail = page.getByRole('complementary', { name: 'Page details' })
  const add = detail.getByRole('button', { name: 'Star this page' })
  const remove = detail.getByRole('button', { name: 'Remove star' })
  await check(add.or(remove)).toBeVisible()
  const starring = await add.isVisible()
  await clock.arm('click')
  await timed('star saved', starring ? 'set_star' : 'unset_star', () =>
    (starring ? add : remove).click(),
  )
  await clock.finish('star shown', () =>
    check(starring ? remove : add).toBeVisible(),
  )

  // The first Agent conversation, renamed.
  const title = 'Renamed for timing ' + crypto.randomUUID().slice(0, 8)
  await go(page, 'agent/chats?chat=' + encodeURIComponent(prepared.agent.first))
  const reader = page.getByRole('region', { name: 'Conversation', exact: true })
  const heading = reader.locator('header').getByRole('heading').first()
  await check(heading).toBeVisible()
  await reader.getByRole('button', { name: 'More', exact: true }).click()
  await page
    .getByRole('menu')
    .getByRole('menuitem', { name: 'Rename…' })
    .click()
  const dialog = page.getByRole('dialog', { name: 'Rename' })
  await dialog.getByRole('textbox', { name: 'Name' }).fill(title)
  await clock.arm('click')
  await timed('rename saved', 'edit_agent_conversation', () =>
    dialog.getByRole('button', { name: 'Save' }).click(),
  )
  await clock.finish('rename shown', () => check(heading).toHaveText(title))
}
