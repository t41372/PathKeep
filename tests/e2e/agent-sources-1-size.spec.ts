/**
 * The archive's size on the Agent backup page comes after the page
 * (`data-spaces.md` §4, the footer): counting it reads the archive files,
 * so the page is drawn first and the size joins the footer's sentence
 * without moving it.
 *
 * The size's answer (`list_data_kinds` with `includeArchiveBytes`) is held
 * at the bridge until the page has been looked at, so the wait can be
 * seen; the answer itself is the real backend's. Needs the state the specs
 * before leave: Agent conversations on, with saved conversations.
 *
 * Proves:
 * - the overview the page asks for first carries no size;
 * - the page, its sources and its footer are drawn while the size is
 *   still being counted; the footer says so to a screen reader and holds
 *   a placeholder in its sentence;
 * - once the answer comes, the sentence shows the backend's size and the
 *   source's, and the footer line keeps its place and its height.
 */
import { expect, test, type Route } from '@playwright/test'
import { resolveDesktopBridgeEnv } from '../../scripts/pathkeep-dev-desktop-bridge.mjs'
import {
  lastBrowsingRun,
  newestRunRef,
  openBackupPage,
  waitForRunAfter,
} from './support/agent-backup'
import { formatBytes } from './support/agent-tools'
import { unlockIfLocked } from './support/app'
import { countRequests } from './support/count-requests'
import { backend } from './support/fixture'

interface KindRow {
  kind: string
  archiveBytes?: string
}

test('the size in the archive fills in after the page, without moving it', async ({
  page,
}, testInfo) => {
  const overview = await backend<Record<string, unknown>>(
    'get_agent_overview',
    { request: { purpose: 'backup' } },
  )
  expect(overview).not.toHaveProperty('archiveBytes')

  const { devIpcUrl } = resolveDesktopBridgeEnv(process.env)
  const pattern = `${devIpcUrl}/commands/list_data_kinds`
  const held: Route[] = []
  let holding = true
  await page.route(pattern, (route) => {
    const body = route.request().postDataJSON() as {
      request?: { includeArchiveBytes?: boolean }
    } | null
    if (holding && body?.request?.includeArchiveBytes) held.push(route)
    else void route.continue()
  })

  try {
    await openBackupPage(page)
    await expect(
      page.getByRole('region', { name: 'Sources' }).locator('li[data-tool]'),
    ).not.toHaveCount(0)
    await expect.poll(() => held.length).toBeGreaterThan(0)
    const line = page.locator('[data-archive-size]')
    await expect(line).toHaveAttribute('data-archive-size', 'counting')
    await expect(line).toContainText('Agent conversations take about')
    await expect(line).toContainText('Counting the size in the archive…')
    const before = (await line.boundingBox())!
    await testInfo.attach('the page while the size is counted', {
      body: await page.screenshot({ fullPage: true }),
      contentType: 'image/png',
    })

    // Let the held answers through before the route goes: removing a route
    // passes on what it holds by itself, and a route can be let through once.
    holding = false
    for (const route of held) await route.continue()
    await page.unroute(pattern)

    const sizes = await backend<{ kinds: KindRow[] }>('list_data_kinds', {
      request: { includeArchiveBytes: true },
    })
    const archive = Number(
      sizes.kinds.find((row) => row.kind === 'agent-history')?.archiveBytes,
    )
    expect(archive).toBeGreaterThan(0)
    const source = Number(overview.sourceBytes)
    await expect(line).toHaveAttribute('data-archive-size', 'counted')
    await expect(line).toHaveText(
      `Agent conversations take about ${formatBytes(archive)} in the archive (${formatBytes(source)} at the source).`,
    )
    const after = (await line.boundingBox())!
    expect(after.y).toBeCloseTo(before.y, 0)
    expect(after.height).toBeCloseTo(before.height, 0)
    await testInfo.attach('the page with the size', {
      body: await page.screenshot({ fullPage: true }),
      contentType: 'image/png',
    })
  } finally {
    await page.unroute(pattern).catch(() => undefined)
  }
})

