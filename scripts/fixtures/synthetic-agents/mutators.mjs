/**
 * Responsibilities: changing a written fixture between two backups the way
 * the tools would: appended turns, a new conversation, a deleted one, an
 * unreadable root. Each mutator returns new facts and leaves the ones it was
 * given alone.
 * Not responsible for: the first write (generate.mjs).
 */

import {
  appendFileSync,
  chmodSync,
  readFileSync,
  rmSync,
  utimesSync,
} from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { zstdDecompressSync } from 'node:zlib'
import { FOLLOW_UPS, PI_MODELS, TEMPLATES, turnsFrom } from './bank.mjs'
import {
  dayAt,
  hex,
  iso,
  jsonl,
  later,
  newWord,
  pick,
  round,
  seeded,
  startOfDay,
  uuid4,
  zstd,
} from './basics.mjs'
import {
  begin,
  createContext,
  put,
  toolFacts,
  unreadWord,
  word,
} from './context.mjs'
import { claudeTurns, claudeUsage } from './formats/claude-code.mjs'
import { codexFile, codexTurns, writeCodex } from './formats/codex.mjs'
import { deepseekTurns } from './formats/deepseek.mjs'
import { piTurns } from './formats/pi.mjs'
import { WRITERS, agentConversation } from './generate.mjs'
import { AGENT_TOOLS, PROJECTS, ROOT_KEYS, TOOL_PROJECTS } from './projects.mjs'
import { claudeMessageId } from './scenes/search-scope.mjs'

/** The Claude Code version `changeAgentFormat` writes as. */
const NEWER_CLAUDE_VERSION = '2.2.0'

/** Rebuilds the writing context for a mutation from the facts. */
function reopen(agents) {
  const ctx = createContext(agents.home, agents.now, agents.seed)
  ctx.roots = agents.roots
  for (const root of ROOT_KEYS)
    ctx.files[root] = agents.tools[root].files.map(({ path: p, kind }) => ({
      path: p,
      kind,
    }))
  for (const c of [...agents.conversations, ...agents.removed])
    for (const value of [
      ...c.words,
      ...c.unreadWords,
      ...c.subagents.flatMap((s) => s.words),
    ])
      ctx.taken.add(value)
  for (const value of Object.values(agents.scenes).flatMap((scene) => [
    ...(scene.words ?? []),
    ...(scene.revertedWords ?? []),
  ]))
    ctx.taken.add(value)
  // The search-scope words that are in no conversation's `words`.
  for (const { words } of Object.values(agents.scenes.searchScope ?? {}))
    for (const value of Object.values(words).flat()) ctx.taken.add(value)
  return ctx
}

function settle(agents, ctx, conversations, removed = agents.removed) {
  const next = structuredClone(agents)
  next.conversations = conversations
  next.removed = removed
  for (const root of ROOT_KEYS)
    if (!agents.unreadable.includes(root))
      next.tools[root] = toolFacts(agents.roots[root], ctx.files[root])
  return next
}

/** Mutations happen late on the day before `now`, after every written record. */
function mutationTime(agents, after) {
  return Math.max(after + 60_000, dayAt(startOfDay(agents.now), 1, 23, 0))
}

const lines = (file) =>
  readFileSync(file, 'utf8')
    .split('\n')
    .filter((line) => line.trim())
    .map((line) => {
      try {
        return JSON.parse(line)
      } catch {
        return null
      }
    })
    .filter(Boolean)

/**
 * Appends `turns` follow-up turns (each with a new unique word) to the
 * conversation's current file, the way its tool would: Claude Code and pi
 * append lines, Codex appends to its current plain rollout, DeepSeek appends
 * a zstd frame. Returns the updated facts; `agents` is left unchanged.
 */
