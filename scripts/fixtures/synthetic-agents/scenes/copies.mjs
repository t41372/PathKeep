/**
 * Responsibilities: conversations that hold copies of earlier records, all
 * in one project: a Codex Desktop thread, a fork of it and a subagent it
 * started; a Claude Code transcript that a resumed session wrote part of
 * again; a pi session and a fork of it. Each states what it should count
 * as its own, worked out from what it wrote: the copies count once, where
 * they were first written.
 * Not responsible for: the tools' formats (formats/*) or prices
 * (prices.mjs).
 */

import { PI_MODELS } from '../bank.mjs'
import { dayAt, iso, jsonl, seeded, uuid4, uuid7 } from '../basics.mjs'
import { begin, count, findable, finish, mark, put, word } from '../context.mjs'
import {
  conversationTotals,
  familyTotals,
  lengthMs,
  projectTotals,
  span,
} from '../expected.mjs'
import { claudeMainFile, claudeTimeline } from '../formats/claude-code.mjs'
import {
  codexDesktopTask,
  codexFile,
  codexMeta,
  writeCodexRollout,
} from '../formats/codex.mjs'
import { PI_FORMAT, piFile, piHeader, piTimeline } from '../formats/pi.mjs'
import { claudeResponse, codexResponse, piReply } from '../prices.mjs'

const PROJECT = 'recipe-box'
const CODEX_MODEL = 'gpt-6.2-sol'
const added = (file) => `Success. Updated the following files:\nA ${file}\n`

/** A Codex task's one turn, whose time Codex recorded on its end record. */
const recordedTask = (task) =>
  span(task.startedAt, task.startedAt + task.end.at * 1000)

/** The usage Codex wrote at the end of a task (`last_token_usage`). */
const lastUsage = (out) =>
  out.rows.find((row) => row.payload.type === 'token_count').payload.info
    .last_token_usage

/** A copy of a Codex record written again at `at` into `thread`. */
function restamped(row, at, thread) {
  const copy = structuredClone(row)
  copy.timestamp = iso(at)
  if (copy.payload?.type === 'item_completed') {
    copy.payload.thread_id = thread
    copy.payload.completed_at_ms = at
  }
  return copy
}

/**
 * Codex: a Codex Desktop thread of two tasks days apart, a fork of it made
 * between them, and a subagent the second task started.
 *
 * The fork's rollout starts as Codex writes a fork from 0.165 on: its
 * header names the thread it came from (`forked_from_id`), then the
 * origin's first task follows again, every record restamped within two
 * seconds after the header, with its ids, the task's own times on its
 * start and end records, and the origin's running token totals. Then the
 * fork's own task, whose token totals go on from the origin's.
 *
 * The subagent's header names its parent thread and where its own records
 * start (`subagent_history_start_ordinal`): before that ordinal is the
 * history it was handed, a summary and the origin's first exchange, at the
 * subagent's start time. Its own task runs inside the second task, so the
 * thread's time by the clock is its own, and its Agent-hours add the
 * subagent's.
 *
 * Nothing made-up is in the records that get copied, so each word is in
 * one conversation only.
 */