/**
 * Settings › Storage counts Agent conversations. Its card once left them
 * out: a folder of 14 GB showed as 1.5 GB, its archive part only the
 * browsing history.
 *
 * Proves:
 * - the card's total is at least what the two kinds' cards under Manage
 *   data types say they take (`list_data_kinds`), browsing's and the Agent
 *   conversations';
 * - the Agent conversations sit in the card's parts: what was saved and
 *   read in the archive part, their search index with the search indexes,
 *   so each part is at least its share of them.
 */
test('Settings › Storage counts the Agent conversations', async ({
  page,
}, testInfo) => {
  interface Storage {
    agentHistoryBytes: number
    agentHistorySearchBytes: number
  }
  const { storage } = await backend<{ storage: Storage }>(
    'load_dashboard_snapshot',
    {},
  )
  const sizes = await backend<{ kinds: KindRow[] }>('list_data_kinds', {
    request: { includeArchiveBytes: true },
  })
  const size = (kind: string) =>
    Number(sizes.kinds.find((row) => row.kind === kind)?.archiveBytes)
  const agent = size('agent-history')
  expect(agent).toBeGreaterThan(0)
  expect(storage.agentHistoryBytes + storage.agentHistorySearchBytes).toBe(
    agent,
  )
  expect(storage.agentHistorySearchBytes).toBeGreaterThan(0)

  await page.goto('/#/settings/storage')
  await unlockIfLocked(page)
  const card = page
    .getByText('Disk usage', { exact: true })
    .locator('xpath=ancestor::div[contains(@class,"rounded-xl")][1]')
  // A size as the card writes it, read back; rounding keeps it within 1%.
  const bytes = (text: string) => {
    const match = /([\d.,]+) (B|KB|MB|GB|TB)/.exec(text)
    expect(match, text).not.toBeNull()
    const power = ['B', 'KB', 'MB', 'GB', 'TB'].indexOf(match![2])
    return Number(match![1].replace(/,/g, '')) * 1024 ** power
  }
  const total = card.locator('span.font-mono')
  await expect(total).toHaveText(/\d/)
  expect(bytes((await total.textContent())!)).toBeGreaterThanOrEqual(
    (size('browsing') + agent) * 0.99,
  )
  const part = async (name: string) =>
    bytes((await card.getByText(new RegExp(`^${name} `)).textContent())!)
  expect(await part('Archive')).toBeGreaterThanOrEqual(
    storage.agentHistoryBytes * 0.99,
  )
  expect(await part('Search indexes')).toBeGreaterThanOrEqual(
    storage.agentHistorySearchBytes * 0.99,
  )
  await testInfo.attach('Settings › Storage', {
    body: await card.screenshot(),
    contentType: 'image/png',
  })
})

/**
 * Settings › Storage follows an Agent backup. The card reads the archive's
 * sizes once and keeps them for five minutes; a browsing backup read them
 * again, an Agent backup did not, so what it saved stayed out of the card.
 *
 * Proves: with the card on screen, an Agent-only backup started from ⌘K
 * (no browsing backup runs) makes the card read the sizes again once it
 * ends.
 */
test('Settings › Storage follows an Agent backup', async ({ page }) => {
  await page.goto('/#/settings/storage')
  await unlockIfLocked(page)
  const card = page
    .getByText('Disk usage', { exact: true })
    .locator('xpath=ancestor::div[contains(@class,"rounded-xl")][1]')
  const total = card.locator('span.font-mono')
  await expect(total).toHaveText(/\d/)

  const reads = countRequests(page, 'load_dashboard_snapshot')
  const browsingBefore = await lastBrowsingRun()
  const previous = await newestRunRef()
  await page.keyboard.press('ControlOrMeta+k')
  const palette = page.getByRole('dialog')
  await palette.getByRole('combobox').fill('back up')
  await palette
    .getByRole('group', { name: 'Actions' })
    .getByRole('option', { name: 'Back up Agent conversations only' })
    .click()
  const run = await waitForRunAfter(previous)
  expect(run.result).toBe('success')
  expect((await lastBrowsingRun())?.id).toBe(browsingBefore?.id)
  await expect.poll(() => reads.length).toBeGreaterThan(0)
})