export function appendAgentTurns(agents, key, { turns = 1 } = {}) {
  const ctx = reopen(agents)
  const conversations = structuredClone(agents.conversations)
  const conversation = conversations.find((c) => c.key === key)
  if (!conversation) throw new Error(`no synthetic agent conversation ${key}`)
  const file = conversation.files.at(-1)
  const random = seeded(agents.seed, key, 'append', conversation.appendedTurns)
  const state = {
    at: mutationTime(agents, conversation.updatedAt),
    random,
    parent: null,
  }
  const added = Array.from({ length: turns }, (_, index) => {
    const value = newWord(ctx.taken, random)
    conversation.words.push(value)
    const [user, reply] =
      FOLLOW_UPS[(conversation.appendedTurns + index) % FOLLOW_UPS.length]
    return turnsFrom([[user, reply]], value)[0]
  })
  let out
  if (conversation.tool === 'claude-code') {
    const rows = lines(file)
    const last = rows.findLast((row) => row.uuid)
    state.parent = last?.uuid ?? null
    // A Cowork transcript keeps its own entrypoint and version.
    const base = {
      sessionId: conversation.nativeId,
      cwd: conversation.projectFolder,
      model: conversation.models.at(-1),
      entrypoint: last?.entrypoint,
      version: last?.version,
    }
    out = claudeTurns(base, added, state)
    appendFileSync(file, jsonl(out.rows))
  } else if (conversation.tool === 'codex') {
    if (file.endsWith('.zst'))
      throw new Error(
        `${key} is a compressed rollout; Codex writes to a plain one when a thread is resumed`,
      )
    const rows = lines(file)
    state.totals = {
      ...(rows.findLast((row) => row.payload?.type === 'token_count')?.payload
        .info.total_token_usage ?? {}),
    }
    const base = {
      thread: conversation.nativeId,
      cwd: conversation.projectFolder,
      model: conversation.models.at(-1),
    }
    out = codexTurns(base, added, state)
    appendFileSync(file, jsonl(out.rows))
  } else if (conversation.tool === 'pi') {
    const rows = lines(file)
    state.parent = rows.at(-1).id
    const model =
      PI_MODELS.find((m) => m.model === conversation.models.at(-1)) ??
      PI_MODELS[0]
    out = piTurns({ model }, added, state)
    appendFileSync(file, jsonl(out.rows))
  } else {
    const compressed = file.endsWith('.zstd')
    const bytes = readFileSync(file)
    const rows = (compressed ? zstdDecompressSync(bytes) : bytes)
      .toString('utf8')
      .split('\n')
      .filter(Boolean)
      .map((line) => JSON.parse(line))
    const events = rows.slice(1)
    state.seq = (events.at(-1)?.seq ?? -1) + 1
    state.turn = Math.max(0, ...events.map((event) => event.data?.turn ?? 0))
    const base = {
      id: conversation.nativeId,
      cwd: conversation.projectFolder,
      model: conversation.models.at(-1),
    }
    out = deepseekTurns(base, added, state)
    appendFileSync(file, compressed ? zstd(out.rows) : jsonl(out.rows))
  }
  utimesSync(file, state.at / 1000, state.at / 1000)
  conversation.userMessages += out.user
  conversation.assistantMessages += out.assistant
  for (const [field, value] of Object.entries(out.usage))
    conversation.usage[field] = round((conversation.usage[field] ?? 0) + value)
  conversation.updatedAt = state.at
  conversation.appendedTurns += turns
  return settle(agents, ctx, conversations)
}

/**
 * Adds an image pasted as `path` to a rollout's first prompt, in both copies
 * Codex writes: the one sent to the model holds the image between the labels
 * Codex puts around it (codex-rs/protocol/src/models.rs,
 * `local_image_open_tag_text_with_path`), the one the app shows names the
 * file.
 */
function pasteImage(rows, gone) {
  const sent = rows.find(
    (r) => r.type === 'response_item' && r.payload.role === 'user',
  )
  const shown = rows.find(
    (r) => r.type === 'event_msg' && r.payload.item?.type === 'UserMessage',
  )
  // As Codex writes a prompt whose images come first: the first reached the
  // model, so its bytes are in the conversation, and the temporary file
  // Codex saved it to is gone; Codex couldn't read the second when the
  // prompt was sent and says so where it would go. Each block is labelled,
  // as Codex does from 0.150.
  const sentImage = path.join(os.tmpdir(), 'codex-clipboard-sent.png')
  const images = [
    [
      'user.text',
      {
        type: 'input_text',
        text: `<image name=[Image #1] path="${sentImage}">`,
      },
    ],
    [
      'user.image',
      {
        type: 'input_image',
        // A 1×1 transparent PNG.
        image_url:
          'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=',
      },
    ],
    ['user.text', { type: 'input_text', text: '</image>' }],
    [
      'user.text',
      {
        type: 'input_text',
        text: `Codex could not read the local image at \`${gone}\`: No such file or directory (os error 2)`,
      },
    ],
  ]
  sent.payload.internal_chat_message_metadata_passthrough = {
    content_item_kinds: [
      ...images.map(([kind]) => kind),
      ...sent.payload.content.map(() => 'user.text'),
    ],
  }
  sent.payload.content.unshift(...images.map(([, block]) => block))
  shown.payload.item.content.unshift(
    { type: 'local_image', path: sentImage },
    { type: 'local_image', path: gone },
  )
}

