/**
 * Makes the demo's recording: writes synthetic browsers and synthetic Agent
 * tools, runs the real backend over them with its dev bridge, sets the
 * archive up the way onboarding's defaults do (both kinds of data), then
 * walks the app (the `--mode record` build) through `walk.ts` in Chrome and
 * keeps every command, answer, search and Agent read.
 *
 *   node site/demo/record.ts [--backend <pathkeep-desktop>] [--zone <IANA zone>]
 *                            [--out <folder>] [--shots <dir>]
 *
 * Record in the evening of the zone (Taipei's, unless `--zone` names
 * another): the archive ends at the moment of the recording, so in the
 * morning today is still empty and Home's 30-day chart ends at zero. The
 * hours that also give every visitor the same date are in
 * `site/README.md`.
 *
 * The backend is a debug build with the dev bridge
 * (`cargo build --manifest-path src-tauri/Cargo.toml --features devtools-bridge`),
 * its `pathkeep-worker` beside it. Record from a clean checkout of the
 * release: the About screen shows the build's version and commit.
 *
 * Everything runs in a fresh folder under the system's temp folder, never
 * in your own PathKeep data, and is removed at the end. The app's window
 * stays hidden on a Mac; on Linux one opens, and the walk does not use it.
 *
 * Your own Agent conversations never reach the recording (`guard.ts`): the
 * backend is pointed at a fake home this run writes, and the run stops if
 * that home is not exactly what the fixture wrote, if the backend says it
 * would read any folder outside it, or if the archive's conversations are
 * not exactly the fixture's when the walk is done.
 *
 * The answers carry the folders the backend ran in. Those are rewritten to
 * the places a Mac keeps them (`scrub.ts`), and the run fails if anything
 * about this computer is left (home folder, user name, host name, Git
 * e-mail and remotes, this checkout, its time zone), or if a folder or a
 * Git remote in an answer is not one the demo's owner has. Everything
 * runs in one fixed time zone for the same reason: Insights keep days in
 * the computer's zone and say which.
 */
import { spawn, spawnSync, type ChildProcess } from 'node:child_process'
import {
  constants,
  copyFileSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs'
import { createServer } from 'node:http'
import { homedir, hostname, tmpdir, userInfo } from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { chromium } from '@playwright/test'
import { writeSyntheticAgents } from '../../scripts/fixtures/synthetic-agents.mjs'
import { writeSyntheticBrowsers } from '../../scripts/fixtures/synthetic-browsers.mjs'
import type { SearchFrame } from '../../src/lib/backend-client/agent-search.ts'
import type { SearchHit } from '../../src/lib/backend-client/search.ts'
import type {
  HistoryEntry,
  HistoryQueryResponse,
} from '../../src/lib/types/archive.ts'
import { compareWithBackend } from './answers.ts'
import type { RecordedCall, Recording } from './backend.ts'
import {
  freshAgentHome,
  namesOnly,
  pointsAtAgentHome,
  readsOnlyFrom,
  sameConversations,
  type SavedConversation,
} from './guard.ts'
import type { RecordLog } from './record/log.ts'
import {
  canonical,
  chatCommands,
  noSuchConversation,
  shardOf,
} from './shards.ts'
import { scrubber } from './scrub.ts'
import { packTimeline, unpackTimeline } from './timeline.ts'
import { walk } from './walk.ts'
import { listedIn, talkOf, wordCommands } from './words.ts'

const here = path.dirname(fileURLToPath(import.meta.url))
const repo = path.resolve(here, '../..')
const argv = process.argv.slice(2)
const flag = (name: string) =>
  argv.includes(name) ? argv[argv.indexOf(name) + 1] : undefined

/**
 * The demo archive's time zone, for the synthetic browsing (written in
 * local hours), the backend and the browser alike. The synthetic person
 * looks up Taipei's weather, so they live there unless told otherwise.
 */
const zone = flag('--zone') ?? 'Asia/Taipei'
const ownZone = Intl.DateTimeFormat().resolvedOptions().timeZone
process.env.TZ = zone

const backend = path.resolve(
  flag('--backend') ??
    path.join(repo, 'var/demo-target/debug/pathkeep-desktop'),
)
const out = path.resolve(flag('--out') ?? path.join(here, 'public/recording'))
const shots = flag('--shots')

const root = path.join(tmpdir(), 'pathkeep-demo-record')
const ipcPort = 43_190
const appPort = 4_396
const bridge = `http://127.0.0.1:${ipcPort}`
const appUrl = `http://127.0.0.1:${appPort}`
/** Only ever opens the throwaway archive made below. */
const demoPassword = 'pathkeep-demo-archive'

/**
 * Where the demo says things are: a Mac user's own folders. The Agent
 * tools' fake home is that user's home, with the Claude desktop app's
 * folder where the app keeps it on a Mac.
 */
const home = '/Users/alex'
const places: [from: string, to: string][] = [
  ['PathKeep.app', '/Applications/PathKeep.app'],
  ['project-root', `${home}/Library/Application Support/com.yi-ting.pathkeep`],
  [
    'browsers/chrome-user-data',
    `${home}/Library/Application Support/Google/Chrome`,
  ],
  ['browsers/firefox', `${home}/Library/Application Support/Firefox`],
  ['no-safari', `${home}/Library/Safari`],
  ['os-sandbox', `${home}/Library`],
  ['agent-home/Claude', `${home}/Library/Application Support/Claude`],
  ['agent-home', home],
]
const words: [from: string, to: string][] = [
  ['com.yi-ting.pathkeep.demo-record.backup', 'com.yi-ting.pathkeep.backup'],
  ['fixture@example.test', 'alex@example.com'],
  ['work@example.test', 'alex@work.example.com'],
]
/**
 * A folder as the Agent tools also write it into names: Claude Code's
 * project folders turn every other character into `-`; Pi and DeepSeek
 * Harness drop the leading `/` and turn the rest of the separators into `-`.
 */
const spelledAs = (folder: string) => [
  folder,
  folder.replace(/[^a-zA-Z0-9]/g, '-'),
  folder.replace(/^\/+/, '').replace(/[/\\:]+/g, '-'),
]

const children: ChildProcess[] = []
const stop = () => {
  for (const child of children) child.kill('SIGTERM')
}
// Whatever ends the run, the backend stops and the throwaway folder goes.
process.on('exit', () => {
  stop()
  rmSync(root, { recursive: true, force: true })
})
for (const signal of ['SIGINT', 'SIGTERM'] as const)
  process.on(signal, () => {
    stop()
    process.exit(1)
  })

async function invoke<T>(name: string, payload: unknown = {}): Promise<T> {
  const response = await fetch(`${bridge}/commands/${name}`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(payload),
  })
  const body = (await response.json()) as T
  if (!response.ok)
    throw Object.assign(new Error(`${name}: ${JSON.stringify(body)}`), {
      code: (body as { code?: string }).code,
    })
  return body
}

