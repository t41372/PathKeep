/** Retains the backup_speed benchmark's native fixture and plants searchable prompts.
 * Its paired-fixture entry point, told to generate only, leaves the sources and backs up
 * nothing.
 */
import { execFileSync } from 'node:child_process'
import {
  mkdirSync,
  appendFileSync,
  readFileSync,
  renameSync,
  rmSync,
} from 'node:fs'
import { join } from 'node:path'
import { zstdCompressSync, zstdDecompressSync } from 'node:zlib'
import { inventory, sourceBytes } from './everyday-agent-inventory.mjs'

/**
 * `claudeMb` sizes the benchmark's profiled Claude Code shape (17,500 is its full size,
 * about 12.3 GB of Claude Code); `codexMb` the Codex one. The defaults are the everyday tier.
 */
export async function everydayAgents(
  out,
  benchmark,
  { claudeMb = 2000, codexMb = 4090 } = {},
) {
  const home = join(out, 'agents')
  mkdirSync(home)
  for (const [shape, folder, destination] of [
    ['default', 'claude-code', '.claude'],
    ['codex-real', 'codex', '.codex'],
  ]) {
    const fixture = join(out, shape)
    execFileSync(benchmark, [], {
      stdio: ['ignore', 2, 2],
      env: {
        ...process.env,
        BACKUP_ARCH_SHAPE: shape,
        BACKUP_ARCH_FIXTURE: fixture,
        BACKUP_SPEED_BASE: out,
        BACKUP_ARCH_GENERATE_ONLY: '1',
        BACKUP_ARCH_CLAUDE_MB: String(claudeMb),
        BACKUP_SPEED_MB: String(codexMb),
      },
    })
    renameSync(join(fixture, folder), join(home, destination))
    rmSync(fixture, { recursive: true })
  }
  const { recipients, claudeRoots, codexThreads } = await inventory(
    home,
    claudeMb,
  )
  const agentQueries = [
    ['common', 'orbitledger', 900],
    ['rare', 'umberquill', 1],
    ['cjk', '紙鳶', 60],
    ['phrase', 'velvet sundial', 24],
    ['absent', 'lilacwindmill', 0],
  ].map(([name, query, count]) => ({ name, query, count }))
  for (const [i, { tool, id, file }] of recipients.entries()) {
    const text = agentQueries
      .filter((q) => i < q.count)
      .map((q) => q.query)
      .join(' ')
    const timestamp = new Date(Date.UTC(2026, 11, 5, 12, 0, i)).toISOString()
    let rows
    if (tool === 'claude') {
      const last = JSON.parse(
        execFileSync('tail', ['-n', '1', file], { encoding: 'utf8' }),
      )
      rows = [
        {
          type: 'user',
          sessionId: id,
          uuid: id + '-perf',
          parentUuid: last.uuid,
          timestamp,
          cwd: '/synthetic/backup-speed',
          message: { role: 'user', content: text },
        },
      ]
    } else {
      // New Codex opens each turn with its settings and writes the message twice: the copy
      // sent to the model and the screen's copy. In a rollout that has screen copies, a
      // message without one is context Codex added, which PathKeep neither shows nor
      // searches, so the planted prompt follows the file's own format.
      const stored = readFileSync(file)
      const written = file.endsWith('.zst')
        ? zstdDecompressSync(stored)
        : stored
      const screen = written.includes('"type":"user_message"')
      const sent = {
        type: 'response_item',
        timestamp,
        payload: {
          type: 'message',
          role: 'user',
          content: [{ type: 'input_text', text }],
        },
      }
      rows = screen
        ? [
            {
              timestamp,
              type: 'turn_context',
              payload: { cwd: '/synthetic/backup-speed', model: 'gpt-5-codex' },
            },
            sent,
            {
              timestamp,
              type: 'event_msg',
              payload: { type: 'user_message', message: text, images: [] },
            },
          ]
        : [sent]
    }
    const line = Buffer.from(
      rows.map((row) => JSON.stringify(row) + '\n').join(''),
    )
    // The source bench appends a new native zstd frame when a compressed rollout grows.
    appendFileSync(file, file.endsWith('.zst') ? zstdCompressSync(line) : line)
  }
  return {
    agentQueries,
    inventory: {
      claudeRoots,
      codexThreads,
      planted: recipients.map((r) => r.id),
      compressedRecipients: recipients.filter((r) => r.file.endsWith('.zst'))
        .length,
      claudeBytes: sourceBytes(join(home, '.claude')),
      codexBytes: sourceBytes(join(home, '.codex')),
    },
  }
}
