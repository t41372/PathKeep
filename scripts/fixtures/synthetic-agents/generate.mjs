/**
 * Responsibilities: writing the whole fixture in a fixed order (projects,
 * scenes, background conversations) and returning the facts; for
 * presentable data, checking that each real word stays in one conversation.
 * Not responsible for: changing the fixture afterwards (mutators.mjs).
 */

import { mkdirSync, readFileSync, realpathSync } from 'node:fs'
import path from 'node:path'
import { zstdDecompressSync } from 'node:zlib'
import { TEMPLATES, turnsFrom } from './bank.mjs'
import { DAYS, between, dayAt, pick, seeded } from './basics.mjs'
import { begin, createContext, toolFacts, word } from './context.mjs'
import { writeClaude } from './formats/claude-code.mjs'
import { writeCodex } from './formats/codex.mjs'
import { writeDeepseek } from './formats/deepseek.mjs'
import { writePi } from './formats/pi.mjs'
import {
  AGENT_TOOLS,
  PROJECTS,
  ROOT_KEYS,
  TOOL_PROJECTS,
  writeProjects,
} from './projects.mjs'
import {
  attachmentScene,
  customTitleScene,
  emptyFileScene,
  largeScene,
  missingFolderScene,
  subagentScene,
  unknownEventsScene,
} from './scenes/claude-code.mjs'
import { claudeDesktopScene } from './scenes/claude-desktop.mjs'
import {
  codexArchivedScene,
  codexDesktopTasksScene,
  codexResumedScene,
  malformedScene,
} from './scenes/codex.mjs'
import {
  deepseekCurrentScene,
  deepseekPlainScene,
  newerVersionScene,
} from './scenes/deepseek.mjs'
import { copiesScene } from './scenes/copies.mjs'
import { coworkScene } from './scenes/cowork.mjs'
import { branchScene, failedEditScene, piUsageScene } from './scenes/pi.mjs'
import { pricingScene } from './scenes/pricing.mjs'
import { formatChangeScene, searchScopeScene } from './scenes/search-scope.mjs'
import { searchWordsScene } from './scenes/search-words.mjs'
import { subagentTimeScene } from './scenes/subagent-time.mjs'
import { turnsAndPresenceScene } from './scenes/turns-and-presence.mjs'
import {
  claudeCliLoopsScene,
  claudeDesktopWakesScene,
} from './scenes/work-stretches.mjs'

/** Background conversations per tool; with the scenes, 88 in all. */
const BACKGROUND = { 'claude-code': 11, codex: 9, pi: 9, deepseek: 7 }

export const WRITERS = {
  'claude-code': writeClaude,
  codex: writeCodex,
  pi: writePi,
  deepseek: writeDeepseek,
}

/** `text`'s first clause, as a DeepSeek session's name. */
function clause(text) {
  const first = text.split(/[.?。，,？]/)[0]
  // A name the person typed ends at a word.
  return first.length <= 48 ? first : first.slice(0, 48).replace(/\s+\S*$/, '')
}

function background(ctx, tool) {
  for (let index = 1; index <= BACKGROUND[tool]; index += 1) {
    const key = `${tool}-${String(index).padStart(2, '0')}`
    const random = seeded(ctx.seed, key)
    const project = pick(random, TOOL_PROJECTS[tool])
    const { stacks } = PROJECTS[project]
    const template = pick(
      random,
      TEMPLATES.filter((t) => t.stacks.some((s) => stacks.includes(s))),
    )
    const start = dayAt(
      ctx.today,
      between(random, 1, DAYS),
      between(random, 9, 19),
      between(random, 0, 59),
    )
    const c = begin(ctx, key, tool, project, start, random)
    const turns = turnsFrom(template.turns, word(c))
    // Half of the DeepSeek sessions carry a name the person gave them.
    const title =
      tool === 'deepseek' && random() < 0.5
        ? turns[0].user.split(/[.?。，,？]/)[0].slice(0, 48)
        : undefined
    WRITERS[tool](c, turns, { title })
  }
}

/** Presentable data's background: each template where it places it. */
function presentableBackground(ctx) {
  const written = Object.fromEntries(AGENT_TOOLS.map((tool) => [tool, 0]))
  for (const template of TEMPLATES)
    for (const { tool, project, word: natural } of template.presentable ?? []) {
      written[tool] += 1
      const key = `${tool}-${String(written[tool]).padStart(2, '0')}`
      const random = seeded(ctx.seed, key)
      const start = dayAt(
        ctx.today,
        between(random, 1, DAYS),
        between(random, 9, 19),
        between(random, 0, 59),
      )
      const c = begin(ctx, key, tool, project, start, random)
      const turns = turnsFrom(template.turns, word(c, natural))
      const title =
        tool === 'deepseek' && random() < 0.5
          ? clause(turns[0].user)
          : undefined
      WRITERS[tool](c, turns, { title })
    }
}

/** A conversation's files, as text; DeepSeek and archived Codex files are zstd. */
function textOf(conversation) {
  return [...conversation.files, ...conversation.subagents.map((s) => s.file)]
    .map((file) => {
      const bytes = readFileSync(file)
      const zstd = bytes.length >= 4 && bytes.readUInt32LE(0) === 0xfd2fb528
      return (zstd ? zstdDecompressSync(bytes) : bytes).toString()
    })
    .join('\n')
    .toLowerCase()
}

/**
 * Check values within a single native record. Omit JSON keys such as
 * cache_creation and output_tokens. Keep unspaced expressions together
 * and allow punctuation between their CJK characters.
 */
function recordText(line) {
  return line
    .replace(/"[^"]*"\s*:/gu, ' ')
    .normalize('NFKC')
    .replace(/_/gu, '')
}