async function until<T>(
  what: string,
  check: () => Promise<T | null>,
  seconds = 120,
): Promise<T> {
  for (let i = 0; i < seconds * 2; i += 1) {
    try {
      const value = await check()
      if (value !== null) return value
    } catch {
      // Not up yet.
    }
    await new Promise((resolve) => setTimeout(resolve, 500))
  }
  throw new Error(`Gave up waiting for ${what}.`)
}

/**
 * The frames of a stream the bridge serves as server-sent events (a search,
 * a look at the Agent tools' folders), up to the first `until` says ends it.
 */
async function framesOf<Frame extends { type: string }>(
  at: string,
  until: (frame: Frame) => boolean,
): Promise<Frame[]> {
  const stream = await fetch(`${bridge}${at}`)
  const reader = stream.body!.pipeThrough(new TextDecoderStream()).getReader()
  const frames: Frame[] = []
  let buffer = ''
  for (;;) {
    const { value, done } = await reader.read()
    if (done) return frames
    buffer += value
    for (
      let cut = buffer.indexOf('\n\n');
      cut >= 0;
      cut = buffer.indexOf('\n\n')
    ) {
      const data = buffer
        .slice(0, cut)
        .split('\n')
        .filter((line) => line.startsWith('data:'))
        .map((line) => line.slice(5).trim())
        .join('\n')
      buffer = buffer.slice(cut + 2)
      if (!data) continue
      const frame = JSON.parse(data) as Frame
      frames.push(frame)
      if (until(frame)) {
        await reader.cancel()
        return frames
      }
    }
  }
}

// 1. Synthetic browsers and Agent tools, and the app's two programs copied
// in, all under `root`.
rmSync(root, { recursive: true, force: true })
const dir = (name: string) => {
  const at = path.join(root, name)
  mkdirSync(at, { recursive: true })
  return at
}
const programs = dir('PathKeep.app/Contents/MacOS')
for (const name of ['pathkeep-desktop', 'pathkeep-worker'])
  copyFileSync(
    path.join(path.dirname(backend), name),
    path.join(programs, name),
    constants.COPYFILE_FICLONE,
  )
const now = Date.now()
const browsers = writeSyntheticBrowsers(dir('browsers'), { now })
console.log(`Wrote ${browsers.counts.total} synthetic visits.`)
const agentHome = dir('agent-home')
// What the demo shows goes on the landing page, so it gets the fixture's
// presentable data: real words, nothing that reads as a test.
const agents = writeSyntheticAgents(agentHome, { now, presentable: true })
console.log(
  `Wrote ${agents.conversations.length} synthetic Agent conversations.`,
)
freshAgentHome(agents, agentHome)

