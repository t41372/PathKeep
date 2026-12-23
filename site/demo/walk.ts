/**
 * What a visitor does in the demo, in the order the recording does it: every
 * screen, its tabs, filters and ranges, scrolling to the end of each list,
 * a few searches, and the previews a change starts from (a new backup
 * interval, what would be deleted), closed before anything is applied.
 * Read-only: nothing here changes the archive, because the demo saves
 * nothing.
 *
 * `record.ts` walks it against the real backend to make the recording; the
 * demo's check walks it against the recording, where every command must
 * find its exact answer. Labels are the English catalog's.
 */
import type { Locator, Page } from '@playwright/test'
import { noSuchConversation } from './shards.ts'

export interface WalkOptions {
  /** The app's address, up to the `#`. */
  base: string
  /**
   * Every saved conversation and subagent, by id: the walk opens each, so
   * whichever a visitor picks is in the recording.
   */
  conversations?: readonly string[]
  /** Called after each step, once the screen has settled. */
  settled?: (name: string) => Promise<void>
  /** A step that could not be done; the walk goes on. */
  missed?: (name: string, error: unknown) => void
}

/** Every screen, by address. */
export const routes = [
  'browsing/home',
  'browsing/history',
  'browsing/insights',
  'browsing/backup',
  'agent/insights',
  'agent/chats',
  'agent/projects',
  'agent/backup',
  'ask',
  'tasks',
  ...[
    'general',
    'security',
    'ai',
    'background',
    'storage',
    'kinds',
    'browsing',
    'agent',
    'about',
  ].map((s) => `settings/${s}`),
]

/**
 * Opens every screen by its address, nothing clicked: what the walk can do
 * in any language, since its clicks go by the English labels.
 */
export async function tour(page: Page, { base, settled }: WalkOptions) {
  for (const route of routes) {
    await page.goto(`${base}#/${route}`)
    await page.waitForLoadState('networkidle')
    await page.waitForTimeout(400)
    await settled?.(route.replace('/', '-'))
  }
}

/**
 * Whether the backup schedule (Settings, Schedule and background work) is
 * set up by hand, as on Linux: PathKeep installs none there, so there is
 * none to turn off.
 */
export async function setUpByHand(page: Page) {
  await page.getByRole('radio', { name: 'Daily' }).waitFor()
  return (await page.getByRole('radio', { name: 'Off' }).count()) === 0
}

/** The Agent tools the synthetic conversations come from, by name and id. */
const agentTools = ['Claude Code', 'Codex', 'Pi', 'DeepSeek Harness']
const agentToolIds = ['claude-code', 'codex', 'pi', 'deepseek']

/** Words a visitor might search the conversations for. */
export const agentSearches = ['restore', 'tidepool']

/** Searches a visitor might type; each is recorded with its results. */
export const searches = [
  'tokio',
  'camera',
  'strava',
  'JLPT',
  'sqlite',
  '台北',
  'github issues',
  '/tokio|smol/',
]

