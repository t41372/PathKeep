/**
 * Responsibilities: conversations whose subagents' work counts with
 * theirs, each alone in its project: a Claude Code session that sends
 * three subagents at once; one whose subagent stopped without settling and
 * was woken 30 hours later; a Codex Desktop thread whose subagent works on
 * after the thread's task has ended. Each states the time it holds, by the
 * clock and in Agent-hours, worked out from the times it wrote.
 * Not responsible for: the tools' formats (formats/*) or prices
 * (prices.mjs).
 */

import path from 'node:path'
import { dayAt, hex, jsonl, seeded, uuid4, uuid7 } from '../basics.mjs'
import { begin, count, findable, finish, mark, put, word } from '../context.mjs'
import {
  conversationTotals,
  familyTotals,
  projectTotals,
  span,
} from '../expected.mjs'
import {
  claudeCallId,
  claudeMainFile,
  claudeTimeline,
} from '../formats/claude-code.mjs'
import {
  codexDesktopTask,
  codexFile,
  codexMeta,
  writeCodexRollout,
} from '../formats/codex.mjs'
import { claudeResponse, codexResponse } from '../prices.mjs'

/**
 * The rule these scenes follow (`agent-history.md` §1.4, §1.5). A
 * subagent is the same session working: its time counts as Agent work
 * time, by the clock once where it overlaps its parent's or another
 * subagent's, and in Agent-hours as an agent of its own. A Claude Code
 * stretch starts at the message (for a subagent, its assignment) and ends
 * at the reply that stops the agent (`end_turn`). One the agent left open,
 * with every tool call answered, ends at its last work record when
 * something wakes the agent later (a task notification): what comes after
 * the wake-up is a stretch of its own. A Codex task's time is the
 * `duration_ms` Codex wrote when it ended, the subagent's on its own task.
 */

const CLAUDE_MODEL = 'claude-sonnet-5'
const CODEX_MODEL = 'gpt-6.2-sol'

const time = (start, event) => start + event.at * 1000

const claudeTotals = (key, timeline, pieces, calls) =>
  conversationTotals(key, {
    turns: 1,
    calls,
    pieces,
    source: 'derived',
    responses: timeline.responses.map(({ model, usage }) =>
      claudeResponse(model, usage),
    ),
  })

function writeParent(c, base, timeline) {
  count(c, timeline)
  c.start = Date.parse(timeline.rows[0].timestamp)
  const file = claudeMainFile(c.ctx, c.cwd, base.sessionId)
  put(
    c.ctx,
    'claude-code',
    'conversation',
    file,
    jsonl(timeline.rows),
    c.state.at,
  )
  c.files.push(file)
  finish(c, base.sessionId)
  return file
}

/**
 * A Claude Code subagent's transcript, `subagents/agent-<id>.jsonl` beside
 * its parent's, and the `.meta.json` that names the call that sent it.
 * `natural` is its word in presentable data.
 */
function writeSubagent(c, base, { agentId, call, title, events, natural }) {
  const own = findable(c.ctx, c.key, c.random, natural)
  const state = { at: c.start, random: c.random, parent: null }
  const first = events[0]
  first.prompt = `${first.prompt}${mark(c, own)}`
  const timeline = claudeTimeline({ ...base, agentId }, c.start, events, state)
  const folder = path.join(
    path.dirname(claudeMainFile(c.ctx, c.cwd, base.sessionId)),
    base.sessionId,
    'subagents',
  )
  const transcript = path.join(folder, `agent-${agentId}.jsonl`)
  const meta = path.join(folder, `agent-${agentId}.meta.json`)
  put(
    c.ctx,
    'claude-code',
    'subagent',
    transcript,
    jsonl(timeline.rows),
    state.at,
  )
  put(
    c.ctx,
    'claude-code',
    'subagent-meta',
    meta,
    `${JSON.stringify({ toolUseId: call })}\n`,
    state.at,
  )
  c.subagents.push({
    agentId,
    file: transcript,
    metaFile: meta,
    toolUseId: call,
    // Claude Code saves no title for a subagent: it is the call's description.
    title,
    firstUserMessage: first.prompt,
    userMessages: timeline.user,
    assistantMessages: timeline.assistant,
    models: timeline.models,
    words: [own],
  })
  return { timeline, transcript }
}

/**
 * Claude Code CLI, one turn from 10:00 to 11:00: the person asks for three
 * hives' logs to be checked, the agent lists them and at 10:10 sends three
 * subagents in one response (three `Task` calls), each working until
 * 10:50; their results come back and the agent answers at 11:00. By the
 * clock that is the hour once; in Agent-hours, the hour and each
 * subagent's 40 minutes.
 */
