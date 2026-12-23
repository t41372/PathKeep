/**
 * What a person sees of the words rules and the tools in Records search
 * (`agent-history.md` §3.4). The rules themselves are proven in
 * `agent-history/tests/`; this is about the screen, on the conversations
 * the projects before saved.
 *
 * Proves:
 * - under the search box every tool with conversations is a button, Cowork
 *   apart from Claude Code; choosing one shows only its conversations, two
 *   show both, and the list without a search keeps the choice;
 * - the list's own filter splits them the same way, and a link from
 *   Insights, which counts Cowork as Claude Code, asks for both;
 * - a Chinese word is found as a word: its card shows it lit, and opening
 *   it goes to that place, although the same message starts with its
 *   first character three times;
 * - of four matches, the preview has the exact one, and opening it lights
 *   that word, not the longer one before it in the same message;
 * - a misspelled word says which spelling was searched instead; opening a
 *   result lights that word, also after a reload;
 * - `rm -rf` says that `rf` was left out and offers to look for `-rf`;
 * - most relevant puts the exact word before a newer conversation with
 *   only a longer one, and a regular expression keeps last activity;
 * - the tips open next to the box and picking one searches it.
 */
import { expect, test, type Page } from '@playwright/test'
import {
  agentChat,
  chip,
  filterButton,
  hashParam,
  openHistory,
  pickFilter,
  savedChat,
  wireList,
} from './support/agent-chats'
import {
  conversationsName,
  conversationsTile,
  openInsights,
  pickTool,
} from './support/agent-insights'
import { findHighlights, wireSearch } from './support/agent-search'
import { backend, fixture } from './support/fixture'
import { searchFor } from './support/search-box'

const scene = () => fixture().agents.scenes
const box = (page: Page) =>
  page.getByRole('searchbox', { name: 'Search conversations' })
const cards = (page: Page) =>
  page.getByRole('feed', { name: 'Search results' }).locator('[data-result-id]')
const card = (page: Page, id: string) =>
  page
    .getByRole('feed', { name: 'Search results' })
    .locator(`[data-result-id="${id}"]`)
const tools = (page: Page) => page.getByRole('group', { name: 'Tools' })
const done = (page: Page) =>
  expect(page.locator('[data-search-status]')).toContainText('in all', {
    timeout: 60_000,
  })
const ids = (rows: readonly { id: string }[]) =>
  rows.map((row) => row.id).sort()

async function request(query: string, more: Record<string, unknown> = {}) {
  const { shown } = await backend<{ shown: string }>(
    'get_insights_time_zone',
    {},
  )
  return {
    query,
    roles: ['user', 'agent', 'thinking'],
    filters: { harnesses: [], flags: [], range: 'all', timeZone: shown },
    ...more,
  }
}

test('one tool at a time, Cowork apart from Claude Code', async ({
  page,
}, testInfo) => {
  const code = await savedChat(agentChat('claude-fabric-swatches'))
  const cowork = await savedChat(agentChat('cowork-two-folders'))

  await openHistory(page)
  await searchFor(box(page), 'swatches')
  await done(page)
  // Only tools that have saved conversations: DeepSeek Harness has none here.
  await expect(tools(page).getByRole('button')).toHaveText([
    'All',
    'Claude Code',
    'Cowork',
    'Codex',
    'Pi',
  ])
  await expect(
    tools(page).getByRole('button', { name: 'All' }),
  ).toHaveAttribute('aria-pressed', 'true')
  await expect(card(page, cowork.id)).toBeVisible()

  await tools(page).getByRole('button', { name: 'Cowork' }).click()
  await done(page)
  await expect(cards(page)).toHaveCount(1)
  await expect(card(page, cowork.id)).toContainText('Cowork')
  expect(hashParam(page, 'h')).toBe('cowork')
  await testInfo.attach('only Cowork', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })

  await searchFor(box(page), 'swatch')
  await done(page)
  await expect(card(page, code.id)).toHaveCount(0)
  await tools(page)
    .getByRole('button', { name: 'Claude Code', exact: true })
    .click()
  await done(page)
  await expect(card(page, code.id)).toBeVisible()
  await expect(card(page, cowork.id)).toBeVisible()
  await tools(page).getByRole('button', { name: 'Cowork' }).click()
  await done(page)
  await expect(card(page, cowork.id)).toHaveCount(0)
  await expect(card(page, code.id)).toBeVisible()

  // The choice stays when the search goes: the list shows it as a filter.
  await box(page).press('Escape')
  await expect(chip(page, 'Claude Code')).toBeVisible()
  await expect(filterButton(page)).toHaveAccessibleName('Filter (1 condition)')
})

