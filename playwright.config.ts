/**
 * The E2E suite: the real Rust backend (debug build with the dev IPC bridge),
 * the real Vite frontend, and Playwright driving it like a user.
 *
 * Every run starts from synthetic but real browser profiles (SQLite History
 * files) and Agent tool folders (Claude Code, Codex, Pi, DeepSeek Harness,
 * under a fake home) in a fresh temp folder, with the archive, keyring and
 * project root inside it. The app is pointed at those and never looks at
 * this computer's own browsers or Agent tools. The fixture is seeded, and
 * its `now` is written to `fixture.json`, so a run can be repeated exactly:
 *
 *   PATHKEEP_E2E_NOW=<now from fixture.json> bun run test:e2e
 *
 * Projects run in order, because they share one backend and one archive:
 * first-run (onboarding) → schedule-refresh (two new visits) → read (history,
 * insights; nothing changes) → change (background work, new visits, schedule, imports, lock, archive
 * password) → agent (Agent conversations backed up; they stay on, with
 * conversations in the archive, for every project after it) → restart …
 * → repair (saved conversations damaged on disk and repaired) → wipe
 * (delete everything) → empty (a new archive with no visits,
 * deleted again) → page-summaries (a new archive of a few dozen pages,
 * deleted again) → onboarding-agent (onboarding with both kinds of data
 * and a first backup of each, deleted again) → view-only (a moved archive's
 * conversations read without backup, deleted again) → upgrade (an archive
 * left by 0.3).
 */
