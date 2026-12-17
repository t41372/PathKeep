/**
 * The running app as a whole: its lock screen, and stopping it, the way a
 * crash would or by letting it quit. The E2E launcher
 * (`scripts/pathkeep-dev-desktop-bridge.mjs`, `PATHKEEP_E2E_RESTART_FILE`)
 * starts it again on the same ports and data.
 */
import { rmSync, writeFileSync } from 'node:fs'
import { expect, type Page } from '@playwright/test'
import { resolveDesktopBridgeEnv } from '../../../scripts/pathkeep-dev-desktop-bridge.mjs'

/** The passcode lock.spec sets for App Lock. */
const PASSCODE = '4826'

/**
 * Unlocks App Lock if the app shows it, once the app has finished starting:
 * right after a launch it shows neither the lock screen nor its frame yet.
 *
 * The frame is found as the `<main>` element, not the `main` landmark: an
 * address that opens a sheet on arrival (`?review=1`) hides everything
 * outside the sheet from the accessibility tree, so the landmark is never
 * there to find when the screen's code has already been read ahead.
 */
export async function unlockIfLocked(page: Page) {
  const lock = page.getByRole('heading', { name: 'PathKeep is locked' })
  await expect(lock.or(page.locator('main')).first()).toBeVisible({
    timeout: 60_000,
  })
  if (await lock.isVisible()) {
    await page.getByPlaceholder('Passcode').fill(PASSCODE)
    await page.getByPlaceholder('Passcode').press('Enter')
    await expect(lock).toBeHidden()
  }
}

/** The process id of the app answering the bridge, or `null` if none does. */
export async function runningPid(): Promise<number | null> {
  const { devIpcUrl } = resolveDesktopBridgeEnv(process.env)
  try {
    const health = (await (await fetch(`${devIpcUrl}/health`)).json()) as {
      pid?: number
    }
    return health.pid ?? null
  } catch {
    return null
  }
}

/**
 * Tells the launcher to start the app again the next time it exits, however
 * it exits. Without this an exit ends the whole run. `env` adds variables to
 * that start only; the start after it has the run's own environment again.
 */
export function restartAppWhenItExits(env: Record<string, string> = {}) {
  const restartFile = process.env.PATHKEEP_E2E_RESTART_FILE
  if (!restartFile)
    throw new Error(
      'PATHKEEP_E2E_RESTART_FILE is not set; run via the E2E config.',
    )
  writeFileSync(restartFile, JSON.stringify({ env }))
}

/**
 * Takes back `restartAppWhenItExits` once the app has stayed up, so a later
 * unexpected exit ends the run as it should.
 */
export function cancelAppRestart() {
  const restartFile = process.env.PATHKEEP_E2E_RESTART_FILE
  if (restartFile) rmSync(restartFile, { force: true })
}

/** Waits until an app other than process `pid` answers the bridge. */
export async function waitForAppRestart(pid: number) {
  await expect
    .poll(
      async () => {
        const now = await runningPid()
        return now !== null && now !== pid
      },
      { timeout: 180_000, intervals: [1_000] },
    )
    .toBe(true)
}

/**
 * Kills the app (SIGKILL: nothing gets to finish or save) and waits for the
 * new one to answer. A page loaded before still shows the old app until it
 * is reloaded. `env` adds variables to the new app only.
 */
export async function killAndRestartApp(env: Record<string, string> = {}) {
  const pid = await runningPid()
  if (pid === null) throw new Error('The app is not answering.')
  restartAppWhenItExits(env)
  process.kill(pid, 'SIGKILL')
  await waitForAppRestart(pid)
}