function parallel(ctx) {
  const start = dayAt(ctx.today, 4, 10, 0)
  const c = begin(
    ctx,
    'claude-subagents-parallel',
    'claude-code',
    'bee-hives',
    start,
  )
  const w = word(c, 'brood')
  const base = {
    sessionId: uuid4(c.random),
    cwd: c.cwd,
    model: CLAUDE_MODEL,
  }
  const hives = [
    ['north', 'Frames 4 and 7 have had no brood since the 3 October check.'],
    ['orchard', 'Every frame has brood; frame 2 is mostly drone cells.'],
    [
      'meadow',
      'Frame 9 has had no brood for three weeks; the queen was last seen on 29 September.',
    ],
  ].map(([hive, finding]) => ({
    hive,
    finding,
    agentId: hex(c.random, 17),
    call: claudeCallId(c.random),
    description: `Check the ${hive} hive’s log`,
    prompt: `Read logs/${hive}.csv and list every frame with no brood for three weeks or more, with the dates.`,
  }))
  const ask = {
    at: 0,
    prompt: `Go through the inspection logs and flag every frame with no brood for three weeks${mark(c, w)}. One agent per hive.`,
  }
  const list = {
    at: 15,
    call: 'Bash',
    input: { command: 'ls logs', description: 'List the inspection logs' },
    result: 'meadow.csv\nnorth.csv\norchard.csv\n',
    took: 1,
  }
  const send = {
    at: 600,
    calls: hives.map((h) => ({
      id: h.call,
      call: 'Task',
      input: {
        description: h.description,
        prompt: h.prompt,
        subagent_type: 'general-purpose',
      },
    })),
  }
  // Each subagent's work, from its assignment two seconds after the call
  // to its reply at 10:50.
  const subagentEvents = (h, index) => [
    { at: 602, prompt: h.prompt },
    {
      at: 610 + index * 7,
      call: 'Bash',
      input: {
        command: `head -n 3 logs/${h.hive}.csv`,
        description: 'Read the log’s first lines',
      },
      result:
        'date,frame,brood,eggs,queen_seen\n2026-09-01,1,yes,yes,yes\n2026-09-01,2,yes,yes,no\n',
      took: 1,
    },
    {
      at: 1500 + index * 120,
      call: 'Bash',
      input: {
        command: `python3 scripts/brood_gaps.py logs/${h.hive}.csv --weeks 3`,
        description: 'Find the frames without brood',
      },
      result: `${h.finding}\n`,
      took: 95,
    },
    { at: 3002, say: h.finding },
  ]
  const results = hives.map((h, index) => ({
    at: 3004 + index,
    to: h.call,
    result: [{ type: 'text', text: h.finding }],
  }))
  const answer = {
    at: 3600,
    say: hives
      .map(
        ({ hive, finding }) =>
          `${hive[0].toUpperCase()}${hive.slice(1)}: ${finding}`,
      )
      .join('\n'),
  }
  const events = [ask, list, send, ...results, answer]
  const timeline = claudeTimeline(base, start, events, c.state)
  const file = writeParent(c, base, timeline)
  const parent = claudeTotals(
    c.key,
    timeline,
    [span(time(start, ask), time(start, answer))],
    1 + hives.length,
  )
  const children = hives.map((h, index) => {
    const own = subagentEvents(h, index)
    const { timeline: sub, transcript } = writeSubagent(c, base, {
      agentId: h.agentId,
      call: h.call,
      title: h.description,
      events: own,
      natural: `logs/${h.hive}.csv`,
    })
    return {
      ...claudeTotals(
        h.agentId,
        sub,
        [span(time(start, own[0]), time(start, own.at(-1)))],
        2,
      ),
      title: h.description,
      file: transcript,
    }
  })
  return {
    ...projectTotals('bee-hives', [parent], children),
    conversation: c.key,
    file,
    parent,
    children,
    family: familyTotals(parent, children),
  }
}

/**
 * Claude Code CLI: the person asks for star charts to be re-plotted in the
 * background, and the agent sends a subagent (`run_in_background`) and
 * stops. The subagent plots six of eight charts, starts a download in the
 * background, writes that it is waiting (a reply with no `stop_reason`)
 * and records nothing more. Thirty hours later a task notification says
 * the download finished; it plots the last two in two minutes and stops.
 * Then the agent is told the subagent is done, and answers. The subagent's
 * time is its two stretches, not the thirty hours between them.
 */
