/** Shared navigation, archive-password entry and Home's visible content contract. */
import { expect } from '@playwright/test'
import { unlockIfLocked } from '../tests/e2e/support/app.ts'
import { devServerUrl, password } from './runtime.mjs'

export const check = expect.configure({ timeout: 180_000 })
export const firstHome = {
  hash: '#/browsing/home',
  selector: 'main a .text-2xl.tabular',
}
export async function open(page, path, mode) {
  await page.goto(devServerUrl + '/#/' + path)
  if (mode === 'encrypted') {
    const input = page.getByPlaceholder('Password', { exact: true })
    await check(input.or(page.getByRole('main')).first()).toBeVisible()
    if (await input.isVisible()) {
      await page
        .getByRole('checkbox', { name: 'Remember in the system keychain' })
        .uncheck()
      await input.fill(password)
      await input.press('Enter')
    }
  }
  await unlockIfLocked(page)
}

export async function go(page, path) {
  await page.evaluate((path) => {
    const clock = window.perfClock
    if (clock.trigger === 'hashchange') {
      clock.trigger = null
      clock.start = clock.last = performance.now()
    }
    location.hash = '/' + path
  }, path)
}

export async function homeLoaded(page) {
  const main = page.getByRole('main')
  await check(main.getByText('1,000,000', { exact: true })).toBeVisible()
  await check(main.getByRole('button', { name: 'Previous year' })).toBeEnabled()
  await check(
    main.getByText('Google Chrome', { exact: true }).first(),
  ).toBeVisible()
  await check(main.locator('[data-slot=skeleton]')).toHaveCount(0)
}
