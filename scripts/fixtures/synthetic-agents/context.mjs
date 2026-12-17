/**
 * Responsibilities: the writing context and the conversation builder. Files
 * are written and dated here, counts, models and words are collected here,
 * and each tool's file facts (paths, bytes, dates) are read back from disk.
 * Not responsible for: any tool's record format or folder naming.
 */

import { mkdirSync, statSync, utimesSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { newWord, round, seeded, startOfDay } from './basics.mjs'
import { ROOTS, ROOT_KEYS, projectFolder } from './projects.mjs'

export function createContext(home, now, seed, presentable = false) {
  return {
    home,
    now,
    seed,
    presentable,
    today: startOfDay(now),
    taken: new Set(),
    // Presentable data's words, each with the conversation it belongs to.
    naturals: new Map(),
    roots: Object.fromEntries(
      ROOT_KEYS.map((root) => [root, path.join(home, ROOTS[root])]),
    ),
    files: Object.fromEntries(ROOT_KEYS.map((root) => [root, []])),
    conversations: [],
  }
}

/** Writes a file under a root, dated by its last record, and lists it in the facts. */
export function put(ctx, root, kind, file, bytes, at) {
  mkdirSync(path.dirname(file), { recursive: true })
  writeFileSync(file, bytes)
  utimesSync(file, at / 1000, at / 1000)
  if (!ctx.files[root].some((entry) => entry.path === file))
    ctx.files[root].push({ path: file, kind })
}

/**
 * A conversation being written: its own random stream, clock and counts.
 * It runs in `project`'s folder, or, with `project` null, in a folder the
 * scene sets as `cwd` itself (a Cowork session's `outputs` folder).
 */
export function begin(
  ctx,
  key,
  tool,
  project,
  start,
  random = seeded(ctx.seed, key),
) {
  return {
    ctx,
    key,
    tool,
    // The root its files go under; a Cowork task changes it to `claude-desktop`.
    root: tool,
    cwd: project === null ? null : projectFolder(ctx.home, project),
    random,
    start,
    state: { at: start, random, parent: null },
    words: [],
    unreadWords: [],
    files: [],
    subagents: [],
    firstUserMessage: null,
    user: 0,
    assistant: 0,
    models: new Set(),
    usage: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 },
  }
}

/**
 * A word for conversation `owner` that no other conversation uses, so
 * search finds it in one place: a made-up one, or with presentable data
 * `natural`, a real word the text around it reads well with. `natural`
 * null is a spot where presentable data has no word, as the text there is
 * what the tool writes in every conversation. The made-up word is drawn
 * either way, so the rest of the conversation's random stream stays the
 * same.
 */
export function findable(ctx, owner, random, natural) {
  const value = newWord(ctx.taken, random)
  if (!ctx.presentable) return value
  if (natural === null) return null
  if (!natural) throw new Error(`${owner} has a word with no presentable one`)
  const key = natural.toLowerCase()
  if (ctx.naturals.has(key))
    throw new Error(
      `${owner} and ${ctx.naturals.get(key)} both use "${natural}"`,
    )
  ctx.naturals.set(key, owner)
  return natural
}

export const word = (c, natural) => {
  const value = findable(c.ctx, c.key, c.random, natural)
  if (value !== null) c.words.push(value)
  return value
}

export const unreadWord = (c, natural) => {
  const value = findable(c.ctx, c.key, c.random, natural)
  if (value !== null) c.unreadWords.push(value)
  return value
}

/**
 * The made-up word `value` marked onto the end of a sentence, between
 * `open` and `close` (` (value)` unless told); presentable data leaves the
 * mark out, as the sentence already holds that conversation's real word.
 */
export const mark = (c, value, [open, close] = [' (', ')']) =>
  c.ctx.presentable ? '' : `${open}${value}${close}`

/** Adds what a batch of rendered turns holds to the conversation's counts. */
export function count(c, rendered) {
  c.firstUserMessage ??= rendered.firstUserMessage
  c.user += rendered.user
  c.assistant += rendered.assistant
  for (const model of rendered.models) c.models.add(model)
  for (const [field, value] of Object.entries(rendered.usage))
    c.usage[field] = round((c.usage[field] ?? 0) + value)
}

export function finish(c, nativeId, title = null) {
  c.ctx.conversations.push({
    key: c.key,
    tool: c.tool,
    root: c.root,
    nativeId,
    projectFolder: c.cwd,
    files: c.files,
    firstUserMessage: c.firstUserMessage,
    title: title ?? c.firstUserMessage,
    userMessages: c.user,
    assistantMessages: c.assistant,
    models: [...c.models],
    subagents: c.subagents,
    words: c.words,
    unreadWords: c.unreadWords,
    startedAt: c.start,
    updatedAt: c.state.at,
    usage: c.usage,
    appendedTurns: 0,
  })
}

export function rendered(models) {
  return {
    rows: [],
    firstUserMessage: null,
    user: 0,
    assistant: 0,
    models,
    usage: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 },
  }
}

export function toolFacts(root, files) {
  const listed = files
    .map((entry) => {
      try {
        const stats = statSync(entry.path)
        return {
          ...entry,
          bytes: stats.size,
          modifiedAt: Math.round(stats.mtimeMs),
        }
      } catch {
        return null
      }
    })
    .filter(Boolean)
  return {
    root,
    conversationFiles: listed
      .filter((f) => f.kind === 'conversation')
      .map((f) => f.path),
    subagentFiles: listed
      .filter((f) => f.kind === 'subagent')
      .map((f) => f.path),
    files: listed,
    totalBytes: listed.reduce((sum, f) => sum + f.bytes, 0),
    earliestFileDate: Math.min(...listed.map((f) => f.modifiedAt)),
  }
}