/**
 * Writes a new conversation for `tool` late on the day before `now`, with a
 * unique word, as a tool does when a new session starts between two backups.
 * With `goneImage` (Codex only), its first prompt carries two pasted images:
 * one Codex sent the model, so the conversation holds it, and one pasted as
 * that path, which Codex couldn't read when the prompt was sent and which
 * is not there now. A relative path is read against the Codex folder, so
 * the second counts as gone rather than as outside the folders PathKeep
 * reads.
 */
export function addAgentConversation(
  agents,
  tool,
  { project, formatVersion, goneImage } = {},
) {
  if (!AGENT_TOOLS.includes(tool)) throw new Error(`unknown agent tool ${tool}`)
  // Only pi names its format version in each session file.
  if (formatVersion !== undefined && tool !== 'pi')
    throw new Error(`${tool} sessions carry no format version of their own`)
  if (goneImage !== undefined && tool !== 'codex')
    throw new Error('only Codex conversations are written with a gone image')
  const ctx = reopen(agents)
  const taken = new Set(
    [...agents.conversations, ...agents.removed].map((c) => c.key),
  )
  let index = 1
  while (taken.has(`${tool}-added-${index}`)) index += 1
  const key = `${tool}-added-${index}`
  const random = seeded(agents.seed, key)
  const chosen = project ?? pick(random, TOOL_PROJECTS[tool])
  const latest = Math.max(...agents.conversations.map((c) => c.updatedAt))
  const c = begin(ctx, key, tool, chosen, mutationTime(agents, latest), random)
  const { stacks } = PROJECTS[chosen]
  const fitting = TEMPLATES.filter((t) =>
    t.stacks.some((s) => stacks.includes(s)),
  )
  if (fitting.length === 0)
    throw new Error(`the conversation bank has nothing for ${chosen}`)
  const template = pick(random, fitting)
  if (goneImage !== undefined) {
    WRITERS.codex(c, turnsFrom(template.turns, word(c)), {
      edit: (rows) => pasteImage(rows, goneImage),
    })
    ctx.conversations.at(-1).goneImage = goneImage
  } else if (formatVersion === undefined) {
    WRITERS[tool](c, turnsFrom(template.turns, word(c)))
  } else {
    // A reader that does not know the format may not show its text.
    WRITERS[tool](c, turnsFrom(template.turns, unreadWord(c)), {
      version: formatVersion,
    })
    ctx.conversations.at(-1).formatVersion = formatVersion
  }
  return settle(agents, ctx, [
    ...structuredClone(agents.conversations),
    ...ctx.conversations,
  ])
}

/** What a newer Claude Code writes that no reader knows yet. */
function newerClaudeRecords(rows, conversation, state, unread) {
  const last = rows.findLast((row) => row.uuid)
  const envelope = (type, fields) => {
    later(state, 2, 20)
    const uuid = uuid4(state.random)
    const record = {
      parentUuid: state.parent,
      isSidechain: false,
      cwd: conversation.projectFolder,
      sessionId: conversation.nativeId,
      version: NEWER_CLAUDE_VERSION,
      entrypoint: last.entrypoint,
      type,
      ...fields,
      uuid,
      timestamp: iso(state.at),
    }
    state.parent = uuid
    return record
  }
  state.parent = last.uuid
  return [
    // A record type of its own.
    envelope('plan-snapshot', {
      plan: {
        title: 'Static routes for the tag pages',
        steps: [
          { text: `Check the build output for ${unread[0]}`, done: false },
          { text: 'Remove the old redirect table', done: false },
        ],
      },
    }),
    // A known record type whose only content block is of a new type.
    envelope('assistant', {
      message: {
        id: claudeMessageId(state.random),
        type: 'message',
        role: 'assistant',
        model: conversation.models.at(-1),
        content: [
          {
            type: 'artifact',
            id: `art_${hex(state.random, 16)}`,
            title: 'Route table',
            body: `| path | page |\n| /tags/:tag | TagPage |\n| /tags | TagIndex (${unread[1]}) |`,
          },
        ],
        usage: claudeUsage(state.random),
      },
    }),
  ]
}

