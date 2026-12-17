/** Makes the two baseline archives via the same preview, enable and backup commands as setup. */
import { historyExpectations } from './history-expectations.mjs'
import assert from 'node:assert/strict'
import {
  readFile,
  writeFile,
  mkdir,
  rename,
  mkdtemp,
  rm,
} from 'node:fs/promises'
import { execFileSync } from 'node:child_process'
import { join } from 'node:path'
import {
  serve,
  sourcesDir,
  bin,
  desktop,
  drain,
  invoke,
  until,
  password,
  devIpcUrl,
} from './runtime.mjs'

const [revision, sourceRevision, only] = process.argv.slice(2)
// A scale tier prepares one mode at a time: both do not fit on the disk at once.
const modes = only ? [only] : ['encrypted', 'unencrypted']
assert.ok(modes.every((mode) => mode === 'encrypted' || mode === 'unencrypted'))
assert.match(revision, /^[a-f0-9]{64}$/)
assert.match(sourceRevision, /^[a-f0-9]{40,64}$/)
const sources = JSON.parse(await readFile(sourcesDir + '/facts.json'))
for (const kind of ['desktop', 'worker']) {
  const id = JSON.parse(
    execFileSync(join(bin, 'pathkeep-' + kind), ['--build-identity'], {
      encoding: 'utf8',
    }),
  )
  assert.equal(id.binary, kind)
  assert.equal(id.debugAssertions, false)
  assert.equal(id.classification, 'development')
}
const tools = ['claude-code', 'codex']
const server = await serve()
try {
  for (const mode of modes) await prepare(mode)
} finally {
  server.close()
}

async function prepare(mode) {
  const base = join('/work', revision)
  const destination = join(base, mode)
  await mkdir(base, { recursive: true })
  if (
    await readFile(join(destination, 'prepared.json')).then(
      () => true,
      () => false,
    )
  )
    return
  const stage = await mkdtemp(join(base, 'preparing-'))
  // Short, fixed archive path also keeps Unix owner socket paths within the platform limit.
  const archive = '/work/active'
  await mkdir(archive)
  let app
  try {
    const before = server.requests.blank
    app = await desktop(archive)
    const initial = await invoke('app_snapshot')
    assert.equal(initial.config.initialized, false)
    assert.ok(initial.archiveStatus.databasePath.startsWith(archive + '/'))
    assert.match(initial.keyringStatus.backend, /Linux Secret Service/)
    assert.equal(initial.keyringStatus.available, true)
    const profiles = initial.browserProfiles.filter(
      (p) => p.historyExists && /^(chrome|firefox):/.test(p.profileId),
    )
    assert.equal(profiles.length, 4)
    for (const profile of profiles)
      assert.ok(profile.historyPath.startsWith(sourcesDir + '/'))
    await invoke('save_onboarding_choices', {
      request: {
        kinds: ['browsing', 'agent-history'],
        agentTools: tools,
        readGit: true,
      },
    })
    const initialized = await invoke('initialize_archive', {
      config: {
        ...initial.config,
        preferredLanguage: 'en',
        selectedProfileIds: profiles.map((p) => p.profileId),
        archiveMode: mode === 'encrypted' ? 'Encrypted' : 'Plaintext',
        rememberDatabaseKeyInKeyring: false,
      },
      databaseKey: mode === 'encrypted' ? password : null,
    })
    assert.equal(initialized.config.gitEnabled, initial.config.gitEnabled)
    assert.equal(initialized.archiveStatus.unlocked, true)
    assert.equal(initialized.archiveStatus.encrypted, mode === 'encrypted')
    const milestones = {}
    const start = performance.now()
    const mark = (name) => {
      milestones[name] = performance.now() - start
      console.error(mode, name, milestones[name])
    }
    const [chats] = await Promise.all([firstAgent(mark), firstBrowsing(mark)])
    const drained = await drain(app.pid)
    mark('background work complete')
    const agent = await readerFacts(chats)
    const history = await historyExpectations(sources.browsing.queries)
    assert.equal(
      server.requests.bundle,
      0,
      'The desktop loaded the measured bundle',
    )
    const record = {
      buildId: revision,
      sourceRevision,
      mode,
      milestones,
      history,
      agent,
      drained,
      gitAuditEnabled: initialized.config.gitEnabled,
      nativeWindow: {
        bundleRequests: 0,
        blankRequests: server.requests.blank - before,
      },
    }
    if (mode === 'encrypted') {
      const header = await readFile(
        join(archive, 'pathkeep-dev/archive/keys.envelope'),
      )
      assert.equal(header.subarray(0, 5).toString(), 'PKENV')
      record.argon2id = {
        memoryKiB: header.readUInt32LE(6),
        iterations: header.readUInt32LE(10),
        lanes: header.readUInt32LE(14),
      }
    }
    await app.close()
    app = null
    await rename(archive, join(stage, 'archive'))
    record.archiveBytes = Number(
      execFileSync(
        'du',
        ['-s', '-B1', join(stage, 'archive', 'pathkeep-dev')],
        { encoding: 'utf8' },
      ).split(/\s/)[0],
    )
    await writeFile(join(stage, 'prepared.json'), JSON.stringify(record))
    await rename(stage, destination)
  } finally {
    await app?.close()
    await rm(archive, { recursive: true, force: true })
    await rm(stage, { recursive: true, force: true })
  }
}