function codexCopies(ctx) {
  const c = begin(
    ctx,
    'codex-copy-origin',
    'codex',
    PROJECT,
    dayAt(ctx.today, 66, 10, 0),
  )
  const w = word(c, 'shopping')
  const thread = uuid7(c.random, c.start)
  const base = { thread, cwd: c.cwd, model: CODEX_MODEL, desktop: true }
  c.state.totals = {}
  const first = {
    startedAt: c.start,
    context: true,
    events: [
      { at: 0, prompt: 'Which recipes in recipes/ use buttermilk?' },
      {
        at: 12,
        shell: 'rg -l buttermilk recipes',
        output:
          'recipes/pancakes.md\nrecipes/soda-bread.md\nrecipes/ranch.md\n',
        took: 1,
      },
      {
        at: 150,
        say: 'Three recipes use buttermilk: pancakes, soda bread and ranch dressing.',
        final: true,
      },
    ],
    end: { at: 150 },
  }
  const second = {
    startedAt: dayAt(ctx.today, 62, 11, 0),
    settings: [-3],
    context: true,
    events: [
      {
        at: 0,
        prompt: `Add a shopping list for the buttermilk recipes${mark(c, w)}.`,
      },
      {
        at: 20,
        shell: 'ls recipes',
        output: 'pancakes.md\nranch.md\nsoda-bread.md\n',
        took: 1,
      },
      {
        at: 140,
        patch: 'shopping-list.md',
        lines: ['# Shopping list', '', '- buttermilk, 1 l', '- chives'],
        output: added('shopping-list.md'),
        took: 1,
      },
      {
        at: 230,
        say: 'shopping-list.md lists what the three buttermilk recipes need. A helper is checking it against the pantry.',
        final: true,
      },
    ],
    end: { at: 230 },
  }
  const firstOut = codexDesktopTask(base, first, c.state)
  const atFork = structuredClone(c.state.totals)
  const secondOut = codexDesktopTask(base, second, c.state)
  for (const out of [firstOut, secondOut]) count(c, out)
  const originFile = codexFile(ctx, c.start, thread)
  writeCodexRollout(c, originFile, [
    codexMeta(base, c.start),
    ...firstOut.rows,
    ...secondOut.rows,
  ])

  // The subagent, a minute into the second task.
  const childStart = second.startedAt + 60_000
  const childRandom = seeded(ctx.seed, 'codex-copy-subagent')
  const childThread = uuid7(childRandom, childStart)
  const childBase = { ...base, thread: childThread }
  const childState = { at: childStart, random: childRandom, totals: {} }
  const childWord = findable(ctx, c.key, childRandom, 'pantry')
  const handed = [
    {
      timestamp: iso(childStart),
      type: 'compacted',
      payload: {
        message:
          'The person asked which recipes use buttermilk: pancakes, soda bread and ranch dressing.',
      },
    },
    ...firstOut.rows
      .filter(
        (row) =>
          (row.type === 'response_item' &&
            row.payload.type === 'message' &&
            row.payload.role === 'user' &&
            !row.payload.content[0].text.startsWith('<')) ||
          row.payload.item?.type === 'UserMessage' ||
          row.payload.item?.type === 'AgentMessage',
      )
      .map((row) => restamped(row, childStart, childThread)),
  ]
  const childTask = {
    startedAt: childStart + 1000,
    settings: [-1],
    events: [
      {
        at: 0,
        prompt: `Check shopping-list.md against pantry.md and say what is already at home${mark(c, childWord)}.`,
      },
      {
        at: 9,
        shell: 'cat pantry.md',
        output: 'flour\nbaking soda\nsalt\nbutter\n',
        took: 1,
      },
      {
        at: 70,
        say: 'Flour, baking soda, salt and butter are at home; buttermilk and chives need buying.',
        final: true,
      },
    ],
    end: { at: 70 },
  }
  const childOut = codexDesktopTask(childBase, childTask, childState)
  const childFile = codexFile(ctx, childStart, childThread)
  const childRows = [
    codexMeta(childBase, childStart, {
      parent_thread_id: thread,
      subagent_history_start_ordinal: 1 + handed.length,
    }),
    ...handed,
    ...childOut.rows,
  ]
  put(ctx, 'codex', 'conversation', childFile, jsonl(childRows), childState.at)
  const firstMessage = first.events[0].prompt
  c.subagents.push({
    agentId: childThread,
    file: childFile,
    title: firstMessage,
    firstUserMessage: firstMessage,
    userMessages: childOut.user,
    assistantMessages: childOut.assistant,
    models: [CODEX_MODEL],
    words: [childWord],
  })
  finish(c, thread)

  // The fork, between the two tasks.
  const forkStart = dayAt(ctx.today, 64, 15, 20)
  const f = begin(ctx, 'codex-copy-fork', 'codex', PROJECT, forkStart)
  const fw = word(f, 'halve')
  const forkThread = uuid7(f.random, forkStart)
  const forkBase = { ...base, thread: forkThread }
  const burst = firstOut.rows.map((row, index) =>
    restamped(row, forkStart + 100 * (index + 1), forkThread),
  )
  if (forkStart + 100 * burst.length > forkStart + 5000)
    throw new Error('the fork’s copy takes longer than Codex writes one')
  f.state.totals = structuredClone(atFork)
  const own = {
    startedAt: forkStart + 240_000,
    settings: [-2],
    context: true,
    events: [
      {
        at: 0,
        prompt: `Halve the pancake recipe for two people${mark(f, fw)}.`,
      },
      {
        at: 15,
        shell: "sed -n '1,30p' recipes/pancakes.md",
        output:
          '# Pancakes\n\n- 250 g flour\n- 2 eggs\n- 500 ml buttermilk\n- 1 tsp baking soda\n',
        took: 1,
      },
      {
        at: 120,
        patch: 'recipes/pancakes-for-two.md',
        lines: [
          '# Pancakes for two',
          '',
          '- 125 g flour',
          '- 1 egg',
          '- 250 ml buttermilk',
          '- ½ tsp baking soda',
        ],
        output: added('recipes/pancakes-for-two.md'),
        took: 1,
      },
      {
        at: 260,
        say: 'recipes/pancakes-for-two.md has the quantities halved; one egg instead of two.',
        final: true,
      },
    ],
    end: { at: 260 },
  }
  const ownOut = codexDesktopTask(forkBase, own, f.state)
  // The fork's first message is the copied one; what it adds is its own.
  f.firstUserMessage = firstMessage
  count(f, ownOut)
  const forkFile = codexFile(ctx, forkStart, forkThread)
  writeCodexRollout(f, forkFile, [
    codexMeta(forkBase, forkStart, { forked_from_id: thread }),
    ...burst,
    ...ownOut.rows,
  ])
  finish(f, forkThread)

  const priced = (out) => codexResponse(CODEX_MODEL, lastUsage(out))
  const child = priced(childOut)
  const origin = conversationTotals(c.key, {
    turns: 2,
    pieces: [recordedTask(first), recordedTask(second)],
    source: 'recorded',
    responses: [priced(firstOut), priced(secondOut)],
  })
  // Its own task only: the history it was handed is the origin's.
  const childPieces = [recordedTask(childTask)]
  return {
    origin: { ...origin, file: originFile },
    fork: {
      ...conversationTotals(f.key, {
        turns: 1,
        pieces: [recordedTask(own)],
        source: 'recorded',
        responses: [priced(ownOut)],
      }),
      file: forkFile,
      copiedRecords: burst.length,
      copiedPrompt: firstMessage,
    },
    subagent: {
      thread: childThread,
      file: childFile,
      firstOwnRecord: 1 + handed.length,
      pieces: childPieces,
      agentMs: lengthMs(childPieces),
      tokens: child.tokens,
      estimatedUsd: child.usd,
      recordedUsd: 0,
    },
    family: familyTotals(origin, [{ pieces: childPieces }]),
  }
}