const env: Record<string, string | undefined> = {
  ...process.env,
  CHB_PROJECT_ROOT: dir('project-root'),
  CHB_CHROME_USER_DATA_DIR: browsers.chromeUserDataRoot,
  CHB_FIREFOX_PROFILES_DIR: browsers.firefoxProfilesRoot,
  CHB_SAFARI_ROOT: dir('no-safari'),
  // Every Agent tool folder resolves under this home, whatever else is in
  // the environment (the tools' own overrides included).
  CHB_AGENT_TOOLS_HOME: agents.home,
  PATHKEEP_PLATFORM_TEST_SANDBOX_DIR: dir('os-sandbox'),
  PATHKEEP_TEST_BLOCK_NETWORK: '1',
  CHB_TEST_KEYRING_DIR: dir('keyring'),
  PATHKEEP_PLATFORM_TEST_SCHEDULE_LABEL:
    'com.yi-ting.pathkeep.demo-record.backup',
  PATHKEEP_ENABLE_DEV_IPC_BRIDGE: '1',
  PATHKEEP_DEV_IPC_PORT: String(ipcPort),
  PATHKEEP_DEV_IPC_ALLOWED_ORIGINS: appUrl,
  TZ: zone,
}
pointsAtAgentHome(env, agents.home)
// A backend left running from another run would answer the bridge instead
// of the one started here, over whatever it was pointed at.
if (
  await fetch(`${bridge}/health`).then(
    () => true,
    () => false,
  )
)
  throw new Error(
    `Something already answers on ${bridge}; stop it before recording.`,
  )
children.push(
  spawn(
    path.join(programs, 'pathkeep-desktop'),
    // The walk drives Chrome; the app's own window stays off the desktop.
    ['--e2e-hidden-window'],
    { stdio: 'inherit', env },
  ),
)
await until('the backend', async () =>
  (await fetch(`${bridge}/health`)).ok ? true : null,
)

// The demo pairs this checkout's frontend with this backend's answers: both
// must come from the same commit, with the app's code as committed.
{
  const head = spawnSync('git', ['rev-parse', 'HEAD'], {
    cwd: repo,
    encoding: 'utf8',
  }).stdout.trim()
  const changed = spawnSync(
    'git',
    ['status', '--porcelain', '--', 'src', 'src-tauri'],
    {
      cwd: repo,
      encoding: 'utf8',
    },
  ).stdout.trim()
  const built = await invoke<{ gitCommitFull: string }>('app_build_info')
  if (built.gitCommitFull !== head || changed)
    throw new Error(
      `Record from one commit: the backend was built from ${built.gitCommitFull}, this checkout is at ${head}${changed ? ' with changes in src/ or src-tauri/' : ''}.`,
    )
}

// 2. Set up as a new user who accepts onboarding's defaults
// (`features/onboarding/use-finish-setup.ts`): every kind of data found
// here, every browser, every Agent tool whose folder can be read, `.git`
// read, encrypted with the key in the keychain, backed up every hour.
type Snapshot = {
  config: Record<string, unknown>
  browserProfiles: { profileId: string; historyExists: boolean }[]
}
type Presence = {
  kind: string
  tool?: string
  found: boolean
  path?: string
}
type Row = {
  rootId: string
  tool: string
  path: string
  readable: boolean
  reason?: string
}
type PreviewFrame = {
  type: string
  payload: { rows?: Row[]; previewId?: string; code?: string }
}
/** A look at the Agent tools' folders, to its end; every folder it names must be in the fake home. */
async function lookAtTools(request: object) {
  const started = await invoke<{ streamId: string }>('preview_agent_sources', {
    request,
  })
  const frames = await framesOf<PreviewFrame>(
    `/previews/${encodeURIComponent(started.streamId)}/events`,
    (frame) => ['finished', 'cancelled', 'error'].includes(frame.type),
  )
  const finished = frames.find((frame) => frame.type === 'finished')
  if (!finished)
    throw new Error(
      `Looking at the Agent tools' folders ended with ${JSON.stringify(frames.at(-1))}.`,
    )
  const rows = finished.payload.rows ?? []
  readsOnlyFrom(
    rows,
    agents.home,
    `The backend's look at the Agent tools (${JSON.stringify(request)})`,
  )
  return { previewId: finished.payload.previewId!, rows }
}

const snapshot = await invoke<Snapshot>('app_snapshot')
const selectedProfileIds = snapshot.browserProfiles
  .filter((p) => p.historyExists && /^(chrome|firefox):/.test(p.profileId))
  .map((p) => p.profileId)
const detected = await invoke<{ sources: Presence[] }>('detect_data_sources', {
  request: { kinds: ['agent-history'] },
})
const agentFolders = detected.sources.filter(
  (source) => source.kind === 'agent-history',
)
readsOnlyFrom(
  agentFolders.map((source) => ({
    tool: source.tool,
    path: source.path ?? '',
  })),
  agents.home,
  'The backend’s detection of Agent tools',
)
const kinds = [
  'browsing',
  ...(agentFolders.some((source) => source.found) ? ['agent-history'] : []),
]
if (!kinds.includes('agent-history'))
  throw new Error('The backend found none of the synthetic Agent tools.')
