/**
 * One day of use on top of the everyday sources, for the incremental backup
 * (`performance-tracking.md` §2): 3,000 new visits, 20 conversations that
 * grew, 5 new conversations, a new Claude conversation with subagents, and
 * one Claude project folder deleted.
 *
 *   node perf/next-day.mjs <everyday sources> <output>
 *
 * The output holds only what the day changes: each file that grows is copied
 * from the sources first and then written, new files are written beside
 * them, and the deleted folder is named in `next-day.json`. Nothing links to
 * the sources: on Linux a new hard link changes every linked file's ctime,
 * and PathKeep reads a changed ctime as a file that may have changed, so the
 * next backup would read every file again.
 *
 * It is never mounted itself: PathKeep refuses a copied source folder, so
 * `perf/next-day-apply.mjs` puts the day into the sources for the sample and
 * takes it out after. Runs on the host, before the measurement unit starts:
 * the unit mounts the sources read-only.
 */
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import {
  appendFileSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  renameSync,
  writeFileSync,
} from 'node:fs'
import { basename, dirname, join } from 'node:path'
import { zstdCompressSync, zstdDecompressSync } from 'node:zlib'
import { appendChromeVisits } from '../scripts/fixtures/synthetic-browsers.mjs'
import {
  TEMPLATES,
  turnsFrom,
} from '../scripts/fixtures/synthetic-agents/bank.mjs'
import {
  dayAt,
  seeded,
  uuid4,
} from '../scripts/fixtures/synthetic-agents/basics.mjs'
import {
  begin,
  createContext,
  word,
} from '../scripts/fixtures/synthetic-agents/context.mjs'
import { writeClaude } from '../scripts/fixtures/synthetic-agents/formats/claude-code.mjs'
import { writeCodex } from '../scripts/fixtures/synthetic-agents/formats/codex.mjs'
import { subagentScene } from '../scripts/fixtures/synthetic-agents/scenes/claude-code.mjs'

const [sources, out] = process.argv.slice(2)
assert.ok(existsSync(join(sources, 'facts.json')), 'everyday sources')
assert.ok(!existsSync(out), out + ' already exists')
const day = Date.UTC(2026, 11, 6)
const random = seeded('everyday-next-day')

const root = out + '.partial'
mkdirSync(root)
/** Copies a source file into the day, to be written there. */
function take(relative) {
  const file = join(root, relative)
  mkdirSync(dirname(file), { recursive: true })
  copyFileSync(join(sources, relative), file)
  return file
}

// Browsing: 3,000 visits in one profile, half to pages it already had.
const history = take('chrome/Default/History')
const visits = []
for (let i = 0; i < 3_000; i++) {
  const page =
    i % 2
      ? 'site' + (i % 20_000) + '.example/'
      : 'next-day.example/' + (i % 700)
  visits.push({
    url: 'https://' + page,
    title: 'Next day ' + (i % 700),
    at: day + 8 * 3_600_000 + i * 18_000,
    typed: i % 25 === 0,
    duration: 30_000,
  })
}
appendChromeVisits(history, visits)

// Agents: 20 conversations grow by three exchanges each.
const projects = 'agents/.claude/projects'
const claudeFiles = readdirSync(join(sources, projects))
  .sort()
  .flatMap((dir) =>
    readdirSync(join(sources, projects, dir))
      .filter((name) => name.endsWith('.jsonl'))
      .sort()
      .map((name) => join(projects, dir, name)),
  )
const rollouts = 'agents/.codex/sessions/2026/11/10'
const codexFiles = readdirSync(join(sources, rollouts))
  .sort()
  .map((name) => join(rollouts, name))
const plain = codexFiles.filter((file) => file.endsWith('.jsonl'))
const zst = codexFiles.filter((file) => file.endsWith('.zst'))
const spread = (list, n) =>
  Array.from({ length: n }, (_, i) => list[Math.floor((i * list.length) / n)])