/**
 * Claude Code: a transcript of two turns two days apart. The second was
 * written by a newer Claude Code that resumed the session: after the
 * person's second message it wrote the first turn's four records again,
 * each with its `uuid` and `timestamp` but its own `version` and a `slug`.
 * The copy is not a turn of its own and has no row in the reader.
 */
function claudeReplay(ctx) {
  const start = dayAt(ctx.today, 70, 10, 30)
  const c = begin(ctx, 'claude-resume-replay', 'claude-code', PROJECT, start)
  const w = word(c, 'Celsius')
  const w2 = word(c, 'round_temps')
  const base = {
    sessionId: uuid4(c.random),
    cwd: c.cwd,
    model: 'claude-sonnet-5',
  }
  const firstTurn = [
    {
      at: 0,
      prompt: `Convert the oven temperatures in recipes/ to Celsius${mark(c, w)}.`,
    },
    {
      at: 6,
      call: 'Bash',
      input: {
        command: "rg -n '°F' recipes",
        description: 'Find the Fahrenheit temperatures',
      },
      result:
        'recipes/soda-bread.md:4:Bake at 425 °F for 35 minutes.\nrecipes/pancakes.md:9:Keep warm in a 200 °F oven.\n',
      took: 1,
    },
    {
      at: 160,
      say: 'Converted: soda bread bakes at 220 °C, and the pancakes keep warm at 95 °C.',
    },
  ]
  const one = claudeTimeline(base, start, firstTurn, c.state)
  const resumed = dayAt(ctx.today, 68, 14, 0)
  const newer = { ...base, version: '2.1.330' }
  const slug = 'oven-temperatures-in-celsius'
  const secondTurn = [
    {
      at: 0,
      prompt: `Round them to the nearest 10 degrees${mark(c, w2)}.`,
    },
    {
      at: 8,
      call: 'Bash',
      input: {
        command: 'python3 round_temps.py recipes',
        description: 'Round the temperatures',
      },
      result: 'recipes/soda-bread.md: 220 °C\nrecipes/pancakes.md: 100 °C\n',
      took: 2,
    },
    {
      at: 125,
      say: 'Rounded: soda bread stays at 220 °C; the pancakes keep warm at 100 °C.',
    },
  ]
  const two = claudeTimeline(newer, resumed, secondTurn, c.state)
  const replay = one.rows.map((row) => ({
    ...row,
    version: newer.version,
    slug,
  }))
  const [prompt, ...work] = two.rows.map((row) => ({ ...row, slug }))
  const rows = [...one.rows, prompt, ...replay, ...work]
  count(c, one)
  count(c, two)
  const file = claudeMainFile(ctx, c.cwd, base.sessionId)
  put(ctx, 'claude-code', 'conversation', file, jsonl(rows), c.state.at)
  c.files.push(file)
  finish(c, base.sessionId)

  const at = (day, event) => day + event.at * 1000
  const firstOrdinal = one.rows.length + 1
  return {
    ...conversationTotals(c.key, {
      turns: 2,
      calls: 2,
      pieces: [
        span(at(start, firstTurn[0]), at(start, firstTurn[2])),
        span(at(resumed, secondTurn[0]), at(resumed, secondTurn[2])),
      ],
      source: 'derived',
      responses: [...one.responses, ...two.responses].map(({ model, usage }) =>
        claudeResponse(model, usage),
      ),
    }),
    file,
    records: rows.length,
    /** Each copy's line in the file (0-based) and the line it repeats. */
    replayed: replay.map((_, index) => ({
      line: firstOrdinal + index,
      of: index,
    })),
    prompts: [firstTurn[0].prompt, secondTurn[0].prompt],
    replies: [firstTurn[2].say, secondTurn[2].say],
  }
}

