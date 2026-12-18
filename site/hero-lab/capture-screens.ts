/**
 * Photographs the app's whole window for the page, once per language, from
 * the demo: the real app in that language on the recorded archive, so every
 * word in the pictures is the app's own. Needs the preview server, with the
 * demo built into it.
 *
 *   bun site/hero-lab/capture-screens.ts
 *
 * Writes `hero-lab/screens-in/<slug>/<screen>.png`: 1360×860 at twice the
 * pixels, with a Mac window's traffic lights, the window's own background
 * left transparent. Then run `export-screens.ts` for the WebP files the page
 * loads.
 */
import { chromium, type Page } from '@playwright/test'
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import { RAIL_CSS, TRAFFIC_LIGHTS } from '../../scripts/mac-window.mjs'
import { langs } from '../src/content/copy'
import { preview } from './preview'

const demo = preview('/app/')

/** Each screen (`src/content/screens.ts`), by its address, and what to do there first. */
const screens: {
  name: string
  route: string
  before?: (page: Page) => Promise<void>
}[] = [
  { name: 'browsing-home', route: 'browsing/home' },
  {
    name: 'browsing-search',
    route: 'browsing/history',
    // A pattern: the search box takes /regex/ as well as words.
    before: async (page) => {
      const box = page.locator('main input').first()
      await box.fill('/tokio|smol/')
      await box.press('Enter')
    },
  },
  { name: 'browsing-history', route: 'browsing/history' },
  { name: 'browsing-insights', route: 'browsing/insights' },
  {
    name: 'agent-chats',
    route: 'agent/chats',
    // The newest conversation, open beside the list.
    before: (page) => page.locator('[data-chat-id]').first().click(),
  },
  { name: 'agent-insights', route: 'agent/insights' },
]

const out = join(import.meta.dir, 'screens-in')
/**
 * The recording's own time zone. A visitor anywhere else sees each time
 * with its zone (`2:16 PM GMT+8`); the pictures show them as at home.
 */
const { zone } = (await (
  await fetch(`${demo}recording/index.json`)
).json()) as { zone: string }

const browser = await chromium.launch({ channel: 'chrome', headless: true })
try {
  for (const { lang, slug } of langs) {
    await mkdir(join(out, slug), { recursive: true })
    for (const { name, route, before } of screens) {
      // A fresh page each time, so each screen opens as a visitor finds it.
      const page = await browser.newPage({
        viewport: { width: 1360, height: 860 },
        deviceScaleFactor: 2,
        timezoneId: zone,
      })
      await page.goto(`${demo}?lang=${lang}#/${route}`)
      await page.locator('main').first().waitFor()
      await page.addStyleTag({
        content: `html, body { background: transparent !important } ${RAIL_CSS}`,
      })
      await page.evaluate(
        (lights) => document.body.insertAdjacentHTML('beforeend', lights),
        TRAFFIC_LIGHTS,
      )
      await page.waitForLoadState('networkidle')
      await before?.(page)
      // Off the window, so whatever was clicked last isn't shown hovered.
      await page.mouse.move(1359, 859)
      // Data arriving, charts growing as they open.
      await page.waitForLoadState('networkidle')
      await page.waitForTimeout(3000)
      await page.screenshot({
        path: join(out, slug, `${name}.png`),
        omitBackground: true,
      })
      console.log(`screens-in/${slug}/${name}.png`)
      await page.close()
    }
  }
} finally {
  await browser.close()
}