export async function walk(
  page: Page,
  { base, conversations = [], settled, missed }: WalkOptions,
) {
  const settle = async (name: string) => {
    await page.waitForLoadState('networkidle')
    await page.waitForTimeout(400)
    await settled?.(name)
  }
  const step = async (name: string, action: () => Promise<void>) => {
    try {
      await action()
      await settle(name)
    } catch (error) {
      missed?.(name, error)
    }
  }
  const go = async (route: string) => {
    await page.goto(`${base}#/${route}`)
  }
  /**
   * Scrolls the screen to its end, a screenful at a time: the largest area
   * in it that scrolls (a list scrolls inside the screen, not the screen).
   */
  const scrollThrough = async (screen: Locator) => {
    for (let i = 0; i < 40; i += 1) {
      // An empty list says so instead of drawing one, sometimes just after
      // it was drawn: then there is nothing to scroll.
      if ((await screen.count()) === 0) return
      const done = await screen
        .evaluate(
          (root) => {
            const areas = [
              root,
              ...root.querySelectorAll<HTMLElement>('*'),
            ].filter(
              (el) =>
                el.scrollHeight > el.clientHeight + 8 &&
                /auto|scroll/.test(getComputedStyle(el).overflowY),
            )
            const area = areas.sort(
              (a, b) => b.clientHeight - a.clientHeight,
            )[0]
            if (!area) return true
            area.scrollBy(0, area.clientHeight * 0.9)
            return area.scrollTop + area.clientHeight >= area.scrollHeight - 2
          },
          undefined,
          { timeout: 3_000 },
        )
        .catch(async () => (await screen.count()) === 0)
      await page.waitForTimeout(300)
      await page.waitForLoadState('networkidle')
      if (done) break
    }
  }
  const main = page.locator('main').first()
  const pick = async (control: string, option: string) => {
    await page
      .getByRole('button', { name: control })
      .or(page.getByRole('combobox', { name: control }))
      .first()
      .click()
    await page
      .getByRole('option', { name: option })
      .or(page.getByRole('menuitemradio', { name: option }))
      .or(page.getByRole('menuitem', { name: option }))
      .first()
      .click()
  }

  // Home
  await step('home', () => go('browsing/home'))
  await step('home-scrolled', () => scrollThrough(main))
  await step('home-previous-year', () =>
    page.getByRole('button', { name: 'Previous year' }).click(),
  )
  await step('home-next-year', () =>
    page.getByRole('button', { name: 'Next year' }).click(),
  )
  // A day in the year (the last one with visits): its page in Insights.
  await step('home-day', async () => {
    await go('browsing/home')
    await page.waitForLoadState('networkidle')
    await page.locator('[data-cell][role="button"]').last().click()
    await page.waitForLoadState('networkidle')
    await scrollThrough(main)
  })

  // Each page in "Things you keep coming back to": its page in Insights.
  await go('browsing/home')
  await page.waitForLoadState('networkidle')
  await scrollThrough(main)
  const pageLinks = main.locator('a[href*="/insights/page/"]')
  await pageLinks
    .first()
    .waitFor()
    .catch((error) => missed?.('home-returns-to', error))
  const returnsTo = await pageLinks.evaluateAll((links) =>
    links.map((link) => link.getAttribute('href')!),
  )
  for (const href of returnsTo)
    await step(`home-returns-to-${returnsTo.indexOf(href)}`, async () => {
      await page.goto(`${base}${href}`)
      await page.waitForLoadState('networkidle')
      await scrollThrough(main)
    })

  // History
  await step('history', () => go('browsing/history'))
  // The first visit listed, whichever it is: the synthetic history moves
  // with the day it is recorded on.
  await step('history-row', () =>
    page
      .getByRole('listbox', { name: 'History timeline' })
      .getByRole('option')
      .first()
      .click(),
  )
  await step('history-row-closed', () => page.keyboard.press('Escape'))
  await step('history-scrolled', () => scrollThrough(main))
  for (const range of [
    'Today',
    'Yesterday',
    'Last 7 days',
    'Last 30 days',
    'All dates',
  ])
    await step(`history-${range}`, () => pick('Date filter', range))
  for (const view of ['Sites', 'Starred', 'Timeline'])
    await step(`history-${view}`, async () => {
      await page
        .getByRole('tab', { name: view })
        .or(page.getByRole('radio', { name: view }))
        .first()
        .click()
      await page.waitForLoadState('networkidle')
      await scrollThrough(main)
    })
  const box = page
    .getByRole('searchbox', { name: 'Search history' })
    .or(page.getByPlaceholder(/Search titles/))
    .first()
  for (const query of searches)
    await step(`search-${query}`, async () => {
      // A search starts on Enter, never while typing.
      await box.fill(query)
      await box.press('Enter')
      await page.waitForTimeout(800)
      await page.waitForLoadState('networkidle')
    })
  await step('search-cleared', () => box.press('Escape'))

  // Insights
  await step('insights', () => go('browsing/insights'))
  await step('insights-scrolled', () => scrollThrough(main))
  for (const range of ['1y', '90d', '30d', '7d', 'All time']) {
    await step(`insights-${range}`, async () => {
      await page
        .getByRole('radio', { name: range })
        .or(page.getByRole('button', { name: range, exact: true }))
        .first()
        .click()
      await page.waitForLoadState('networkidle')
      await scrollThrough(main)
    })
    // The sites the app's lists do not know, opened from the kinds of site.
    await step(`insights-${range}-unclassified`, async () => {
      await page
        .getByRole('button', { name: 'Show the sites that are not classified' })
        .click()
      await page.getByRole('dialog').waitFor()
      await page.waitForLoadState('networkidle')
      await page.keyboard.press('Escape')
      await page.getByRole('dialog').waitFor({ state: 'hidden' })
    })
  }

  // A site from the top sites: its page in Insights.
  await step('insights-site', async () => {
    await go('browsing/insights')
    await page.waitForLoadState('networkidle')
    await page
      .locator('main')
      .getByText('strava.com', { exact: true })
      .first()
      .click()
    await page.waitForLoadState('networkidle')
    await scrollThrough(main)
  })

  // Backup, and the preview each other backup interval starts from
  await step('backup', () => go('browsing/backup'))
  await step('backup-scrolled', () => scrollThrough(main))
  for (const interval of ['Every 6h', 'Daily', 'Off'])
    await step(`schedule-${interval}`, async () => {
      await go('settings/background')
      await page.waitForLoadState('networkidle')
      if (await setUpByHand(page)) return
      await page.getByRole('radio', { name: interval }).click()
      await page.getByRole('dialog').waitFor()
      await page.waitForLoadState('networkidle')
      await page.keyboard.press('Escape')
    })

  // Ask, Background tasks, Settings
  await step('ask', () => go('ask'))
  await step('tasks', async () => {
    await go('tasks')
    await page.waitForLoadState('networkidle')
    await scrollThrough(main)
  })
  for (const section of [
    'general',
    'security',
    'ai',
    'background',
    'storage',
    'about',
  ])
    await step(`settings-${section}`, async () => {
      await go(`settings/${section}`)
      await page.waitForLoadState('networkidle')
      await scrollThrough(main)
    })
  // What keeping less history would delete, and the archive's health check.
  await step('settings-storage-review', async () => {
    await go('settings/storage')
    await page.waitForLoadState('networkidle')
    await page.getByRole('button', { name: 'Review…' }).click()
    await page.getByRole('dialog').waitFor()
    await page.waitForLoadState('networkidle')
    await page.keyboard.press('Escape')
  })
  await step('settings-about-check', async () => {
    await go('settings/about')
    await page.waitForLoadState('networkidle')
    await page.getByRole('button', { name: 'Check', exact: true }).click()
    await page.waitForTimeout(600)
    await page.waitForLoadState('networkidle')
  })

  // Agent conversations, by the space switcher.
  await step('agent-switch', async () => {
    await go('browsing/home')
    await page.waitForLoadState('networkidle')
    await page
      .getByRole('button', { name: /^Switch data type\. Now: / })
      .click()
    await page
      .getByRole('menu', { name: /^Switch data type/ })
      .getByRole('menuitemradio', { name: /Agent conversations/ })
      .click()
  })

  // Insights in each range: as it reads after a click, its conversations in
  // History (the tile's link), and as the page opens in it. The range is a
  // saved choice; the last one is "All time", the one the demo opens in.
  const agentRanges = [
    ['Today', 'today'],
    ['7 days', '7d'],
    ['30 days', '30d'],
    ['90 days', '90d'],
    ['1 year', '1y'],
    ['All time', 'all'],
  ] as const
  await step('agent-insights', () => go('agent/insights'))
  await step('agent-insights-scrolled', () => scrollThrough(main))
  for (const [label, range] of agentRanges)
    await step(`agent-insights-${range}`, async () => {
      await page
        .getByRole('radiogroup', { name: 'Time range' })
        .getByRole('radio', { name: label })
        .click()
      await page.waitForLoadState('networkidle')
      await scrollThrough(main)
      await go(range === 'all' ? 'agent/chats' : `agent/chats?range=${range}`)
      await page.waitForLoadState('networkidle')
      await go('agent/insights')
      await page.waitForLoadState('networkidle')
      await scrollThrough(main)
    })
  // Each tool alone (the filter is not kept: each opening starts without).
  for (const tool of agentTools)
    await step(`agent-insights-${tool}`, async () => {
      await go('agent/chats')
      await page.waitForLoadState('networkidle')
      await go('agent/insights')
      await page.waitForLoadState('networkidle')
      await page
        .getByRole('button', {
          name: /^(Filter tools and projects|Filter \(\d+ conditions?\))$/,
        })
        .click()
      await page
        .getByRole('dialog')
        .getByRole('group', { name: 'Tools', exact: true })
        .getByRole('button', { name: tool, exact: true })
        .click()
      await page.keyboard.press('Escape')
      await page.waitForLoadState('networkidle')
      await scrollThrough(main)
    })
  // The year before and back, where the archive goes back that far.
  await step('agent-insights-years', async () => {
    await go('agent/chats')
    await go('agent/insights')
    await page.waitForLoadState('networkidle')
    const previous = page.getByRole('button', { name: 'Previous year' })
    if ((await previous.count()) === 0 || (await previous.isDisabled())) return
    await previous.click()
    await page.waitForLoadState('networkidle')
    await page.getByRole('button', { name: 'Next year' }).click()
    await page.waitForLoadState('networkidle')
  })
  // Every day of the calendar with conversations: that day in History.
  await step('agent-insights-days', async () => {
    await go('agent/chats')
    await page.waitForLoadState('networkidle')
    await go('agent/insights')
    await page.waitForLoadState('networkidle')
    // Each cell carries its day; a day with nothing is named so.
    const cells = page
      .getByRole('group', { name: /^Agent work per day in \d{4}$/ })
      .locator('[data-cell][role="button"]')
    await cells.first().waitFor()
    const days = await cells.evaluateAll((cells) =>
      cells
        .filter((cell) => !cell.getAttribute('aria-label')?.endsWith('· none'))
        .map((cell) => cell.getAttribute('data-cell') ?? ''),
    )
    if (days.length === 0) throw new Error('The calendar named no day.')
    for (const day of days) {
      await go(`agent/chats?day=${day}`)
      await page.waitForLoadState('networkidle')
    }
  })

  // History: the list to its end, and each choice of the filter alone.
  const list = page.getByRole('group', {
    name: 'Conversation list; use the up and down arrow keys to switch',
  })
  const reader = page.getByRole('region', { name: 'Conversation', exact: true })
  await step('agent-chats', () => go('agent/chats'))
  await step('agent-chats-scrolled', () => scrollThrough(list))
  for (const filter of [
    ...agentToolIds.map((tool) => `h=${tool}`),
    ...agentRanges.slice(0, -1).map(([, range]) => `range=${range}`),
    ...[
      'starred',
      'onlyInPathKeep',
      'hasPr',
      'hasSubagents',
      'hasEdits',
      'noUsage',
      'noFolder',
      'partlyRead',
      'archived',
      'trash',
    ].map((flag) => `flags=${flag}`),
    ...['started', 'agentTime', 'tokens', 'turns'].map((s) => `sort=${s}`),
    ...['project', 'none'].map((group) => `group=${group}`),
  ])
    await step(`agent-chats-${filter}`, async () => {
      await go(`agent/chats?${filter}`)
      await page.waitForLoadState('networkidle')
      await scrollThrough(list)
    })

  // Searching every conversation for a word, and each place it was found,
  // opened in the reader there.
  for (const word of agentSearches)
    await step(`agent-search-${word}`, async () => {
      const open = async () => {
        await go('agent/chats')
        await page.waitForLoadState('networkidle')
        const box = page.getByRole('searchbox', {
          name: 'Search conversations',
        })
        await box.fill(word)
        await box.press('Enter')
        await page.waitForTimeout(800)
        await page.waitForLoadState('networkidle')
        const results = page.getByRole('feed', { name: 'Search results' })
        await scrollThrough(results)
        return results.locator('[data-result-id] li').getByRole('button')
      }
      const found = await (await open()).count()
      for (let i = 0; i < found; i += 1) {
        await (await open()).nth(i).click()
        // The reader then finds the word through the whole conversation;
        // left before it has counted them all, that find is not recorded.
        await page
          .getByRole('search', { name: 'Find in this conversation' })
          .locator('[aria-live]')
          .filter({ hasText: /^(\S+ \/ [\d,]+|None)$/ })
          .waitFor()
        await page.waitForLoadState('networkidle')
        await page.keyboard.press('Escape')
      }
    })

  // Every conversation and subagent beside the list, read to its end, with
  // its facts; and an address that names none.
  for (const id of conversations)
    await step(`chat-${id}`, async () => {
      await go(`agent/chats?chat=${encodeURIComponent(id)}`)
      await page.waitForLoadState('networkidle')
      await scrollThrough(reader)
      await reader.getByRole('button', { name: 'Info', exact: true }).click()
      await page
        .getByRole('complementary', { name: 'About this conversation' })
        .waitFor()
      await page.waitForLoadState('networkidle')
    })
  // One conversation with subagents, as its own page, one of them in the
  // side sheet.
  await step('chat-subagent', async () => {
    await go('agent/chats?flags=hasSubagents')
    await page.waitForLoadState('networkidle')
    const first = await list
      .locator('[data-chat-id]')
      .first()
      .getAttribute('data-chat-id')
    await go(`agent/chat/${encodeURIComponent(first ?? '')}`)
    await page.waitForLoadState('networkidle')
    await reader
      .getByRole('button', { name: /^Sent \d+ subagents?/ })
      .first()
      .click()
    await reader.locator('button:has([data-part^="title:"])').first().click()
    await page.getByRole('dialog').waitFor()
    await page.waitForLoadState('networkidle')
    await page.keyboard.press('Escape')
  })
  await step('chat-none', () => go(`agent/chat/${noSuchConversation}`))

  // Projects: each view and status, each tool alone, what may belong
  // together, and every project's page, Insights and History.
  await step('agent-projects', () => go('agent/projects'))
  await step('agent-projects-scrolled', () => scrollThrough(main))
  for (const [group, choice] of [
    ['View', 'List'],
    ['View', 'Folders'],
    ['View', 'Default'],
    ['Project status', 'Active in 30 days'],
    ['Project status', 'Folders gone'],
    ['Project status', 'All'],
  ])
    await step(`agent-projects-${choice}`, async () => {
      await page
        .getByRole('radiogroup', { name: group })
        .getByRole('radio', { name: choice })
        .click()
      await page.waitForLoadState('networkidle')
      await scrollThrough(main)
    })
  for (const tool of agentTools)
    await step(`agent-projects-${tool}`, async () => {
      await go('agent/chats')
      await go('agent/projects')
      await page.waitForLoadState('networkidle')
      await page
        .getByRole('button', { name: /^Projects that used these tools/ })
        .click()
      await page
        .getByRole('menuitemcheckbox', { name: tool })
        .or(page.getByRole('menuitemradio', { name: tool }))
        .or(page.getByRole('menuitem', { name: tool }))
        .first()
        .click()
      await page.keyboard.press('Escape')
      await page.waitForLoadState('networkidle')
    })
  await step('agent-projects-review', () => go('agent/projects?review=1'))
  await go('agent/chats')
  await go('agent/projects')
  await page.waitForLoadState('networkidle')
  await page
    .getByRole('radiogroup', { name: 'View' })
    .getByRole('radio', { name: 'List' })
    .click()
    .catch((error) => missed?.('agent-projects-list', error))
  await page.waitForLoadState('networkidle')
  await scrollThrough(main)
  const projects = [
    ...new Set(
      await main
        .locator('a[href*="/agent/projects/"]')
        .evaluateAll((links) =>
          links.map((link) => link.getAttribute('href')!.split('/').pop()!),
        ),
    ),
  ]
  if (projects.length === 0)
    missed?.('agent-projects-each', new Error('No project was listed.'))
  for (const id of projects)
    await step(`agent-project-${id}`, async () => {
      for (const route of [
        `agent/projects/${id}`,
        `agent/insights?project=${id}`,
        `agent/chats?project=${id}`,
      ]) {
        await go(route)
        await page.waitForLoadState('networkidle')
        await scrollThrough(main)
      }
    })

  // Backup: the page, what each tool's folder keeps, and the backups.
  await step('agent-backup', () => go('agent/backup'))
  await step('agent-backup-scrolled', () => scrollThrough(main))
  for (const tool of agentTools)
    await step(`agent-backup-${tool}`, async () => {
      await go('agent/backup')
      await page.waitForLoadState('networkidle')
      // The row opens in place.
      await page
        .getByRole('button', { name: `${tool}: see what is kept` })
        .click()
      await page.waitForLoadState('networkidle')
      await scrollThrough(main)
    })
  await step('agent-backup-runs', async () => {
    await go('agent/backup')
    await page.waitForLoadState('networkidle')
    await page.getByRole('button', { name: /^Recent backups/ }).click()
    await page.waitForLoadState('networkidle')
    await scrollThrough(main)
  })
  await step('agent-backup-last', async () => {
    await go('agent/backup')
    await page.waitForLoadState('networkidle')
    await page.getByRole('button', { name: /^Last backup: / }).click()
    await page.waitForLoadState('networkidle')
    await page.keyboard.press('Escape')
  })

  // Settings: the data types, and each one's own page.
  for (const section of ['kinds', 'browsing', 'agent'])
    await step(`settings-${section}`, async () => {
      await go(`settings/${section}`)
      await page.waitForLoadState('networkidle')
      await scrollThrough(main)
    })

  // The command palette
  await step('palette', async () => {
    await go('browsing/home')
    await page.waitForLoadState('networkidle')
    await page.keyboard.press('Meta+K')
    await page.keyboard.type('git', { delay: 60 })
    // Typing filters the commands; this row asks the archive.
    await page
      .getByRole('dialog', { name: 'Search and commands' })
      .getByRole('option', { name: 'Search for “git”' })
      .click()
    await page.waitForTimeout(800)
  })
  await page.keyboard.press('Escape')
}
