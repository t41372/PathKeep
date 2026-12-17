/**
 * Starts one PathKeep version's own desktop app with its dev bridge, for one
 * spec of the cross-version check (run.sh, which sets every CROSS_VERSION_*
 * variable).
 *
 * Responsibilities: a data folder, keychain, browsers and Agent tool home of
 * the run's own under CROSS_VERSION_ROOT, the app started the way the E2E run
 * starts it, the spec named in CROSS_VERSION_SPEC.
 * Not responsible for: what the spec checks, or anything outside the version's
 * checkout and CROSS_VERSION_ROOT / CROSS_VERSION_OUT.
 *
 * It runs in this checkout and, copied to the same place, in a released
 * version's checkout, so it relies only on what v0.4.0 already had:
 * `resolveDesktopBridgeEnv` and `bun run desktop:dev:bridge`.
 */
import { cpSync, mkdirSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { defineConfig } from '@playwright/test'
import { resolveDesktopBridgeEnv } from '../pathkeep-dev-desktop-bridge.mjs'

function required(name: string): string {
  const value = process.env[name]
  if (!value) throw new Error(`${name} is not set; run.sh sets it`)
  return value
}

// The runner loads this file first and its workers inherit the environment,
// so the folders are made once.
if (!process.env.CROSS_VERSION_PREPARED) {
  const root = path.resolve(required('CROSS_VERSION_ROOT'))
  cpSync(required('CROSS_VERSION_BROWSERS'), path.join(root, 'browsers'), {
    recursive: true,
  })
  const dirs = {
    projectRoot: path.join(root, 'project-root'),
    keyring: path.join(root, 'keyring'),
    noSafari: path.join(root, 'no-safari'),
    agentToolsHome: path.join(root, 'agent-tools-home'),
    osSandbox: path.join(root, 'os-sandbox'),
  }
  for (const dir of Object.values(dirs)) mkdirSync(dir, { recursive: true })
  Object.assign(process.env, {
    CROSS_VERSION_PREPARED: '1',
    CHB_PROJECT_ROOT: dirs.projectRoot,
    CHB_CHROME_USER_DATA_DIR: path.join(root, 'browsers', 'chrome-user-data'),
    CHB_FIREFOX_PROFILES_DIR: path.join(
      root,
      'browsers',
      'firefox',
      'Profiles',
    ),
    CHB_SAFARI_ROOT: dirs.noSafari,
    // An empty home for the Agent tools: the app never reads this
    // computer's own Claude Code or Codex folders.
    CHB_AGENT_TOOLS_HOME: dirs.agentToolsHome,
    CHB_TEST_KEYRING_DIR: dirs.keyring,
    PATHKEEP_PLATFORM_TEST_SANDBOX_DIR: dirs.osSandbox,
    PATHKEEP_TEST_BLOCK_NETWORK: '1',
    // Where `e2eCargoTargetDir` puts it; v0.4.0 has no such helper.
    CARGO_TARGET_DIR:
      process.env.CARGO_TARGET_DIR ??
      path.join(
        process.cwd(),
        'var',
        'playwright',
        'desktop-bridge',
        'cargo-target',
      ),
  })
}
// Why these ranges: the repository's playwright.config.ts.
const devServerPort =
  process.env.PATHKEEP_DEV_SERVER_PORT ??
  String(15_420 + Math.trunc(Math.random() * 2_000))
const devIpcPort =
  process.env.PATHKEEP_DEV_IPC_PORT ??
  String(23_118 + Math.trunc(Math.random() * 2_000))
process.env.PATHKEEP_DEV_SERVER_PORT = devServerPort
process.env.PATHKEEP_DEV_IPC_PORT = devIpcPort
// The launcher's supervised start, as the E2E run uses it: the worker, then
// Vite, then one build of the app, which it then runs. Plain `tauri dev`
// gives Vite three minutes, less than a cold build of the worker takes.
const restartFile = path.join(os.tmpdir(), `pathkeep-restart-${devIpcPort}`)
const bridgeEnv = resolveDesktopBridgeEnv({
  ...process.env,
  PATHKEEP_DEV_SERVER_PORT: devServerPort,
  PATHKEEP_DEV_IPC_PORT: devIpcPort,
})

export default defineConfig({
  testDir: '.',
  testMatch: required('CROSS_VERSION_SPEC'),
  outputDir: path.join(
    path.resolve(required('CROSS_VERSION_OUT')),
    'test-results',
  ),
  timeout: 1_800_000,
  fullyParallel: false,
  workers: 1,
  retries: 0,
  reporter: [['list']],
  webServer: {
    command: `PATHKEEP_E2E_RESTART_FILE=${restartFile} PATHKEEP_DEV_SERVER_PORT=${devServerPort} PATHKEEP_DEV_IPC_PORT=${devIpcPort} bun run desktop:dev:bridge`,
    // run.sh starts Playwright in the checkout's root; the command belongs there, not here.
    cwd: process.cwd(),
    // The bridge, not Vite: the app is up only once its backend answers.
    url: `${bridgeEnv.devIpcUrl}/health`,
    reuseExistingServer: false,
    timeout: 1_800_000,
  },
  // The specs talk to the bridge only; no browser is started.
  projects: [{ name: 'cross-version' }],
})