const found = (await lookAtTools({ purpose: 'onboarding' })).rows.filter(
  (row) => row.reason !== 'root-missing' && row.readable,
)
const agentTools = [...new Set(found.map((row) => row.tool))]
await invoke('save_onboarding_choices', {
  request: { kinds, agentTools, readGit: true },
})
await invoke('initialize_archive', {
  config: {
    ...snapshot.config,
    selectedProfileIds,
    dueAfterHours: 1,
    archiveMode: 'Encrypted',
    rememberDatabaseKeyInKeyring: true,
    preferredLanguage: 'system',
  },
  databaseKey: demoPassword,
})
await invoke('keyring_store_database_key', { value: demoPassword })
const plan = await invoke('preview_schedule', {})
await invoke('apply_schedule', { plan })

// The first backup of each kind, side by side, as onboarding runs them.
const saving = (async () => {
  const look = await lookAtTools({ purpose: 'enable', tools: agentTools })
  const settings = await invoke<{ policyToken: string }>('get_agent_settings', {
    request: {},
  })
  const enabled = await invoke<{ firstSave: { runRef: string } }>(
    'enable_agent_history',
    {
      request: {
        requestId: crypto.randomUUID(),
        previewId: look.previewId,
        selectedRootIds: look.rows
          .filter(
            (row) =>
              row.reason !== 'root-missing' &&
              row.readable &&
              agentTools.includes(row.tool),
          )
          .map((row) => row.rootId),
        readGit: true,
        expectedPolicyToken: settings.policyToken,
      },
    },
  )
  const { runRef } = enabled.firstSave
  return until(
    'the first save of the Agent conversations',
    async () => {
      const run = await invoke<{ result: string; summary?: object }>(
        'get_archive_run',
        { request: { runRef } },
      )
      return run.result === 'running' ? null : run
    },
    600,
  )
})()
const report = await invoke<{ run?: { newVisits?: number } }>(
  'run_backup_now',
  { dueOnly: false },
)
const saved = await saving
console.log(
  `Backed up ${report.run?.newVisits ?? 0} visits from ${selectedProfileIds.length} profiles; saved the conversations of ${agentTools.join(', ')}: ${JSON.stringify(saved.summary ?? saved.result)}.`,
)
await until('the search index', async () =>
  (await invoke<{ phase: string }>('search_indexer_state')).phase === 'ready'
    ? true
    : null,
)
await until(
  'the background work to finish',
  async () => {
    const tasks = await invoke<{ runningCount: number; queuedCount: number }>(
      'get_task_summary',
      { request: {} },
    )
    return tasks.runningCount + tasks.queuedCount === 0 ? true : null
  },
  600,
)

type Summary = { id: string; harness: string }
type Page = {
  items?: unknown[]
  hasNext?: boolean
  nextCursor?: string | null
}
/**
 * Every conversation the archive saved, archived and in the trash too,
 * with its native id and its subagents, from the backend itself.
 */
async function savedConversations(): Promise<SavedConversation[]> {
  const roots = new Map<string, Summary>()
  for (const flags of [undefined, ['archived'], ['trash']]) {
    let cursor: string | null = null
    do {
      const page: { items: Summary[]; nextCursor: string | null } =
        await invoke('list_agent_conversations', {
          request: {
            group: 'none',
            limit: 200,
            timeZone: zone,
            ...(flags ? { flags } : {}),
            ...(cursor ? { cursor } : {}),
          },
        })
      for (const item of page.items) roots.set(item.id, item)
      cursor = page.nextCursor
    } while (cursor)
  }
  const counts = await invoke<{ savedRoots: number }>(
    'get_agent_conversation_counts',
    { request: { timeZone: zone } },
  )
  if (counts.savedRoots !== roots.size)
    throw new Error(
      `The archive counts ${counts.savedRoots} conversations and lists ${roots.size}.`,
    )
  /** Every subagent under `id`, subagents' own included. */
  const descendants = async (id: string): Promise<string[]> => {
    const header = await invoke<{ publication: string }>(
      'get_agent_conversation',
      { request: { id } },
    )
    const found: string[] = []
    let after: string | null = null
    do {
      const branches: {
        children: { id: string }[]
        childrenAfter: string | null
      } = await invoke('list_agent_conversation_branches', {
        request: {
          id,
          publication: header.publication,
          ...(after ? { childrenAfter: after } : {}),
        },
      })
      for (const child of branches.children)
        found.push(child.id, ...(await descendants(child.id)))
      after = branches.childrenAfter
    } while (after)
    return found
  }
  const all: SavedConversation[] = []
  for (const { id, harness } of roots.values()) {
    const header = await invoke<{ nativeSessionId: string | null }>(
      'get_agent_conversation',
      { request: { id } },
    )
    all.push({
      id,
      harness,
      nativeSessionId: header.nativeSessionId,
      children: await descendants(id),
    })
  }
  return all
}
const conversations = await savedConversations()
sameConversations(conversations, agents)