async function firstBrowsing(mark) {
  const report = await invoke('run_backup_now', {
    dueOnly: false,
  })
  assert.equal(report.run.newVisits, sources.browsing.visits)
  mark('browsing backup complete')
  await Promise.all([
    until('search publication', async () => {
      const s = await invoke('search_indexer_state')
      return (
        s.phase === 'ready' && s.targetSeq > 0 && s.appliedSeq >= s.targetSeq
      )
    }).then(() => mark('browsing search ready')),
    until(
      'Insights over all visits',
      async () => {
        const request = {
          dateRange: {
            start: '1900-01-01',
            end: new Date().toISOString().slice(0, 10),
          },
          profileId: null,
        }
        const o = await invoke('get_intelligence_primary_overview', { request })
        return (
          o.digestSummary.meta.state === 'ready' &&
          o.digestSummary.data.totalVisits.value === sources.browsing.visits
        )
      },
      3_600_000,
      2000,
    ).then(() => mark('browsing Insights ready')),
  ])
}

async function finishedStream(command, request) {
  const { streamId } = await invoke(command, { request })
  const response = await fetch(devIpcUrl + '/previews/' + streamId + '/events')
  assert.ok(response.ok, command)
  const frames = (await response.text())
    .split('\n')
    .filter((line) => line.startsWith('data:'))
    .map((line) => JSON.parse(line.slice(5)))
  const last = frames.at(-1)
  assert.equal(last?.type, 'finished', command + ' ' + JSON.stringify(last))
  return last.payload
}

async function firstAgent(mark) {
  const preview = await finishedStream('preview_agent_sources', {
    purpose: 'enable',
    tools,
  })
  const roots = preview.rows.filter((r) => r.readable && tools.includes(r.tool))
  for (const row of roots)
    assert.ok(row.path.startsWith(sourcesDir + '/agents/'))
  assert.deepEqual(roots.map((r) => r.tool).sort(), [...tools].sort())
  const settings = await invoke('get_agent_settings', { request: {} })
  const { firstSave } = await invoke('enable_agent_history', {
    request: {
      requestId: crypto.randomUUID(),
      previewId: preview.previewId,
      selectedRootIds: roots.map((r) => r.rootId),
      readGit: true,
      expectedPolicyToken: settings.policyToken,
    },
  })
  await until(
    'Agent backup',
    async () => {
      const run = await invoke('get_archive_run', {
        request: { runRef: firstSave.runRef },
      })
      if (run.result === 'running') return false
      assert.equal(run.result, 'success', JSON.stringify(run.summary))
      return true
    },
    3_600_000,
    1000,
  )
  mark('Agent backup complete')
  const overview = await invoke('get_agent_overview', {
    request: { purpose: 'backup' },
  })
  assert.ok(
    Number(overview.children) > 0 &&
      tools.every((tool) =>
        overview.perTool.some((t) => t.tool === tool && Number(t.roots) > 0),
      ),
  )
  const chats = []
  let cursor
  do {
    const page = await invoke('list_agent_conversations', {
      request: { cursor, group: 'none', timeZone: 'UTC', limit: 200 },
    })
    chats.push(...page.items)
    cursor = page.nextCursor
  } while (cursor)
  assert.equal(chats.length, Number(overview.roots))
  assert.equal(
    chats.length,
    sources.inventory.claudeRoots + sources.inventory.codexThreads,
  )
  mark('Agent reader list ready')
  await until(
    'Agent keyword index',
    async () => {
      const found = await finishedStream('search_agent_conversations', {
        query: 'umberquill',
        roles: ['user', 'agent', 'thinking'],
        filters: { harnesses: [], flags: [], range: 'all', timeZone: 'UTC' },
      })
      if (found.indexLag) return false
      assert.equal(found.conversations, 1)
      assert.equal(found.hits, 1)
      return true
    },
    3_600_000,
    2_000,
  )
  mark('Agent search ready')
  return chats
}

async function readerFacts(chats) {
  let longest
  const planted = new Map()
  const wanted = new Set(sources.inventory.planted)
  const activityDays = {}
  for (const chat of chats) {
    const h = await invoke('get_agent_conversation', {
      request: { id: chat.id },
    })
    const day = new Date(chat.lastActivityAt).toISOString().slice(0, 10)
    activityDays[day] = (activityDays[day] ?? 0) + 1
    if (wanted.has(h.nativeSessionId)) planted.set(h.nativeSessionId, chat.id)
    if (!longest || h.visibleRecords > longest.records)
      longest = {
        id: chat.id,
        title: h.summary.title?.trim() || 'Untitled conversation',
        source: h.currentSource,
        records: h.visibleRecords,
      }
  }
  assert.equal(planted.size, sources.inventory.planted.length)
  assert.ok(longest.records > 100)
  const projects = await invoke('list_agent_projects', {
    request: { limit: 1, timeZone: 'UTC' },
  })
  assert.ok(projects.items[0]?.id)
  return {
    activityDays,
    first: chats[0].id,
    longest,
    roots: chats.length,
    firstProject: projects.items[0].id,
    planted: sources.inventory.planted.map((id) => planted.get(id)),
  }
}
