/** Size complete Claude families together and count native session IDs before capture.
 * A Codex thread can have several rollouts, so counting filenames overstates the reader list.
 */
import { createReadStream } from 'node:fs'
import { readdir, rm, stat } from 'node:fs/promises'
import { execFileSync } from 'node:child_process'
import { basename, join } from 'node:path'
import { createZstdDecompress } from 'node:zlib'
import assert from 'node:assert/strict'

export const sourceBytes = (path) =>
  Number(execFileSync('du', ['-sb', path], { encoding: 'utf8' }).split(/\s/)[0])
async function rolloutId(file) {
  const input = createReadStream(file, { highWaterMark: 16 * 1024 })
  const stream = file.endsWith('.zst')
    ? input.pipe(createZstdDecompress())
    : input
  let prefix = ''
  try {
    for await (const chunk of stream) {
      prefix += chunk.toString()
      const end = prefix.indexOf('\n')
      if (end !== -1) return JSON.parse(prefix.slice(0, end)).payload.id
    }
    throw new Error('No rollout metadata in ' + file)
  } finally {
    stream.destroy()
    input.destroy()
  }
}

/**
 * `claudeMb` is the paired benchmark's budget for its Claude shape (`everydayAgents`). The
 * shape spends it on Claude and Codex together, and only the Claude part is kept, so at the
 * everyday tier's 2,000 MB it holds a little more than that tier's 1.4 GB of Claude Code.
 * Whole families are trimmed to 1.4 GB for every 2,000 MB of budget: the everyday tier keeps
 * its 1.4 GB, and the full 17,500 MB shape (about 12.3 GB of Claude Code) stays as made. A
 * fixed 1.4 GB once cut the Agent scale tier to its forty kept parents, 2.3 GB of it.
 */
export async function inventory(home, claudeMb) {
  const claude = join(home, '.claude')
  const projects = join(claude, 'projects')
  const roots = []
  for (const dir of (await readdir(projects)).sort()) {
    for (const file of (await readdir(join(projects, dir))).sort()) {
      if (file.endsWith('.jsonl')) roots.push(join(projects, dir, file))
    }
  }
  // Keep at least forty parents and their children; trim whole remaining families.
  const share = claudeMb / 2000
  const [over, under] = [1_405_000_000 * share, 1_395_000_000 * share]
  let total = sourceBytes(claude)
  const retained = new Set(roots)
  for (const file of roots.slice(40)) {
    if (total <= over) break
    const family = file.slice(0, -'.jsonl'.length)
    const hasFamily = await stat(family).then(
      (s) => s.isDirectory(),
      () => false,
    )
    const size = sourceBytes(file) + (hasFamily ? sourceBytes(family) : 0)
    if (total - size < under) continue
    await rm(file)
    if (hasFamily) await rm(family, { recursive: true })
    total -= size
    retained.delete(file)
  }
  const codex = join(home, '.codex')
  const sessions = join(codex, 'sessions/2026/11/10')
  const byId = new Map()
  for (const name of (await readdir(sessions)).sort()) {
    const file = join(sessions, name)
    const id = await rolloutId(file)
    assert.ok(typeof id === 'string' && id.length)
    const files = byId.get(id) ?? []
    files.push(file)
    byId.set(id, files)
  }
  const claudeRoots = [...retained].map((file) => ({
    tool: 'claude',
    file,
    id: basename(file, '.jsonl'),
  }))
  // Leave overlapping physical sources as generated. A marker must have one logical owner.
  const codexRoots = [...byId]
    .filter(([, files]) => files.length === 1)
    .map(([id, [file]]) => ({ tool: 'codex', id, file }))
  const populations = [
    claudeRoots,
    codexRoots.filter((r) => !r.file.endsWith('.zst')),
    codexRoots.filter((r) => r.file.endsWith('.zst')),
  ]
  const recipients = []
  for (let rank = 0; recipients.length < 900; rank++) {
    assert.ok(rank < Math.max(...populations.map((group) => group.length)))
    for (const group of populations)
      if (group[rank] && recipients.length < 900) recipients.push(group[rank])
  }
  assert.ok(
    populations[1].every((root) => recipients.includes(root)),
    'Every single-source plain Codex rollout must have the common marker',
  )
  return { recipients, claudeRoots: retained.size, codexThreads: byId.size }
}