/**
 * Appends to the two `formatChange` conversations what a newer Claude Code
 * and a newer Codex might write: records of a kind no reader knows yet
 * (Claude Code: a record type and, in an assistant record, a content block
 * type; Codex: a `response_item` type), then an ordinary turn. Their words
 * go in `unreadWords`, the turn's in `words`; each conversation gets
 * `newerRecords`, the lines (0-based) and types of what was added.
 */
export function changeAgentFormat(agents) {
  const ctx = reopen(agents)
  const conversations = structuredClone(agents.conversations)
  for (const key of Object.values(agents.scenes.formatChange)) {
    const conversation = conversations.find((c) => c.key === key)
    if (!conversation) throw new Error(`no synthetic agent conversation ${key}`)
    if (conversation.newerRecords)
      throw new Error(`${key} already has records of a newer format`)
    const [file] = conversation.files
    const random = seeded(agents.seed, key, 'format-change')
    const state = {
      at: mutationTime(agents, conversation.updatedAt),
      random,
      parent: null,
    }
    const claude = conversation.tool === 'claude-code'
    const unread = Array.from({ length: claude ? 2 : 1 }, () =>
      newWord(ctx.taken, random),
    )
    conversation.unreadWords.push(...unread)
    const value = newWord(ctx.taken, random)
    const [user, reply] =
      FOLLOW_UPS[conversation.appendedTurns % FOLLOW_UPS.length]
    const turn = turnsFrom([[user, reply]], value)
    const rows = lines(file)
    let added
    let out
    if (claude) {
      added = newerClaudeRecords(rows, conversation, state, unread)
      out = claudeTurns(
        {
          sessionId: conversation.nativeId,
          cwd: conversation.projectFolder,
          model: conversation.models.at(-1),
          version: NEWER_CLAUDE_VERSION,
        },
        turn,
        state,
      )
    } else {
      later(state, 2, 20)
      added = [
        {
          timestamp: iso(state.at),
          type: 'response_item',
          payload: {
            type: 'web_fetch_call',
            id: `wf_${hex(random, 24)}`,
            status: 'completed',
            url: 'https://status.example.net/incidents/2026-11',
            title: `Storage incident report (${unread[0]})`,
          },
        },
      ]
      state.totals = {
        ...(rows.findLast((row) => row.payload?.type === 'token_count')?.payload
          .info.total_token_usage ?? {}),
      }
      out = codexTurns(
        {
          thread: conversation.nativeId,
          cwd: conversation.projectFolder,
          model: conversation.models.at(-1),
        },
        turn,
        state,
      )
    }
    conversation.newerRecords = added.map((record, index) => ({
      line: rows.length + index,
      type: record.type === 'response_item' ? record.payload.type : record.type,
    }))
    appendFileSync(file, jsonl([...added, ...out.rows]))
    utimesSync(file, state.at / 1000, state.at / 1000)
    conversation.words.push(value)
    conversation.userMessages += out.user
    conversation.assistantMessages += out.assistant
    for (const [field, amount] of Object.entries(out.usage))
      conversation.usage[field] = round(
        (conversation.usage[field] ?? 0) + amount,
      )
    conversation.updatedAt = state.at
    conversation.appendedTurns += 1
  }
  return settle(agents, ctx, conversations)
}

/**
 * Writes one rollout of a Codex that changed its format altogether: every
 * record is of a kind no reader knows, and none says which thread it
 * belongs to. A word only its records hold goes in the facts with the file
 * (`unreadableFiles`); no conversation is added, because PathKeep can't
 * tell which one it would be.
 */
export function writeUnreadableAgentFile(agents) {
  const ctx = reopen(agents)
  const random = seeded(agents.seed, 'unreadable-file')
  const state = { at: mutationTime(agents, agents.now - 86_400_000), random }
  const value = newWord(ctx.taken, random)
  const file = codexFile(ctx, state.at, `t2-${hex(random, 16)}`)
  const rows = [
    {
      at: iso(state.at),
      kind: 'thread.opened',
      body: { schema: 'rollout/2', model: 'gpt-6.4' },
    },
    {
      at: iso(later(state, 2, 20)),
      kind: 'turn.input',
      body: { parts: [{ say: `Plan the archive storage move (${value})` }] },
    },
    {
      at: iso(later(state, 5, 60)),
      kind: 'turn.output',
      body: { parts: [{ say: 'Start with the read-only snapshot.' }] },
    },
  ]
  put(ctx, 'codex', 'conversation', file, jsonl(rows), state.at)
  const next = settle(agents, ctx, structuredClone(agents.conversations))
  next.unreadableFiles = [
    ...(agents.unreadableFiles ?? []),
    { tool: 'codex', file, word: value },
  ]
  return next
}