function unsettled(ctx) {
  const start = dayAt(ctx.today, 6, 21, 0)
  const c = begin(
    ctx,
    'claude-subagent-unsettled',
    'claude-code',
    'star-charts',
    start,
  )
  const w = word(c, 'magnitude')
  const base = {
    sessionId: uuid4(c.random),
    cwd: c.cwd,
    model: CLAUDE_MODEL,
  }
  const agentId = hex(c.random, 17)
  const call = claudeCallId(c.random)
  const description = 'Re-plot the autumn charts'
  const assignment =
    'Re-plot the eight autumn charts in charts/autumn/ with the magnitude cut-off at 5.5, and say which ones changed.'
  const download = 'b7q2m4'

  const stopped = 700
  const woken = stopped + 30 * 3600
  const own = [
    { at: 21, prompt: assignment },
    {
      at: 30,
      call: 'Bash',
      input: {
        command: 'python3 plot.py --season autumn --mag 5.5',
        description: 'Re-plot the autumn charts',
      },
      result:
        'plotted 6 of 8 charts\ncassiopeia, perseus: stars missing from the catalogue extract\n',
      took: 600,
    },
    {
      at: 650,
      call: 'Bash',
      input: {
        command: 'curl -sSO https://catalogue.example.org/hip-extract-2026.csv',
        description: 'Download the catalogue extract',
        run_in_background: true,
      },
      result: `Command running in background with ID: ${download}`,
      took: 1,
    },
    {
      at: stopped,
      progress:
        'Six of the eight charts are re-plotted. Cassiopeia and Perseus need the newer catalogue extract, which is downloading.',
    },
    {
      at: woken,
      notify: `<task-id>${download}</task-id>\n<status>completed</status>\n<summary>Background command "Download the catalogue extract" completed (exit code 0)</summary>`,
    },
    {
      at: woken + 10,
      call: 'Bash',
      input: {
        command:
          'python3 plot.py --season autumn --mag 5.5 --only cassiopeia,perseus',
        description: 'Plot the last two charts',
      },
      result: 'plotted 2 of 2 charts\n',
      took: 95,
    },
    {
      at: woken + 120,
      say: 'All eight autumn charts are re-plotted at magnitude 5.5. Cassiopeia and Perseus gained eleven faint stars; the other six are unchanged.',
    },
  ]
  const ask = {
    at: 0,
    prompt: `Re-plot the autumn star charts with the new magnitude cut-off, in the background${mark(c, w)}.`,
  }
  const send = {
    at: 20,
    calls: [
      {
        id: call,
        call: 'Task',
        input: {
          description,
          prompt: assignment,
          subagent_type: 'general-purpose',
          run_in_background: true,
        },
      },
    ],
  }
  const launched = {
    at: 21,
    to: call,
    result: [
      {
        type: 'text',
        text: `Async agent launched successfully.\nagentId: ${agentId}`,
      },
    ],
  }
  const waiting = {
    at: 30,
    say: 'A subagent is re-plotting the charts in the background. I will tell you which ones changed when it is done.',
  }
  const told = {
    at: woken + 125,
    notify: `<task-id>${agentId}</task-id>\n<status>completed</status>\n<summary>Agent "${description}" completed</summary>`,
  }
  const answer = {
    at: woken + 150,
    say: 'The charts are done: Cassiopeia and Perseus gained eleven faint stars at the 5.5 cut-off; the other six are unchanged.',
  }
  const events = [ask, send, launched, waiting, told, answer]
  const timeline = claudeTimeline(base, start, events, c.state)
  const file = writeParent(c, base, timeline)
  const at = (event) => time(start, event)
  const parent = claudeTotals(
    c.key,
    timeline,
    [span(at(ask), at(waiting)), span(at(told), at(answer))],
    1,
  )
  const { timeline: sub, transcript } = writeSubagent(c, base, {
    agentId,
    call,
    title: description,
    events: own,
    natural: 'charts/autumn/',
  })
  const progress = own.find((event) => event.progress !== undefined)
  const wake = own.find((event) => event.notify !== undefined)
  const subagent = {
    ...claudeTotals(
      agentId,
      sub,
      [span(at(own[0]), at(progress)), span(at(wake), at(own.at(-1)))],
      3,
    ),
    title: description,
    file: transcript,
    stoppedAt: at(progress),
    wokenAt: at(wake),
  }
  return {
    ...projectTotals('star-charts', [parent], [subagent]),
    conversation: c.key,
    file,
    parent,
    subagent,
    family: familyTotals(parent, [subagent]),
  }
}

/**
 * Codex Desktop: a task of ten minutes splits a choir score into its
 * voices; a minute in, it starts a subagent (its header names the thread
 * as its parent, `source.subagent.thread_spawn`) to check the other three
 * voices' ranges. The thread's task ends while the subagent works on, for
 * twenty-four minutes in all. By the clock that is the time from the
 * task's start to the subagent's end; in Agent-hours, both tasks.
 */