// 3. The record build, served where the bridge accepts it.
const app = dir('app')
const built = spawnSync(
  path.join(repo, 'node_modules/.bin/vite'),
  [
    'build',
    '--config',
    'site/demo/vite.config.ts',
    '--mode',
    'record',
    '--outDir',
    app,
    '--logLevel',
    'warn',
  ],
  {
    cwd: repo,
    stdio: 'inherit',
    env: { ...process.env, PATHKEEP_DEMO_BRIDGE: bridge },
  },
)
if (built.status !== 0) throw new Error('The record build failed.')
const types: Record<string, string> = {
  '.html': 'text/html',
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.svg': 'image/svg+xml',
  '.woff2': 'font/woff2',
  '.png': 'image/png',
}
const server = createServer((request, response) => {
  const url = new URL(request.url ?? '/', appUrl)
  const file = path.join(
    app,
    url.pathname === '/' ? 'index.html' : url.pathname,
  )
  try {
    const body = readFileSync(file)
    response.writeHead(200, {
      'content-type': types[path.extname(file)] ?? 'application/octet-stream',
    })
    response.end(body)
  } catch {
    response.writeHead(404).end()
  }
}).listen(appPort, '127.0.0.1')

// 4. The walk, every saved conversation and subagent opened in it.
const conversationIds = conversations.flatMap((c) => [c.id, ...c.children])
const browser = await chromium.launch({ channel: 'chrome', headless: true })
const page = await browser.newPage({
  viewport: { width: 1360, height: 860 },
  timezoneId: zone,
})
page.on('pageerror', (error) => console.error(`[page error] ${error.message}`))
// A step the screen cannot do fails in seconds, not half a minute.
page.setDefaultTimeout(10_000)
let shot = 0
const missed: string[] = []
await page.goto(`${appUrl}/?lang=en`)
await walk(page, {
  base: `${appUrl}/?lang=en`,
  conversations: conversationIds,
  settled: async (name) => {
    if (!shots) return
    mkdirSync(shots, { recursive: true })
    await page.screenshot({
      path: path.join(
        shots,
        `${String((shot += 1)).padStart(2, '0')}-${name.replace(/[^\w-]+/g, '_')}.png`,
      ),
    })
  },
  missed: (name, error) => {
    missed.push(name)
    console.warn(`Missed ${name}: ${String(error).split('\n')[0]}`)
  },
})
const log = (await page.evaluate(() => globalThis.pathkeepDemoLog)) as RecordLog
await browser.close()
server.close()

// Every page the search index holds, for the searches the walk never typed:
// the demo answers those itself over this list.
async function everyPage(): Promise<SearchHit[]> {
  const request = { query: '.', regex: true, sort: 'newest', pageSize: 5000 }
  const started = await invoke<{ sessionId: string }>('start_search', {
    request,
  })
  type Event = {
    type: string
    data: {
      provisional: boolean
      items: SearchHit[]
      count: { value: number; exact: boolean }
    }
  }
  const events = await framesOf<Event>(
    `/searches/${encodeURIComponent(started.sessionId)}/events`,
    (event) =>
      event.type === 'error' ||
      (event.type === 'step' && !event.data.provisional),
  )
  const last = events.at(-1)
  if (last?.type !== 'step')
    throw new Error(
      `The search for every page failed: ${JSON.stringify(last?.data)}`,
    )
  const { items, count } = last.data
  if (!count.exact || items.length !== count.value)
    throw new Error(
      `The search for every page returned ${items.length} of ${count.value}.`,
    )
  return items
}
const pages = await everyPage()

/** Where a command takes its page cursor, if it pages. */
function withCursor(args: unknown, cursor: string): unknown {
  const copy = structuredClone(args) as Record<string, unknown>
  for (const holder of [copy, copy?.query, copy?.request] as Record<
    string,
    unknown
  >[])
    if (holder && typeof holder === 'object' && 'cursor' in holder) {
      holder.cursor = cursor
      return copy
    }
  // An Agent list leaves the cursor out of its first page's request.
  const request = copy?.request
  if (request && typeof request === 'object') {
    ;(request as Record<string, unknown>).cursor = cursor
    return copy
  }
  return null
}

/** `args` with every string that reads `from` reading `to` instead. */
function swapped(args: unknown, from: string, to: string): unknown {
  return JSON.parse(
    JSON.stringify(args, (_, value: unknown) => (value === from ? to : value)),
  )
}

const seen = new Set(
  log.calls.map((call) => `${call.command} ${JSON.stringify(call.args)}`),
)
/** Asks the backend and keeps the answer, once per command and arguments. */
async function record(command: string, args: unknown): Promise<unknown> {
  const key = `${command} ${JSON.stringify(args)}`
  const known = log.calls.find(
    (call) =>
      call.command === command &&
      seen.has(key) &&
      JSON.stringify(call.args) === JSON.stringify(args),
  )
  if (known) return known.response
  seen.add(key)
  const response = await invoke(command, args)
  log.calls.push({ command, args, status: 200, response })
  return response
}