/**
 * pi: a session of two turns two days apart, and a fork made between
 * them. pi writes a fork as a new session whose header names the session
 * it came from (`parentSession`) and is newer than the entries it copies:
 * the origin's `model_change` and first turn, with their ids and times.
 * Then the fork's own turn.
 */
function piCopies(ctx) {
  const start = dayAt(ctx.today, 75, 9, 10)
  const p = begin(ctx, 'pi-copy-origin', 'pi', PROJECT, start)
  const w = word(p, 'index.md')
  const base = { id: uuid7(p.random, start), model: PI_MODELS[0] }
  const header = piHeader(p, base)
  const firstTurn = [
    { at: 20, prompt: 'Which recipes can I make without eggs?' },
    {
      at: 26,
      call: 'bash',
      args: { command: 'rg -L -i egg recipes' },
      result: 'recipes/soda-bread.md\nrecipes/ranch.md\n',
      took: 2,
    },
    { at: 100, say: 'Soda bread and ranch dressing have no eggs.' },
  ]
  const one = piTimeline(base, start, firstTurn, p.state)
  const secondStart = dayAt(ctx.today, 73, 11, 0)
  const secondTurn = [
    {
      at: 0,
      prompt: `Mark the egg-free ones in the index${mark(p, w)}.`,
    },
    {
      at: 7,
      call: 'edit',
      args: {
        path: 'recipes/index.md',
        oldText: '- Soda bread\n- Ranch dressing',
        newText: '- Soda bread (no eggs)\n- Ranch dressing (no eggs)',
      },
      result: 'Successfully replaced text in recipes/index.md.',
      took: 2,
    },
    {
      at: 95,
      say: 'recipes/index.md marks soda bread and ranch dressing as egg-free.',
    },
  ]
  const two = piTimeline(base, secondStart, secondTurn, p.state)
  count(p, one)
  count(p, two)
  const originFile = piFile(ctx, p.cwd, start, base.id)
  put(
    ctx,
    'pi',
    'conversation',
    originFile,
    jsonl([...header, ...one.rows, ...two.rows]),
    p.state.at,
  )
  p.files.push(originFile)
  finish(p, base.id)

  const forkStart = dayAt(ctx.today, 74, 10, 0)
  const f = begin(ctx, 'pi-copy-fork', 'pi', PROJECT, forkStart)
  const fw = word(f, 'egg-free list')
  const forkBase = { id: uuid7(f.random, forkStart), model: PI_MODELS[0] }
  const copied = [header[1], ...one.rows]
  f.state.parent = copied.at(-1).id
  const ownTurn = [
    {
      at: 30,
      prompt: `Make the egg-free list printable${mark(f, fw)}.`,
    },
    {
      at: 36,
      call: 'write',
      args: {
        path: 'egg-free.md',
        content: '# Without eggs\n\n- Soda bread\n- Ranch dressing\n',
      },
      result: 'Successfully wrote 46 bytes to egg-free.md',
      took: 1,
    },
    {
      at: 140,
      say: 'egg-free.md lists soda bread and ranch dressing, ready to print.',
    },
  ]
  const own = piTimeline(forkBase, forkStart, ownTurn, f.state)
  f.firstUserMessage = firstTurn[0].prompt
  count(f, own)
  const forkFile = piFile(ctx, f.cwd, forkStart, forkBase.id)
  const forkHeader = {
    type: 'session',
    version: PI_FORMAT,
    id: forkBase.id,
    timestamp: iso(forkStart),
    cwd: f.cwd,
    parentSession: originFile,
  }
  put(
    ctx,
    'pi',
    'conversation',
    forkFile,
    jsonl([forkHeader, ...copied, ...own.rows]),
    f.state.at,
  )
  f.files.push(forkFile)
  finish(f, forkBase.id)

  const at = (day, event) => day + event.at * 1000
  return {
    origin: {
      ...conversationTotals(p.key, {
        turns: 2,
        pieces: [
          span(at(start, firstTurn[0]), at(start, firstTurn[2])),
          span(at(secondStart, secondTurn[0]), at(secondStart, secondTurn[2])),
        ],
        source: 'derived',
        responses: [...one.replies, ...two.replies].map(piReply),
        recordedCost: true,
      }),
      file: originFile,
    },
    fork: {
      ...conversationTotals(f.key, {
        turns: 1,
        pieces: [span(at(forkStart, ownTurn[0]), at(forkStart, ownTurn[2]))],
        source: 'derived',
        responses: own.replies.map(piReply),
        recordedCost: true,
      }),
      file: forkFile,
      copiedPrompt: firstTurn[0].prompt,
    },
  }
}

/**
 * The copies scene: every conversation above, in a project of its own.
 * The project's numbers count each copied record once, where it was first
 * written; the subagent's own task counts with its parent's, its time,
 * tokens and cost, and the history it was handed does not.
 */
export function copiesScene(ctx) {
  const codex = codexCopies(ctx)
  const claude = claudeReplay(ctx)
  const pi = piCopies(ctx)
  return {
    ...projectTotals(
      PROJECT,
      [codex.origin, codex.fork, claude, pi.origin, pi.fork],
      [codex.subagent],
    ),
    codex,
    claude,
    pi,
  }
}