import { copyFileSync, mkdirSync, mkdtempSync, writeFileSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { defineConfig, devices } from '@playwright/test'
import {
  e2eCargoTargetDir,
  resolveDesktopBridgeEnv,
} from './scripts/pathkeep-dev-desktop-bridge.mjs'
import { writeSyntheticAgents } from './scripts/fixtures/synthetic-agents.mjs'
import { writeSyntheticBrowsers } from './scripts/fixtures/synthetic-browsers.mjs'

const artifactsDir = 'artifacts/e2e'
const FIXTURE_SEED = 7
const AGENT_FIXTURE_SEED = 11

/**
 * Playwright loads this file in the runner and again in each worker. The
 * runner creates the fixture and exports its location; workers reuse it.
 */
function prepareFixture() {
  if (process.env.PATHKEEP_E2E_FIXTURE) return

  // `run-playwright.mjs` makes the folder and deletes it after a run that passed.
  const root =
    process.env.PATHKEEP_E2E_ROOT ??
    mkdtempSync(path.join(os.tmpdir(), 'pathkeep-e2e-'))
  const now = Number(process.env.PATHKEEP_E2E_NOW) || Date.now()
  const browsers = writeSyntheticBrowsers(path.join(root, 'browsers'), {
    now,
    seed: FIXTURE_SEED,
  })
  // Outside any git checkout (the temp folder), as the generator asks: the
  // backup reads `.git` in a project folder and every folder above it.
  const agents = writeSyntheticAgents(path.join(root, 'agent-tools-home'), {
    now,
    seed: AGENT_FIXTURE_SEED,
  })
  const dirs = {
    projectRoot: path.join(root, 'project-root'),
    keyring: path.join(root, 'keyring'),
    noSafari: path.join(root, 'no-safari'),
    osSandbox: path.join(root, 'os-sandbox'),
  }
  for (const dir of Object.values(dirs)) mkdirSync(dir, { recursive: true })

  const fixtureFile = path.join(root, 'fixture.json')
  writeFileSync(
    fixtureFile,
    JSON.stringify({
      root,
      now,
      seed: FIXTURE_SEED,
      ...browsers,
      agents,
      dirs,
    }),
  )
  mkdirSync(artifactsDir, { recursive: true })
  copyFileSync(fixtureFile, path.join(artifactsDir, 'fixture.json'))

  Object.assign(process.env, {
    PATHKEEP_E2E_FIXTURE: fixtureFile,
    CHB_PROJECT_ROOT: dirs.projectRoot,
    CHB_CHROME_USER_DATA_DIR: browsers.chromeUserDataRoot,
    CHB_FIREFOX_PROFILES_DIR: browsers.firefoxProfilesRoot,
    CHB_SAFARI_ROOT: dirs.noSafari,
    // Every Agent tool folder resolves under this fake home, whatever else
    // is in the environment, so no run can reach the real ones.
    CHB_AGENT_TOOLS_HOME: agents.home,
    CHB_TEST_KEYRING_DIR: dirs.keyring,
    // Schedules and login items go to files here, never to the real
    // launchd / Task Scheduler. Debug builds only; release ignores it.
    PATHKEEP_PLATFORM_TEST_SANDBOX_DIR: dirs.osSandbox,
    PATHKEEP_TEST_BLOCK_NETWORK: '1',
    // Link previews may still reach link-preview.spec.ts's own HTTPS server
    // on 127.0.0.1, which this authority signed. Debug only.
    PATHKEEP_TEST_PREVIEW_SERVER_CA: path.resolve(
      'tests/e2e/support/tls/ca.pem',
    ),
    // Where a save dialog "saves": Playwright cannot answer the system's
    // dialog, so the app saves here under the suggested name. Debug only.
    PATHKEEP_TEST_SAVE_DIR: path.join(root, 'saved'),
    // Lets export.spec.ts watch and stop an export of the small fixture. Debug only.
    PATHKEEP_TEST_EXPORT_ROW_DELAY_US: '500',
    // Slows each file a conversation backup reads, so the agent-backup specs
    // can watch its progress, cancel it, pause, lock or kill the app while it
    // runs: Claude Code and Codex have about 52 files in the fixture, so a
    // backup of the two takes about 16 s. Debug only.
    PATHKEEP_TEST_AGENT_CAPTURE_FILE_DELAY_US: '300000',
    // Holds a conversation backup's last step (making what it saved
    // searchable) this long before it starts, so shell-1-tasks.spec can
    // press Pause in it; every conversation backup takes this much longer.
    // Debug only.
    PATHKEEP_TEST_AGENT_INDEX_DELAY_US: '4000000',
    // Holds each conversation export this long before it puts the file in
    // place, so agent-chats-7's Stop always reaches an export that can
    // still stop; every conversation export takes this much longer. Debug
    // only.
    PATHKEEP_TEST_AGENT_EXPORT_DELAY_US: '2000000',
    // A file here fails the app's checkpoint of that name (`injectFault`). Debug only.
    PATHKEEP_TEST_FAULTS_DIR: path.join(root, 'faults'),
    // The launcher runs the app itself and starts it again when it exits
    // after a spec created this file (the 'restart' project).
    PATHKEEP_E2E_RESTART_FILE: path.join(root, 'restart-app'),
    CARGO_TARGET_DIR: e2eCargoTargetDir(),
  })
  if (!process.env.PATHKEEP_DEV_SERVER_PORT) {
    // Both below the ports a system gives to outgoing connections (Linux
    // from 32768, macOS and Windows from 49152): while a connection has the
    // app's port, and for a minute after, the app can't bind it.
    const offset = Math.trunc(Math.random() * 2_000)
    process.env.PATHKEEP_DEV_SERVER_PORT = String(15_420 + offset)
    process.env.PATHKEEP_DEV_IPC_PORT = String(23_118 + offset)
  }
}

function project(name: string, files: string[], after?: string) {
  return {
    name,
    testMatch: files,
    dependencies: after ? [after] : [],
    use: {
      ...devices['Desktop Chrome'],
      viewport: { width: 1440, height: 900 },
    },
  }
}

prepareFixture()
const bridge = resolveDesktopBridgeEnv(process.env)
const headlessLinux = process.platform === 'linux' && !process.env.DISPLAY

export default defineConfig({
  testDir: './tests/e2e',
  fullyParallel: false,
  workers: 1,
  forbidOnly: Boolean(process.env.CI),
  retries: 0,
  timeout: 120_000,
  expect: { timeout: 15_000 },
  outputDir: `${artifactsDir}/test-results`,
  reporter: [
    process.env.CI ? ['github'] : ['list'],
    ['html', { open: 'never', outputFolder: `${artifactsDir}/report` }],
    ['json', { outputFile: `${artifactsDir}/results.json` }],
    ['./tests/e2e/support/thread-stacks-reporter.ts'],
  ],
  use: {
    baseURL: bridge.devServerUrl,
    viewport: { width: 1440, height: 900 },
    locale: 'en-US',
    trace: 'on',
    screenshot: 'on',
    video: 'off',
    launchOptions: {
      executablePath:
        process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH || undefined,
    },
  },
  webServer: {
    command: `${headlessLinux ? 'xvfb-run -a ' : ''}bun run desktop:dev:bridge`,
    // Vite is up long before the Rust backend; wait for the backend.
    url: `${bridge.devIpcUrl}/health`,
    reuseExistingServer: false,
    // A cold debug build of the backend takes several minutes; on GitHub's
    // macOS runners it took more than 15 (Platform Native, 2026-11-28).
    timeout: 1_800_000,
    stdout: 'pipe',
  },
  projects: [
    project('first-run', [
      'first-run-native-window.spec.ts',
      'first-run-window.spec.ts',
      'first-run.spec.ts',
    ]),
    project('schedule-refresh', ['schedule-refresh.spec.ts'], 'first-run'),
    project(
      'read',
      [
        'history.spec.ts',
        'history-tools.spec.ts',
        'insights.spec.ts',
        'insights-counts.spec.ts',
        'insights-drill.spec.ts',
        'export.spec.ts',
        'search-loading.spec.ts',
        'search-limits.spec.ts',
        'search-builder.spec.ts',
        'shell-and-lists.spec.ts',
        'spaces-shell.spec.ts',
        'links.spec.ts',
        'home.spec.ts',
        'clock.spec.ts',
      ],
      'schedule-refresh',
    ),
    // A project runs its files in name order, so what must come first or
    // last gets a project of its own.
    // It counts the fixture's visits, before the specs after it add some.
    project('zone', ['insights-time-zone.spec.ts'], 'read'),
    project(
      'change',
      [
        'ai-service-key.spec.ts',
        'ai-services.spec.ts',
        'background-work.spec.ts',
        'backup.spec.ts',
        'link-preview.spec.ts',
        'search-ranking.spec.ts',
        // Backs up two pages of its own, and once more from ⌘K while
        // History shows results.
        'search-on-enter.spec.ts',
        'schedule.spec.ts',
        'browser-import.spec.ts',
        'home-alerts.spec.ts',
        'takeout-import.spec.ts',
        'ask-chats.spec.ts',
        'ask-agent.spec.ts',
        'ask.spec.ts',
        'lock.spec.ts',
        'mcp-log.spec.ts',
        'security.spec.ts',
        // Leaves a cancelled index build, as backup.spec (before it by name)
        // leaves one.
        'semantic-chat-model.spec.ts',
        'settings-durability.spec.ts',
        'site-category.spec.ts',
        // After lock.spec, so App Lock is on for the preview that locks.
        'spaces-agent-intro.spec.ts',
        'spaces-agent-kinds.spec.ts',
        'spaces-agent-preview.spec.ts',
        'window-frame.spec.ts',
        // Runs a backup; its name sorts it last here, so the specs before it
        // see the archive they expect.
        'spaces-shell-tasks.spec.ts',
      ],
      'zone',
    ),
    // Agent conversations backed up for real: the first save, the backup
    // page, the tasks. In name order: each starts from what the one before
    // left (the first save, the mutated tool folders). After the change
    // project, so App Lock is on and the previews there saw the kind off.
    project(
      'agent',
      [
        'agent-backup-1-first-save.spec.ts',
        'agent-backup-2-background.spec.ts',
        'agent-backup-3-second-backup.spec.ts',
        'agent-backup-4-unreadable.spec.ts',
        'agent-backup-5-pause-off.spec.ts',
        'agent-backup-6-lock.spec.ts',
        'agent-backup-7-locales.spec.ts',
        'agent-backup-8-format-notice.spec.ts',
        'agent-backup-9-replaced-folder.spec.ts',
        'agent-backup-9-run-reasons.spec.ts',
      ],
      'change',
    ),
    // What the sources and the kinds' states allow, on the archive the
    // agent project left: the size after the page, every tool switched
    // off, the last source of the only kind on, ⌘K, Claude's folders that
    // aren't all backed up. In name order; each puts back what it changed.
    project(
      'agent-sources',
      [
        'agent-sources-1-size.spec.ts',
        'agent-sources-2-tools-off.spec.ts',
        'agent-sources-3-last-source.spec.ts',
        'agent-sources-4-palette.spec.ts',
        'agent-sources-5-claude-folders.spec.ts',
      ],
      'agent',
    ),
    // History, the reader, search, find, Projects, the reader's export,
    // reveal and Continue, and Settings › Agent conversations on the
    // conversations the projects above backed up (Claude Code, Codex, Pi;
    // one Codex conversation deleted from its folder). In name order; the
    // marks spec takes off every mark it puts on, the projects spec every
    // name, pin, section and added folder, the settings spec every
    // preference it changes. The giant-frame spec, last, backs up one more
    // Codex conversation (a single zstd frame over 32 MiB).
    project(
      'agent-chats',
      [
        'agent-chats-1-list.spec.ts',
        'agent-chats-2-reader.spec.ts',
        'agent-chats-3-marks.spec.ts',
        'agent-chats-4-search.spec.ts',
        'agent-chats-5-find.spec.ts',
        'agent-chats-6-projects.spec.ts',
        'agent-chats-7-actions.spec.ts',
        'agent-chats-8-settings.spec.ts',
        'agent-chats-9-search-scope.spec.ts',
        'agent-chats-9a-search-words.spec.ts',
        'agent-chats-9b-giant-frame.spec.ts',
      ],
      'agent-sources',
    ),
    // Insights of the Agent space on the same conversations. In name
    // order: the report puts back the choices it changes; the project spec
    // backs up one more Codex conversation (without usage); the zone spec
    // ends in the zone it found; the alerts spec leaves the keychain
    // available and the last automatic run a success; the idle-days,
    // work-stretches, copies-and-prices, turns-and-presence and
    // subagent-time specs only read, and put back the choices they made;
    // the Cowork projects spec backs up once more reading `.git`, then puts
    // the setting back.
    project(
      'agent-insights',
      [
        'agent-insights-1-report.spec.ts',
        'agent-insights-2-project.spec.ts',
        'agent-insights-3-zone.spec.ts',
        'agent-insights-4-alerts.spec.ts',
        'agent-insights-5-idle-days.spec.ts',
        'agent-insights-6-work-stretches.spec.ts',
        'agent-insights-7-copies-and-prices.spec.ts',
        'agent-insights-8-turns-and-presence.spec.ts',
        'agent-insights-9-cowork-projects.spec.ts',
        'agent-insights-10-subagent-time.spec.ts',
      ],
      'agent-chats',
    ),
    // The shell around both spaces, with both on: the background tasks
    // page (a backup of both kinds, cancelled and tried again; a paused
    // last step), ⌘K's conversations and projects, switching spaces, the
    // Agent page's automatic-backup row, the ledger's rows (the event,
    // Dismiss, whole-archive work), and a scheduled wake that backs up a
    // conversation the tool wrote (kept for the specs after). In name
    // order; each puts back what it changed.
    project(
      'shell',
      [
        'shell-1-tasks.spec.ts',
        'shell-2-palette.spec.ts',
        'shell-3-switch.spec.ts',
        'shell-4-schedule.spec.ts',
        'shell-5-ledger-tasks.spec.ts',
        'shell-6-scheduled-agent-backup.spec.ts',
        'shell-7-start.spec.ts',
      ],
      'agent-insights',
    ),
    // They kill the app, or let it quit, and the launcher starts it again,
    // behind App Lock.
    project(
      'restart',
      [
        'agent-backup-restart.spec.ts',
        'insights-reopen.spec.ts',
        'quit-during-work.spec.ts',
        'semantic-index.spec.ts',
        'semantic-progress.spec.ts',
        'semantic-v05-move.spec.ts',
        'takeout-continue.spec.ts',
      ],
      'shell',
    ),
    // The built-in model's download, from a test model served on this
    // computer: it restarts the app with the model's address, and its index
    // must not be the one semantic-index.spec finds, so it runs after restart.
    project('builtin-model', ['builtin-model.spec.ts'], 'restart'),
    // AI access to Agent conversations, on the backed-up synthetic
    // conversations: the semantic index built with an embeddings service on
    // this computer and Records' semantic mode, Ask quoting a record, then a
    // build held half way, paused, continued and cancelled from Settings and
    // the tasks page. In name order; each puts back the settings it changed.
    // Before the move replaces the archive.
    project(
      'agent-ai',
      [
        'agent-ai-1-semantic.spec.ts',
        'agent-ai-2-ask.spec.ts',
        'agent-ai-3-index-tasks.spec.ts',
      ],
      'builtin-model',
    ),
    // Browsing history's semantic index built, then freed: from Settings › AI
    // and with Free up space. After agent-ai, whose first spec builds one too;
    // it puts back the AI settings and leaves no browsing index on disk.
    project('semantic-free', ['semantic-free.spec.ts'], 'agent-ai'),
    // Large imports, after the semantic index is built so it does not embed
    // their pages (a project runs its files in name order, so not in restart).
    project('stop', ['import-stop.spec.ts'], 'semantic-free'),
    // Opening the moved file replaces the archive and its password, so it runs
    // after every test that relies on the archive first-run created.
    project('move', ['move.spec.ts'], 'stop'),
    // Restores the archive the move replaced, so it runs right after it.
    project('restore', ['restore.spec.ts'], 'move'),
    // Frees the copy the restore made, so it runs right after it.
    project('free-space', ['free-space.spec.ts'], 'restore'),
    // Damage saved conversations on disk and repair them, in name order: each
    // leaves the archive as it found it (password, keychain, conversations).
    project(
      'repair',
      [
        'repair-1-rebuild.spec.ts',
        'repair-2-from-copy.spec.ts',
        'repair-3-start-fresh.spec.ts',
        'repair-4-access-denied.spec.ts',
      ],
      'free-space',
    ),
    // Antigravity turning up after the kind is on: it adds conversations
    // the specs before would count, and the archive is wiped after it.
    project('agent-antigravity', ['agent-antigravity.spec.ts'], 'repair'),
    // Devin turning up after the kind is on, the same way: its sessions add
    // conversations too, and the archive is wiped after it.
    project('agent-devin', ['agent-devin.spec.ts'], 'agent-antigravity'),
    project('wipe', ['wipe.spec.ts'], 'agent-devin'),
    // Sets up a new archive in the empty data folder wipe leaves behind, and
    // deletes it again.
    project('empty', ['semantic-empty-archive.spec.ts'], 'wipe'),
    // Page summaries on an archive of its own, so the only pages PathKeep
    // could ever ask for are on names no website can have (`.test`,
    // `.example`); in the empty data folder `empty` leaves, deleted again.
    project('page-summaries', ['page-summaries.spec.ts'], 'empty'),
    // Onboarding with Agent conversations chosen, in the empty data folder
    // `page-summaries` leaves: both kinds, Agent only with the first save
    // left to go on in the background, and a setup quit half way and resumed
    // with its choices. Each deletes everything again at the end, so their
    // order doesn't matter.
    project(
      'onboarding-agent',
      [
        'onboarding-agent.spec.ts',
        'onboarding-agent-background.spec.ts',
        'onboarding-agent-resume.spec.ts',
      ],
      'page-summaries',
    ),
    // A browsing-only first run that opens move.spec's file: its Agent
    // conversations are readable here without backup; deletes it all again.
    project('view-only', ['agent-view-only.spec.ts'], 'onboarding-agent'),
    // A delete with no keychain on the computer, and a new archive there that
    // opens the moved file; deletes it all again.
    project('wipe-no-keychain', ['wipe-no-keychain.spec.ts'], 'view-only'),
    // Needs an empty data folder.
    project('upgrade', ['upgrade.spec.ts'], 'wipe-no-keychain'),
    // Deletes the archive upgrade.spec's file left, then opens v0.5.0's data.
    project('upgrade-v05', ['upgrade-v05.spec.ts'], 'upgrade'),
    // Group 5: an import keeps this computer's conversations and can be undone,
    // an undone wipe tells you once, PathKeep 0.5.0 can be prepared for and
    // taken back from, and an archive that can't open gets its recovery screen.
    project(
      'import-keeps-conversations',
      ['import-keeps-conversations.spec.ts'],
      'upgrade-v05',
    ),
    project(
      'wipe-notice',
      ['wipe-notice.spec.ts'],
      'import-keeps-conversations',
    ),
    project('rollback-v05', ['rollback-v05.spec.ts'], 'wipe-notice'),
    // Must stay last: leaves PathKeep 0.5 data behind.
    project('archive-refusal', ['archive-refusal.spec.ts'], 'rollback-v05'),
  ],
})