// Every list the walk opened, five pages on, so a visitor can scroll
// further than the walk did: Insights', and the Agent conversations and
// projects. (History's list comes whole, below.)
for (const first of [...log.calls]) {
  if (first.command === 'query_history') continue
  let response = first.response as Page | null
  for (
    let n = 1;
    n < 5 && response?.nextCursor && response.hasNext !== false;
    n += 1
  ) {
    const args = withCursor(first.args, response.nextCursor)
    if (!args) break
    response = (await record(first.command, args)) as Page
  }
}

// History's whole list, newest first: the demo works out any date range,
// browser, site or page further down from it.
type HistoryArgs = { query: Record<string, unknown> }
const plain = log.calls.find((call) => {
  const query = (call.args as HistoryArgs | null)?.query
  return (
    call.command === 'query_history' &&
    query?.sort === 'newest' &&
    !query.cursor &&
    [
      'q',
      'domain',
      'browserKind',
      'profileId',
      'startTimeMs',
      'endTimeMs',
    ].every((key) => query[key] == null)
  )
})
if (!plain) throw new Error('The walk never opened History.')
const visits: HistoryEntry[] = []
for (
  let page = plain.response as HistoryQueryResponse;
  ;
  page = await invoke<HistoryQueryResponse>(
    'query_history',
    withCursor(plain.args, page.nextCursor!),
  )
) {
  visits.push(...page.items)
  if (!page.hasNext || !page.nextCursor) break
}
const packed = packTimeline(visits)
{
  const unpacked = unpackTimeline(packed)
  const at = visits.findIndex(
    (visit, i) => JSON.stringify(unpacked[i]) !== JSON.stringify(visit),
  )
  if (at >= 0)
    throw new Error(
      `The packed History list does not unpack to what the backend sent:\n  sent ${JSON.stringify(visits[at])}\n  read ${JSON.stringify(unpacked[at])}`,
    )
}

// What a row shows when clicked, for every page the archive has.
for (const { visit } of pages)
  for (const command of ['get_url_detail', 'get_url_annotation'])
    await record(command, { url: visit.url })

// Every day's page in Insights, from the first of January of the archive's
// first year to today, and every site's: whichever a visitor opens is there.
const dayKey = (time: number) =>
  new Intl.DateTimeFormat('en-CA', { timeZone: zone }).format(time)
const first = dayKey(visits.at(-1)!.visitTime).slice(0, 4)
const days: string[] = []
for (
  let at = Date.parse(`${first}-01-01T12:00:00Z`);
  dayKey(at) <= dayKey(now);
  at += 86_400_000
)
  days.push(dayKey(at))
const dayShown = log.calls.filter((call) =>
  shardOf(call.command, call.args)?.startsWith('days/'),
)
if (dayShown.length === 0) throw new Error('The walk never opened a day.')
/** The day the walk opened, as its calls name it. */
const walkedDay = JSON.stringify(dayShown[0].args).match(
  /\d{4}-\d{2}-\d{2}/,
)![0]
for (const day of days)
  for (const call of dayShown)
    await record(call.command, swapped(call.args, walkedDay, day))

const siteShown = log.calls.filter((call) =>
  shardOf(call.command, call.args)?.startsWith('site/'),
)
if (siteShown.length === 0) throw new Error('The walk never opened a site.')
const walkedSite = (
  siteShown[0].args as { request: { registrableDomain: string } }
).request.registrableDomain
const sites = new Set<string>()
JSON.stringify(log.calls, (key, value: unknown) => {
  if (key === 'registrableDomain' && typeof value === 'string') sites.add(value)
  return value
})
for (const site of sites)
  for (const call of siteShown)
    await record(call.command, swapped(call.args, walkedSite, site))

// Every conversation and subagent whole, as the walk opened it: every
// window of its rows (scrolling reads a long one only so far), and its
// facts with each setting of the cost switches, which a visitor can flip.
type ChatArgs = { request: { id?: string; anchor?: { kind?: string } } }
const chatCall = (id: string, command: string, more = (_: ChatArgs) => true) =>
  log.calls.find(
    (call) =>
      call.command === command &&
      call.status < 400 &&
      (call.args as ChatArgs | null)?.request?.id === id &&
      more(call.args as ChatArgs),
  )
