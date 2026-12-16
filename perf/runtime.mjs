/** Owns the isolated desktop process and its HTTP boundary. Scenarios own UI actions. */
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { createServer, request } from 'node:http'
import { text } from 'node:stream/consumers'
import { createReadStream } from 'node:fs'
import { stat, readdir, readFile } from 'node:fs/promises'
import { resolve, extname } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { resolveDesktopBridgeEnv } from '../scripts/pathkeep-dev-desktop-bridge.mjs'

export const root = '/work'
/** The tier and its sources, passed in by perf/linux.sh from perf/tier.sh. */
export const tier = process.env.PERF_TIER
export const sourcesDir = root + '/' + process.env.PERF_SOURCES
assert.match(process.env.PERF_SOURCES ?? '', /^[a-z-]+-v\d+$/)
assert.equal(process.env.PATHKEEP_DEMO_ROOT, root)
assert.equal(process.cwd(), '/opt/pathkeep')
export const bin = resolve('src-tauri/target/x86_64-unknown-linux-gnu/release')
export const password = 'everyday performance archive'
export const { devIpcUrl, devServerUrl } = resolveDesktopBridgeEnv()

export async function invoke(command, payload = {}) {
  // The first backup may take longer than fetch's five-minute header deadline.
  const response = await new Promise((resolveResponse, reject) => {
    const req = request(
      devIpcUrl + '/commands/' + command,
      {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        signal: AbortSignal.timeout(3_600_000),
      },
      resolveResponse,
    )
    req.on('error', reject)
    req.end(JSON.stringify(payload))
  })
  const body = await text(response)
  if (response.statusCode !== 200) throw new Error(command + ': ' + body)
  return JSON.parse(body)
}

export async function until(
  description,
  check,
  timeout = 3_600_000,
  interval = 250,
) {
  const end = performance.now() + timeout
  do {
    const value = await check()
    if (value) return value
    await delay(interval)
  } while (performance.now() < end)
  throw new Error('Timed out waiting for ' + description)
}

/** The open-time maintenance thread warms recent ranges outside the persisted job queue.
 * Wait for both after timing, so a restart cannot inherit an interrupted rebuild. */
export async function drain(pid) {
  await until('open-time maintenance', async () => {
    const tasks = '/proc/' + pid + '/task'
    const names = await Promise.all(
      (await readdir(tasks)).map((tid) =>
        readFile(tasks + '/' + tid + '/comm', 'utf8').catch((error) => {
          if (error.code === 'ENOENT' || error.code === 'ESRCH') return ''
          throw error
        }),
      ),
    )
    return !names.some(
      (name) => name.trim() === 'pathkeep-on-open'.slice(0, 15),
    )
  })
  return until(
    'intelligence queue',
    async () => {
      const { queue, recentJobs } = await invoke('load_intelligence_runtime')
      if (queue.queued || queue.running) return false
      assert.equal(
        queue.failed,
        0,
        JSON.stringify(recentJobs.filter((job) => job.status === 'failed')),
      )
      return queue
    },
    3_600_000,
    1000,
  )
}

export async function desktop(archive, startMonitor) {
  const mounts = await readFile('/proc/self/mountinfo', 'utf8')
  assert.ok(
    mounts.split('\n').some((line) => {
      const fields = line.split(' ')
      return fields[4] === sourcesDir && fields[5].split(',').includes('ro')
    }),
    'Generated sources must be mounted read-only',
  )
  const env = {
    ...process.env,
    XDG_DATA_HOME: archive,
    XDG_CONFIG_HOME: archive + '/config',
    XDG_CACHE_HOME: archive + '/cache',
    CHB_CHROME_USER_DATA_DIR: sourcesDir + '/chrome',
    CHB_FIREFOX_PROFILES_DIR: sourcesDir + '/firefox/Profiles',
    CHB_SAFARI_ROOT: '/work/empty',
    CHB_AGENT_TOOLS_HOME: sourcesDir + '/agents',
    PATHKEEP_ENABLE_DEV_IPC_BRIDGE: '1',
    PATHKEEP_DEV_IPC_ALLOWED_ORIGINS: devServerUrl,
  }
  const start = performance.now()
  const app = spawn(bin + '/pathkeep-desktop', [], {
    env,
    stdio: ['ignore', 2, 2],
  })
  const startupResources = startMonitor?.(app.pid, true)
  const exit = new Promise((resolveExit, reject) => {
    app.once('error', reject)
    app.once('exit', resolveExit)
  })
  try {
    await Promise.race([
      until(
        'bridge health',
        async () => {
          const response = await fetch(devIpcUrl + '/health').catch(() => null)
          if (!response?.ok) return false
          assert.equal((await response.json()).pid, app.pid)
          return true
        },
        120_000,
        10,
      ),
      exit.then((code) => {
        throw new Error('Desktop exited ' + code)
      }),
    ])
  } catch (error) {
    startupResources?.()
    app.kill()
    throw error
  }
  return {
    start,
    startupResources,
    ready: performance.now(),
    pid: app.pid,
    async close() {
      if (app.exitCode !== null || app.signalCode !== null) return
      try {
        // This closes the Vault, including its databases, before the owner process ends.
        await invoke('clear_session_database_key')
      } finally {
        app.kill()
        await exit
      }
    },
  }
}

const mime = {
  '.html': 'text/html',
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.woff2': 'font/woff2',
  '.svg': 'image/svg+xml',
  '.json': 'application/json',
}
export async function serve() {
  const servers = []
  const requests = { bundle: 0, blank: 0 }
  for (const [port, folder] of [
    [1420, 'dist'],
    [1421, 'perf/native-window'],
  ]) {
    const server = createServer(async (req, res) => {
      requests[port === 1420 ? 'bundle' : 'blank']++
      const url = new URL(req.url, devServerUrl)
      const path = resolve(
        folder,
        '.' + (url.pathname === '/' ? '/index.html' : url.pathname),
      )
      if (
        !path.startsWith(resolve(folder) + '/') ||
        !(await stat(path).catch(() => null))?.isFile()
      ) {
        res.writeHead(404).end()
        return
      }
      res.setHeader(
        'content-type',
        mime[extname(path)] ?? 'application/octet-stream',
      )
      createReadStream(path).pipe(res)
    })
    await new Promise((ok, fail) =>
      server.once('error', fail).listen(port, '127.0.0.1', ok),
    )
    servers.push(server)
  }
  return { requests, close: () => servers.forEach((server) => server.close()) }
}