function unitPattern(unit) {
  const words =
    unit
      .normalize('NFKC')
      .replace(/_/gu, '')
      .match(/[\p{L}\p{N}]+/gu) ?? []
  const gap = '[^\\p{L}\\p{N}]'
  const pieces = words.map((word) =>
    /^[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]+$/u.test(
      word,
    )
      ? [...word].join(gap + '*')
      : word,
  )
  return new RegExp(pieces.join(gap + '+'), 'u')
}

/**
 * A made-up word is in one conversation because nothing else could say it;
 * a real word could turn up anywhere, and search would then find it in two
 * places. So each must be in its own conversation's files and in no record
 * of another's. The start of a word counts, as it does in search: a phrase
 * with "folder" also meets the "folders" in a Mac's temp path.
 */
function checkNaturals(ctx) {
  const texts = ctx.conversations.map((c) => {
    const text = textOf(c)
    return { key: c.key, text, records: text.split('\n').map(recordText) }
  })
  const own = new Map(texts.map((t) => [t.key, t.text]))
  const problems = []
  for (const [natural, owner] of ctx.naturals) {
    if (!own.get(owner).includes(natural))
      problems.push(`${owner} never says "${natural}"`)
    const units = natural.split(/\s+/u).map(unitPattern)
    const others = texts
      .filter(
        (t) =>
          t.key !== owner &&
          (t.text.includes(natural) ||
            t.records.some((record) =>
              units.every((unit) => unit.test(record)),
            )),
      )
      .map((t) => t.key)
    if (others.length > 0)
      problems.push(`"${natural}" of ${owner} is also in ${others.join(', ')}`)
  }
  if (problems.length > 0)
    throw new Error(
      `Presentable words that search would not find in one place: ${problems.join('; ')}`,
    )
}

/**
 * Writes the four tools' folders, the Claude desktop app's folder and the
 * project folders under `home` (created if missing; its real path is used,
 * as the tools record it).
 *
 * `presentable` writes data for pictures people will look at, such as the
 * landing page's demo: real words where default data has made-up ones,
 * each template once, and none of the scenes that exist to try what the
 * app notes on the Backup page or asks the person to look at.
 */
export function writeSyntheticAgents(
  home,
  { now = Date.now(), seed = 11, presentable = false } = {},
) {
  mkdirSync(home, { recursive: true })
  const ctx = createContext(realpathSync(home), now, seed, presentable)
  // Scenes that try what the app notes on the Backup page (a format it
  // reads only in part or not yet, a cut-off line, a record it doesn't
  // know, an empty file) stay out of presentable data: someone looking at
  // the demo would take them for something wrong.
  const testsOnly = (write) => (presentable ? {} : write())
  const projects = writeProjects(ctx)
  const scenes = {
    subagents: subagentScene(ctx),
    branch: branchScene(ctx),
    codexResumed: codexResumedScene(ctx),
    codexArchived: codexArchivedScene(ctx),
    piUsage: piUsageScene(ctx),
    deepseekCurrent: deepseekCurrentScene(ctx),
    ...testsOnly(() => ({ deepseekPlain: deepseekPlainScene(ctx) })),
    large: largeScene(ctx),
    attachments: attachmentScene(ctx),
    ...testsOnly(() => ({
      unknownEvents: unknownEventsScene(ctx),
      malformed: malformedScene(ctx),
      emptyFile: emptyFileScene(ctx),
      newerVersion: newerVersionScene(ctx),
    })),
    git: { repository: 'pathkeep', worktree: 'pathkeep-search' },
    missingFolder: missingFolderScene(ctx),
    customTitle: customTitleScene(ctx),
  }
  if (presentable) presentableBackground(ctx)
  else for (const tool of AGENT_TOOLS) background(ctx, tool)
  // Last, so nothing written before it depends on it.
  scenes.claudeDesktop = claudeDesktopScene(ctx)
  // Words are drawn from one shared set, so scenes added later go after
  // everything else and leave the earlier files as they were.
  scenes.searchScope = searchScopeScene(ctx)
  scenes.formatChange = formatChangeScene(ctx)
  scenes.codexDesktopTasks = codexDesktopTasksScene(ctx)
  // Its follow-up comes from a prompt source the app doesn't know yet.
  if (!presentable) scenes.claudeDesktopWakes = claudeDesktopWakesScene(ctx)
  scenes.claudeCliLoops = claudeCliLoopsScene(ctx)
  scenes.copies = copiesScene(ctx)
  scenes.pricing = pricingScene(ctx)
  // The Cowork sessions go into the account's folder the Claude desktop
  // app's scene made.
  const workspace = path.dirname(scenes.claudeDesktop.cowork.body)
  scenes.turnsAndPresence = turnsAndPresenceScene(ctx, workspace)
  scenes.cowork = coworkScene(ctx, workspace)
  scenes.subagentTime = subagentTimeScene(ctx)
  scenes.failedEdit = failedEditScene(ctx)
  if (!presentable) scenes.searchWords = searchWordsScene(ctx)
  ctx.conversations.sort(
    (a, b) => a.startedAt - b.startedAt || a.key.localeCompare(b.key),
  )
  if (presentable) checkNaturals(ctx)
  return {
    home: ctx.home,
    now,
    seed,
    roots: ctx.roots,
    tools: Object.fromEntries(
      ROOT_KEYS.map((root) => [
        root,
        toolFacts(ctx.roots[root], ctx.files[root]),
      ]),
    ),
    projects,
    conversations: ctx.conversations,
    removed: [],
    unreadable: [],
    scenes,
  }
}

/** The conversation with this fixture key; throws if there is none. */
export function agentConversation(agents, key) {
  const found = agents.conversations.find((c) => c.key === key)
  if (!found) throw new Error(`no synthetic agent conversation ${key}`)
  return found
}