for (const id of conversationIds) {
  const header = chatCall(id, 'get_agent_conversation')?.response as
    { visibleRecords: number } | undefined
  const window = chatCall(
    id,
    'read_agent_conversation_window',
    (args) => args.request.anchor?.kind === 'rank',
  )
  if (!header || !window || !chatCall(id, 'get_agent_conversation_info'))
    throw new Error(
      `Not writing the recording: the walk did not open ${id} (its header, rows and facts).`,
    )
  const request = (window.args as { request: { limit: number } }).request
  for (let rank = 0; rank < header.visibleRecords; rank += request.limit)
    await record(window.command, {
      request: {
        ...request,
        anchor: { kind: 'rank', rank },
        requestId: crypto.randomUUID(),
      },
    })
  for (const showCost of [true, false])
    for (const estimateCost of [true, false])
      await record('get_agent_conversation_info', {
        request: { id, showCost, estimateCost },
      })
}
// The demo looks words up in the conversations itself (`words.ts`), and its
// answers must be the backend's. Of three conversations the app's search
// reads more than the reader shows and the recording holds: turns the person
// took back, and the start a resumed transcript copied.
{
  const savedAs = ({ conversation }: { conversation: string }) => {
    const { nativeId } = agents.conversations.find(
      (one) => one.key === conversation,
    )!
    return conversations.find((one) => one.nativeSessionId === nativeId)!.id
  }
  const { branch, codexResumed, copies } = agents.scenes
  const dictionary = (file: string) =>
    readFileSync(
      path.join(
        repo,
        'src-tauri/crates/vault-search-text/vendor/opencc/dictionary',
        file,
      ),
      'utf8',
    )
  await compareWithBackend({
    dictionaries: {
      characters: dictionary('TSCharacters.txt'),
      phrases: dictionary('TWPhrasesRev.txt'),
    },
    talks: conversationIds
      .map((id) =>
        talkOf(
          log.calls.filter(
            (call) => shardOf(call.command, call.args) === `chat/${id}`,
          ),
        ),
      )
      .filter((talk) => talk !== null),
    listed: listedIn(log.calls),
    apart: new Set([branch, codexResumed, copies.claude].map(savedAs)),
    zone,
    ask: async (command, request) => {
      const { streamId } = await invoke<{ streamId: string }>(command, {
        request,
      })
      return framesOf<SearchFrame>(
        `/previews/${encodeURIComponent(streamId)}/events`,
        (frame) => ['finished', 'cancelled', 'error'].includes(frame.type),
      )
    },
  })
}

// A read the walk left before it ended is no answer; one no other read of
// the same thing finished is said here, and the check finds what it costs.
{
  const ended = (read: RecordLog['reads'][number]) =>
    read.frames.some((frame) =>
      ['finished', 'cancelled', 'error'].includes(
        (frame as { type: string }).type,
      ),
    )
  const finished = new Set(
    log.reads
      .filter(ended)
      .map((read) => `${read.command} ${canonical(read.request)}`),
  )
  const unfinished = log.reads.filter(
    (read) =>
      !ended(read) &&
      !finished.has(`${read.command} ${canonical(read.request)}`),
  )
  for (const read of unfinished)
    console.warn(
      `Unfinished and not recorded: ${read.command} ${JSON.stringify(read.request).slice(0, 160)}`,
    )
}

// The walk changed nothing: the archive still holds the fixture's
// conversations, and those are the only ones the recording names.
const after = await savedConversations()
sameConversations(after, agents)
const named = conversationsNamed(log)
named.delete(noSuchConversation)
namesOnly(named, after)
stop()

/**
 * Every conversation id anything recorded names, with where: what a reader
 * call asks about, every conversation an answer lists (its rows carry the
 * tool that wrote it), the parent a header names, and where a search or
 * find found something. Projects, runs and tasks have ids too, and are
 * left alone.
 */
function conversationsNamed(recorded: RecordLog): Map<string, string> {
  const named = new Map<string, string>()
  const name = (id: string, where: string) => {
    if (!named.has(id)) named.set(id, where)
  }
  const visit = (value: unknown, where: string) => {
    if (Array.isArray(value)) {
      value.forEach((item, i) => visit(item, `${where}[${i}]`))
      return
    }
    if (!value || typeof value !== 'object') return
    const object = value as Record<string, unknown>
    if (typeof object.harness === 'string' && typeof object.id === 'string')
      name(object.id, `${where}.id`)
    if ('parentStatus' in object && typeof object.parentId === 'string')
      name(object.parentId, `${where}.parentId`)
    for (const key of ['conversationId', 'subagentId'])
      if (typeof object[key] === 'string')
        name(object[key] as string, `${where}.${key}`)
    for (const [key, inner] of Object.entries(object))
      visit(inner, `${where}.${key}`)
  }
  const asked = (command: string, request: unknown, where: string) => {
    const id = (request as { id?: unknown } | null)?.id
    if (
      (chatCommands.has(command) || command === 'find_in_agent_conversation') &&
      typeof id === 'string'
    )
      name(id, `${where} asks about it`)
  }
  for (const call of recorded.calls) {
    const where = `${call.command} ${JSON.stringify(call.args).slice(0, 80)}`
    asked(call.command, (call.args as { request?: unknown })?.request, where)
    visit(call.response, where)
  }
  for (const read of recorded.reads) {
    const where = `${read.command} ${JSON.stringify(read.request).slice(0, 80)}`
    asked(read.command, read.request, where)
    visit(read.frames, where)
  }
  return named
}