/**
 * Deletes the conversation's files, as its tool does when the person deletes
 * it (Claude Code also drops the session's folder of subagents and tool
 * outputs; DeepSeek the session folder with every generation).
 */
export function deleteAgentConversation(agents, key) {
  const ctx = reopen(agents)
  const conversation = agentConversation(agents, key)
  const gone = [
    ...conversation.files,
    // A Claude Code subagent goes with the session's folder; a Codex
    // subagent's rollout is a file of its own and stays.
    ...conversation.subagents
      .filter((s) => s.metaFile)
      .flatMap((s) => [s.file, s.metaFile]),
  ]
  for (const file of conversation.files) rmSync(file, { force: true })
  if (conversation.root === 'claude-desktop') {
    // The desktop app removes a Cowork task's card and its whole folder.
    const body = conversation.files[0].split(`${path.sep}.claude${path.sep}`)[0]
    for (const entry of ctx.files['claude-desktop'])
      if (
        entry.path === `${body}.json` ||
        entry.path.startsWith(`${body}${path.sep}`)
      )
        gone.push(entry.path)
    rmSync(`${body}.json`, { force: true })
    rmSync(body, { recursive: true, force: true })
  } else if (conversation.tool === 'claude-code') {
    const folder = conversation.files[0].replace(/\.jsonl$/, '')
    for (const entry of ctx.files['claude-code'])
      if (entry.path.startsWith(`${folder}${path.sep}`)) gone.push(entry.path)
    rmSync(folder, { recursive: true, force: true })
  }
  if (conversation.tool === 'deepseek')
    rmSync(path.dirname(conversation.files[0]), {
      recursive: true,
      force: true,
    })
  ctx.files[conversation.root] = ctx.files[conversation.root].filter(
    (entry) => !gone.includes(entry.path),
  )
  return settle(
    agents,
    ctx,
    structuredClone(agents.conversations.filter((c) => c.key !== key)),
    [...structuredClone(agents.removed), structuredClone(conversation)],
  )
}

/**
 * Takes away (or gives back) every permission on one root folder (a tool's,
 * or `claude-desktop`), so a backup cannot read it. POSIX only: on Windows `chmod` only sets the
 * read-only attribute, which does not stop reads (a test there would need an
 * ACL that denies the user), and for root nothing is denied at all.
 */
export function setAgentToolReadable(agents, root, readable) {
  if (process.platform === 'win32')
    throw new Error(
      'setAgentToolReadable needs POSIX permissions; Windows chmod does not stop reads',
    )
  if (process.getuid?.() === 0)
    throw new Error('setAgentToolReadable cannot deny anything to root')
  if (!(root in agents.roots)) throw new Error(`unknown root ${root}`)
  chmodSync(agents.roots[root], readable ? 0o755 : 0o000)
  const next = structuredClone(agents)
  next.unreadable = readable
    ? agents.unreadable.filter((r) => r !== root)
    : [...new Set([...agents.unreadable, root])]
  return next
}

/** Shell calls in the giant conversation; their outputs make up its size. */
const GIANT_CALLS = 34
/** Bytes of log per call: 34 of them pass the reader's 32 MiB replay limit. */
const GIANT_OUTPUT = 1024 * 1024

/** About `GIANT_OUTPUT` bytes of an export job's log, `word` in its middle. */
function exportLog(file, word) {
  const lines = []
  let size = 0
  for (let n = 1; size < GIANT_OUTPUT; n += 1) {
    // About 150 KB in: within the 256 KiB the reader shows of one output.
    const line =
      n === 2000 && word
        ? `2026-03-02T01:14:07Z WARN export: batch ${n} skipped rows with a null region (${word})`
        : `2026-03-02T01:${String(Math.floor(n / 600) % 60).padStart(2, '0')}:${String(n % 60).padStart(2, '0')}Z INFO export: ${file} batch ${n} wrote ${(n * 37) % 5000} rows`
    lines.push(line)
    size += line.length + 1
  }
  return lines.join('\n')
}