const grown = [
  ...spread(claudeFiles, 10),
  ...spread(plain, 5),
  ...spread(zst, 5),
]
for (const [n, relative] of grown.entries()) {
  const file = take(relative)
  const at = (k) =>
    new Date(day + 9 * 3_600_000 + n * 60_000 + k * 5_000).toISOString()
  let rows
  if (file.includes('/.claude/')) {
    const last = JSON.parse(
      execFileSync('tail', ['-n', '1', file], { encoding: 'utf8' }),
    )
    const sessionId = basename(file, '.jsonl')
    let parent = last.uuid ?? null
    rows = []
    for (let k = 0; k < 6; k++) {
      const uuid = uuid4(random)
      const assistant = k % 2 === 1
      rows.push({
        parentUuid: parent,
        isSidechain: false,
        cwd: last.cwd ?? '/synthetic/backup-speed',
        sessionId,
        type: assistant ? 'assistant' : 'user',
        message: assistant
          ? {
              id: 'msg_next_' + n + '_' + k,
              type: 'message',
              role: 'assistant',
              model: 'claude-sonnet-4-5',
              content: [
                { type: 'text', text: 'Next-day answer ' + n + '.' + k },
              ],
            }
          : { role: 'user', content: 'Next-day question ' + n + '.' + k },
        uuid,
        timestamp: at(k),
      })
      parent = uuid
    }
  } else {
    // Continue the rollout in its own format: each turn opens with its settings,
    // and the screen's copy of the message only where the file already has it.
    // A different format would make PathKeep read the whole file anew.
    const stored = readFileSync(file)
    const written = file.endsWith('.zst') ? zstdDecompressSync(stored) : stored
    const screen = written.includes('"type":"user_message"')
    rows = []
    for (let k = 0; k < 3; k++) {
      const text = 'Next-day question ' + n + '.' + k
      rows.push(
        {
          timestamp: at(2 * k),
          type: 'turn_context',
          payload: { cwd: '/synthetic/backup-speed', model: 'gpt-5-codex' },
        },
        {
          timestamp: at(2 * k),
          type: 'response_item',
          payload: {
            type: 'message',
            role: 'user',
            content: [{ type: 'input_text', text }],
          },
        },
        ...(screen
          ? [
              {
                timestamp: at(2 * k),
                type: 'event_msg',
                payload: { type: 'user_message', message: text, images: [] },
              },
            ]
          : []),
        {
          timestamp: at(2 * k + 1),
          type: 'response_item',
          payload: {
            type: 'message',
            role: 'assistant',
            content: [
              { type: 'output_text', text: 'Next-day answer ' + n + '.' + k },
            ],
          },
        },
      )
    }
  }
  const bytes = Buffer.from(
    rows.map((row) => JSON.stringify(row) + '\n').join(''),
  )
  // A growing compressed rollout gets a new zstd frame, as the source bench writes it.
  appendFileSync(file, file.endsWith('.zst') ? zstdCompressSync(bytes) : bytes)
}

// Five new conversations and one with subagents, written by the E2E fixture's writers.
const ctx = createContext(
  join(root, 'agents'),
  day + 20 * 3_600_000,
  'everyday-next-day',
)
for (let i = 0; i < 5; i++) {
  const tool = i < 3 ? 'claude-code' : 'codex'
  const c = begin(
    ctx,
    'next-day-' + i,
    tool,
    'pathkeep',
    dayAt(ctx.today, 0, 9 + i, 0),
  )
  const turns = turnsFrom(TEMPLATES[i % TEMPLATES.length].turns, word(c))
  if (tool === 'codex') writeCodex(c, turns)
  else writeClaude(c, turns)
}
subagentScene(ctx)

// One Claude project folder deleted; its conversations stay in the archive.
const deleted = readdirSync(join(sources, projects))
  .sort()
  .filter(
    (dir) => !grown.some((file) => file.startsWith(join(projects, dir) + '/')),
  )
  .at(-1)

writeFileSync(
  join(root, 'next-day.json'),
  JSON.stringify({
    visits: visits.length,
    grown,
    newConversations: 5,
    subagentConversations: 1,
    deletedProject: deleted,
    removed: [join(projects, deleted)],
  }),
)
renameSync(root, out)