// 5. Into files: the main one, the History list, a file per day, per
// site and per conversation. Rewrite where things are, check nothing
// about this computer is left, then write them out.
/**
 * The last of each call or read with the same command and arguments, in
 * the order they were last made: the one the demo answers with. The walk
 * opens Insights and the lists many times over.
 */
function lastOfEach<T extends { command: string }>(
  items: T[],
  args: (item: T) => unknown,
): T[] {
  const kept = new Map<string, T>()
  for (const item of items) {
    const key = `${item.command} ${canonical(args(item))}`
    kept.delete(key)
    kept.set(key, item)
  }
  return [...kept.values()]
}
const ends = new Set(['finished', 'cancelled', 'error'])
const calls = lastOfEach(log.calls, (call) => call.args)
// A read the walk left before it ended is no answer, and words are looked
// up in the page.
const reads = lastOfEach(
  log.reads.filter(
    (read) =>
      !wordCommands.has(read.command) &&
      read.frames.some((frame) => ends.has((frame as { type: string }).type)),
  ),
  (read) => read.request,
)
const files = new Map<string, unknown>()
const shards = new Map<string, RecordedCall[]>()
const main: RecordedCall[] = []
for (const call of calls) {
  const shard = shardOf(call.command, call.args)
  if (shard) shards.set(shard, [...(shards.get(shard) ?? []), call])
  else main.push(call)
}
files.set('index', {
  recordedAt: new Date(now).toISOString(),
  zone,
  calls: main,
  searches: log.searches,
  reads,
  pages,
  conversations: conversationIds,
} satisfies Recording)
files.set('timeline', packed)
for (const [shard, calls] of shards) files.set(shard, calls)

const real = (p: string) => [p, p.startsWith('/var/') ? `/private${p}` : p]
const rewrites = places.flatMap(([from, to]) =>
  real(path.join(root, from)).flatMap((at) => {
    const mac = spelledAs(to)
    return spelledAs(at).map((spelling, i) => [spelling, mac[i]] as const)
  }),
)
const user = userInfo().username
const git = (...args: string[]) =>
  spawnSync('git', args, { cwd: repo, encoding: 'utf8' }).stdout.trim()
const email = git('config', 'user.email')
// This checkout's remotes, and the account each names.
const remotes = git('remote', '-v')
  .split('\n')
  .map((line) => line.split(/\s+/)[1])
  .filter(Boolean)
const accounts = remotes.flatMap(
  (url) => url.match(/[:/]([^/:]+)\/[^/]+?(?:\.git)?$/)?.slice(1) ?? [],
)
const telling = [
  ...[homedir(), `/Users/${user}`, `/home/${user}`, root].flatMap(spelledAs),
  // Whatever is left of the run's folder, a path cut short included.
  path.basename(root),
  hostname(),
  email,
  repo,
  // A Mac's own temp folder; plain `/tmp` is every computer's, and the Mac
  // user's `/Users/alex/tmp` has it in it.
  tmpdir() === '/tmp' ? '' : tmpdir(),
  '/var/folders/',
  '/private/var/',
  ...remotes,
  ...accounts.map((account) => `/${account}/`),
  // A zone that names a place (`Europe/Berlin`); `UTC` names none.
  ownZone === zone || !ownZone.includes('/') ? '' : ownZone,
].filter((needle) => needle.length > 2)

const scrub = scrubber({
  folders: rewrites,
  words,
  telling,
  home,
  remotes: agents.projects.flatMap(
    (project) => project.git?.remotes.map((remote) => remote.url) ?? [],
  ),
})
// A record's or an attachment's bytes go out as they are: the fake Agent
// home must not be in them either.
for (const call of calls)
  if (
    call.status < 400 &&
    ['read_agent_record', 'read_agent_attachment'].includes(call.command)
  )
    scrub.bytes(
      `${call.command} ${JSON.stringify(call.args).slice(0, 120)}`,
      Buffer.from((call.response as { bytes: number[] }).bytes),
      [agents.home],
    )
const texts = new Map<string, string>()
for (const [name, content] of files)
  texts.set(name, scrub.file(`recording/${name}.json`, content))
rmSync(out, { recursive: true, force: true })
let bytes = 0
for (const [name, text] of texts) {
  const file = path.join(out, `${name}.json`)
  mkdirSync(path.dirname(file), { recursive: true })
  writeFileSync(file, text)
  bytes += text.length
}
console.log(
  `Recorded ${calls.length} calls, ${log.searches.length} searches, ${reads.length} Agent reads, ${visits.length} visits on ${pages.length} pages, ${days.length} days, ${sites.size} sites and ${conversationIds.length} conversations and subagents: ${texts.size} files, ${(bytes / 1e6).toFixed(1)} MB, in ${out}.`,
)
if (missed.length > 0) console.warn(`Steps not done: ${missed.join(', ')}`)
process.exit(missed.length > 0 ? 1 : 0)