/**
 * Writes a Codex conversation whose rollout is one zstd frame of more than
 * 32 MiB once decoded, the way Codex compresses a rollout: what the reader
 * no longer replays from the backup but reads from pages built when it was
 * backed up. One prompt, the permissions and AGENTS.md text Codex puts in
 * first, reasoning in two sections with its encrypted content, ${GIANT_CALLS} shell calls
 * that each print about 1 MiB of log, and a reply. A word of its own sits
 * in the prompt, the reply, the reasoning, the AGENTS.md text and one
 * call's output (`scenes.giantFrame`); the prompt's and the reply's are in
 * the conversation's `words`. Returns the updated facts.
 */
export function addGiantCodexConversation(agents) {
  const key = 'codex-giant-frame'
  if ([...agents.conversations, ...agents.removed].some((c) => c.key === key))
    throw new Error('the fixture already has the giant Codex conversation')
  const ctx = reopen(agents)
  const random = seeded(agents.seed, key)
  const project = pick(random, TOOL_PROJECTS.codex)
  const latest = Math.max(...agents.conversations.map((c) => c.updatedAt))
  const c = begin(
    ctx,
    key,
    'codex',
    project,
    mutationTime(agents, latest),
    random,
  )
  const prompt = word(c)
  const reply = word(c)
  const thinking = newWord(ctx.taken, random)
  const toolOutput = newWord(ctx.taken, random)
  const injected = newWord(ctx.taken, random)
  const found = 20
  const steps = []
  for (let n = 1; n <= GIANT_CALLS; n += 1) {
    const file = `logs/export-${n}.log`
    steps.push({
      tool: 'run',
      arg: `cat ${file}`,
      out: exportLog(file, n === found ? toolOutput : null),
    })
  }
  const edit = {
    file: 'notes/export-skips.md',
    lines: [
      '# Export skips',
      '',
      'Batch 2000 of export 20 drops rows whose region is null.',
    ],
  }
  steps.push(
    {
      tool: 'write',
      arg: edit.file,
      content: edit.lines.join('\n'),
      out: `Success. Updated the following files:\nA ${edit.file}`,
    },
    {
      text: `Batch 2000 of export 20 drops every row whose region is null; the job skips them instead of failing (${reply}).`,
    },
  )
  const turns = [
    {
      user: `The nightly export writes fewer rows than the table holds. Read the export logs and tell me where they go (${prompt}).`,
      steps,
    },
  ]
  writeCodex(c, turns, {
    compressed: true,
    edit: (rows) => {
      const [meta] = rows
      const item = (role, text) => ({
        timestamp: meta.timestamp,
        type: 'response_item',
        payload: {
          type: 'message',
          role,
          content: [{ type: 'input_text', text }],
        },
      })
      // The reader hides the developer item; the AGENTS.md user item shows,
      // folded. (It also titles the conversation until prompts come from
      // the classifier, step C.)
      rows.splice(
        1,
        0,
        item(
          'developer',
          '<permissions instructions>\nFilesystem sandboxing defines which files can be read or written. The sandbox is workspace-write.\n</permissions instructions>',
        ),
        item(
          'user',
          `# AGENTS.md instructions for ${meta.payload.cwd}\n\n<INSTRUCTIONS>\nNever drop rows silently; log every skipped batch (${injected}).\n</INSTRUCTIONS>`,
        ),
      )
      const call = rows.findIndex(
        (row) => row.payload?.type === 'function_call',
      )
      // Codex writes a summary in sections, and an event for each.
      const sections = [
        "**Reading the export logs**\n\nThe row counts differ from the table's, so some batch is skipped.",
        `**Finding the skipped batch**\n\nThe logs should say which batch and why (${thinking}).`,
      ]
      const at = rows[call].timestamp
      rows.splice(
        call,
        0,
        {
          timestamp: at,
          type: 'response_item',
          payload: {
            type: 'reasoning',
            summary: sections.map((text) => ({ type: 'summary_text', text })),
            content: null,
            encrypted_content: `gAAAAA${Buffer.from(hex(random, 360), 'hex').toString('base64')}`,
          },
        },
        ...sections.map((text) => ({
          timestamp: at,
          type: 'event_msg',
          payload: { type: 'agent_reasoning', text },
        })),
      )
    },
  })
  const next = settle(agents, ctx, [
    ...structuredClone(agents.conversations),
    ...ctx.conversations,
  ])
  next.scenes.giantFrame = {
    conversation: key,
    calls: GIANT_CALLS + 1,
    logs: GIANT_CALLS,
    edit,
    words: [prompt, reply, thinking, toolOutput, injected],
    prompt,
    reply,
    thinking,
    toolOutput,
    toolOutputCall: found,
    injected,
  }
  return next
}
