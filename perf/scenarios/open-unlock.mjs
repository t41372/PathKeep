/** A fresh desktop, its first page, and the archive password when needed. */
import { devServerUrl, password } from '../runtime.mjs'
import { firstHome, homeLoaded } from '../screens.mjs'

export default async function run({ page, mode, clock, app, milestones }) {
  milestones['process to bridge'] = app.ready - app.start
  const load = performance.now()
  await page.goto(devServerUrl)
  if (mode === 'encrypted') {
    const input = page.getByPlaceholder('Password', { exact: true })
    await input.waitFor()
    await page.waitForFunction(() => window.perfClock.frames[0]?.at != null)
    milestones['page load to unlock screen'] = await page.evaluate(
      () => window.perfClock.frames[0].at,
    )
    await page
      .getByRole('checkbox', { name: 'Remember in the system keychain' })
      .uncheck()
    await input.fill(password)
    await clock.arm('keydown', [firstHome])
    await input.press('Enter')
  }
  await clock.finish(
    'Home fully loaded',
    () => homeLoaded(page),
    'Home first content',
  )
  if (mode === 'unencrypted') {
    for (const key of ['Home first content', 'Home fully loaded'])
      milestones[key] += load - app.start
  }
}