function codexOutlives(ctx) {
  const start = dayAt(ctx.today, 5, 14, 0)
  const c = begin(
    ctx,
    'codex-subagent-outlives',
    'codex',
    'choir-scores',
    start,
  )
  const w = word(c, 'ave-verum')
  const thread = uuid7(c.random, c.start)
  const base = { thread, cwd: c.cwd, model: CODEX_MODEL, desktop: true }
  c.state.totals = {}
  const task = {
    startedAt: c.start,
    context: true,
    events: [
      {
        at: 0,
        prompt: `Split scores/ave-verum.musicxml into one part per voice and check each voice’s range${mark(c, w)}.`,
      },
      {
        at: 20,
        shell: 'python3 tools/split_parts.py scores/ave-verum.musicxml',
        output:
          'parts/ave-verum-soprano.musicxml\nparts/ave-verum-alto.musicxml\nparts/ave-verum-tenor.musicxml\nparts/ave-verum-bass.musicxml\n',
        took: 2,
      },
      {
        at: 600,
        say: 'The score is split into four parts in parts/. The alto range is fine; a helper is checking the soprano, tenor and bass ranges.',
        final: true,
      },
    ],
    end: { at: 600 },
  }
  const out = codexDesktopTask(base, task, c.state)
  count(c, out)
  const file = codexFile(ctx, c.start, thread)
  writeCodexRollout(c, file, [codexMeta(base, c.start), ...out.rows])

  // The subagent, a minute into the task.
  const childStart = c.start + 60_000
  const childRandom = seeded(ctx.seed, 'codex-subagent-outlives-child')
  const childThread = uuid7(childRandom, childStart)
  const childBase = { ...base, thread: childThread }
  const childState = { at: childStart, random: childRandom, totals: {} }
  const childWord = findable(ctx, c.key, childRandom, 'ranges.toml')
  const assignment = `Check the soprano, tenor and bass parts in parts/ against the choir’s ranges in ranges.toml, and list every note outside them${mark(c, childWord)}.`
  const childTask = {
    startedAt: childStart + 1000,
    settings: [-1],
    events: [
      { at: 0, prompt: assignment },
      {
        at: 30,
        shell: 'cat ranges.toml',
        output:
          '[soprano]\nlow = "C4"\nhigh = "A5"\n[tenor]\nlow = "C3"\nhigh = "G4"\n[bass]\nlow = "E2"\nhigh = "D4"\n',
        took: 1,
      },
      {
        at: 700,
        shell: 'python3 tools/check_range.py parts/ ranges.toml',
        output:
          'soprano: bar 31 B5 above A5\ntenor: ok\nbass: bar 12 D2 below E2\n',
        took: 40,
      },
      {
        at: 1440,
        say: 'Two notes are outside the ranges: the soprano’s B5 in bar 31 and the bass’s D2 in bar 12. The tenor part is fine.',
        final: true,
      },
    ],
    end: { at: 1440 },
  }
  const childOut = codexDesktopTask(childBase, childTask, childState)
  const childFile = codexFile(ctx, childStart, childThread)
  put(
    ctx,
    'codex',
    'conversation',
    childFile,
    jsonl([
      codexMeta(childBase, childStart, {
        source: { subagent: { thread_spawn: { parent_thread_id: thread } } },
        subagent_history_start_ordinal: 1,
      }),
      ...childOut.rows,
    ]),
    childState.at,
  )
  c.subagents.push({
    agentId: childThread,
    file: childFile,
    title: assignment,
    firstUserMessage: assignment,
    userMessages: childOut.user,
    assistantMessages: childOut.assistant,
    models: [CODEX_MODEL],
    words: [childWord],
  })
  finish(c, thread)

  // Codex's own window on each task's end record.
  const recorded = (t) => span(t.startedAt, t.startedAt + t.end.at * 1000)
  const usage = (rendered) =>
    rendered.rows.find((row) => row.payload.type === 'token_count').payload.info
      .last_token_usage
  const parent = conversationTotals(c.key, {
    turns: 1,
    pieces: [recorded(task)],
    source: 'recorded',
    responses: [codexResponse(CODEX_MODEL, usage(out))],
  })
  const subagent = {
    ...conversationTotals(childThread, {
      turns: 1,
      pieces: [recorded(childTask)],
      source: 'recorded',
      responses: [codexResponse(CODEX_MODEL, usage(childOut))],
    }),
    file: childFile,
  }
  return {
    ...projectTotals('choir-scores', [parent], [subagent]),
    conversation: c.key,
    file,
    parent,
    subagent,
    family: familyTotals(parent, [subagent]),
  }
}

/** The subagent-time scenes. */
export function subagentTimeScene(ctx) {
  return {
    parallel: parallel(ctx),
    unsettled: unsettled(ctx),
    codex: codexOutlives(ctx),
  }
}