test('the list splits Cowork from Claude Code, and Insights links ask for both', async ({
  page,
}) => {
  const cowork = await wireList({ harnesses: ['cowork'] })
  const code = await wireList({ harnesses: ['claude-code'] })
  const both = await wireList({ harnesses: ['claude-code', 'cowork'] })
  expect(cowork.length).toBeGreaterThan(1)
  expect(code.length).toBeGreaterThan(1)
  expect(ids([...cowork, ...code])).toEqual(ids(both))
  for (const key of [
    'cowork-repository-folder',
    'cowork-two-folders',
    'cowork-no-folder',
  ])
    expect(ids(cowork)).toContain((await savedChat(agentChat(key))).id)

  await openHistory(page)
  await pickFilter(page, 'Tool', 'Cowork')
  await expect(chip(page, 'Cowork')).toBeVisible()
  const counts = await backend<{ matchingRoots: number }>(
    'get_agent_conversation_counts',
    { request: { harnesses: ['cowork'] } },
  )
  expect(counts.matchingRoots).toBe(cowork.length)

  await openInsights(page)
  await pickTool(page, 'Claude Code')
  await expect(conversationsTile(page)).toHaveAccessibleName(
    conversationsName(both.length),
  )
  await conversationsTile(page).click()
  await expect(page).toHaveURL(/#\/agent\/chats\?/)
  expect(hashParam(page, 'h')).toBe('claude-code,cowork')
})

test('a Chinese word is found and opened as a word', async ({
  page,
}, testInfo) => {
  const chat = await savedChat(agentChat(scene().searchWords.exact))
  await openHistory(page)
  await searchFor(box(page), '說話')
  await done(page)
  const mine = card(page, chat.id)
  await expect(mine).toContainText('1 match')
  await expect(mine.locator('mark')).toHaveText(['說話'])
  await testInfo.attach('說話', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await mine.locator('li').getByRole('button').click()
  await expect
    .poll(async () => (await findHighlights(page)).current)
    .toBe('說話')
  expect((await findHighlights(page)).lit).toEqual(['說話'])
})

test('the preview has the exact word, and opening it lights that one', async ({
  page,
}, testInfo) => {
  const chat = await savedChat(agentChat(scene().searchWords.exact))
  await openHistory(page)
  await searchFor(box(page), 'backup')
  await done(page)
  const mine = card(page, chat.id)
  await expect(mine).toContainText('4 matches')
  const exact = mine
    .locator('li')
    .filter({ has: page.locator('mark', { hasText: /^backup$/ }) })
  await expect(exact).toHaveCount(1)
  // Every match in a preview is lit, not only its first.
  await expect(exact.locator('mark')).toHaveText(['backups', 'backup'])
  await exact.getByRole('button').click()
  await expect
    .poll(async () => (await findHighlights(page)).current)
    .toBe('backup')
  const after = await page.evaluate(() => {
    const [range] = [...CSS.highlights.get('pathkeep-find-current')!] as Range[]
    const text = range.endContainer.textContent ?? ''
    return text.slice(range.endOffset, range.endOffset + 9)
  })
  expect(after).toBe(' is newer')
  await testInfo.attach('the exact word lit', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('a misspelled word says what was searched instead, and opens lit', async ({
  page,
}, testInfo) => {
  const chat = await savedChat(agentChat('cowork-no-folder'))
  await openHistory(page)
  await searchFor(box(page), 'pillowcsae')
  await expect(
    page.getByText(
      'Nothing has exactly this, so a similar spelling was searched: pillowcsae → pillowcase',
    ),
  ).toBeVisible({ timeout: 60_000 })
  await done(page)
  await expect(cards(page)).toHaveCount(1)
  await testInfo.attach('a similar spelling', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await card(page, chat.id).locator('li').first().getByRole('button').click()
  const lit = async () => (await findHighlights(page)).current
  await expect.poll(lit).toBe('pillowcase')
  await page.reload()
  await expect.poll(lit, { timeout: 60_000 }).toBe('pillowcase')

  // In quotes it means exactly that.
  await searchFor(box(page), '"pillowcsae"')
  await expect(
    page.getByText('No conversation mentions “"pillowcsae"”.'),
  ).toBeVisible({ timeout: 60_000 })
})

test('a minus says what it left out, and how to look for the option', async ({
  page,
}, testInfo) => {
  const chat = await savedChat(agentChat(scene().searchWords.exact))
  await openHistory(page)
  await searchFor(box(page), 'rm -rf')
  await expect(page.getByText('Messages with “rf” are left out')).toBeVisible({
    timeout: 60_000,
  })
  await done(page)
  await expect(card(page, chat.id)).toHaveCount(0)
  await testInfo.attach('rm -rf', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await page.getByRole('button', { name: 'Search for “-rf” itself' }).click()
  await expect(box(page)).toHaveValue('rm "-rf"')
  await done(page)
  await expect(card(page, chat.id)).toBeVisible()

  await searchFor(box(page), '-target')
  await expect(page.getByText('Add a word to look for')).toBeVisible({
    timeout: 60_000,
  })
})

test('most relevant first, and a regular expression only by last activity', async ({
  page,
}) => {
  const exact = await savedChat(agentChat(scene().searchWords.exact))
  const longer = await savedChat(agentChat(scene().searchWords.longer))
  const recent = await wireSearch(await request('backup'))
  const relevant = await wireSearch(
    await request('backup', { order: 'relevance' }),
  )
  const before = (order: string[]) =>
    order.indexOf(exact.id) < order.indexOf(longer.id)
  expect(before(recent.order)).toBe(false)
  expect(before(relevant.order)).toBe(true)
  expect([...relevant.order].sort()).toEqual([...recent.order].sort())

  await openHistory(page)
  await searchFor(box(page), 'backup')
  await done(page)
  await expect(cards(page).first()).toHaveAttribute(
    'data-result-id',
    recent.order[0],
  )
  await page
    .getByRole('button', { name: 'Sort results: Last activity' })
    .click()
  await page.getByRole('menuitemradio', { name: /^Most relevant/ }).click()
  await done(page)
  await expect(cards(page).first()).toHaveAttribute(
    'data-result-id',
    relevant.order[0],
  )
  expect(hashParam(page, 'order')).toBe('relevance')

  await searchFor(box(page), '/backups?/')
  await done(page)
  await page
    .getByRole('button', { name: 'Sort results: Last activity' })
    .click()
  await expect(
    page.getByRole('menuitemradio', { name: /^Most relevant/ }),
  ).toBeDisabled()
})

test('the tips next to the box search what they show', async ({ page }) => {
  await openHistory(page)
  await page.getByRole('button', { name: 'Search tips' }).click()
  const tips = page.getByRole('dialog')
  await tips.getByRole('button', { name: /backup OR restore/ }).click()
  await expect(box(page)).toHaveValue('backup OR restore')
  expect(hashParam(page, 'q')).toBe('backup OR restore')
  await done(page)
  await expect(cards(page).first()).toBeVisible()
})
