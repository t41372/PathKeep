/**
 * Responsibilities: the scenes of a message sent while the agent worked,
 * of the time the person spent reading a reply, and of conversations a
 * program started, each in a project of its own: a Codex Desktop task
 * the person added to while it ran, a Claude Code CLI turn with a message
 * queued during its work, two Claude Code conversations answered six and
 * forty minutes after the reply, and five runs a program started
 * (`codex exec`, Codex run by Claude Code, `claude -p`, a scheduled
 * Cowork task, and a `claude -p` session the person went on with in the
 * CLI). Each states its turns, its Agent work time and the time the
 * person was there, worked out from the times it wrote.
 * Not responsible for: the formats (formats/), prices (prices.mjs), or
 * the arithmetic (expected.mjs).
 */

import path from 'node:path'
import { dayAt, jsonl, uuid4, uuid7 } from '../basics.mjs'
import { begin, count, finish, mark, put, word } from '../context.mjs'
import {
  PRESENCE_MS,
  conversationTotals,
  presenceMs,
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
import {
  COWORK_VERSION,
  coworkSession,
  writeCowork,
} from '../formats/cowork.mjs'
import { projectFolder } from '../projects.mjs'
import { claudeResponse, codexResponse } from '../prices.mjs'

/**
 * The rules these scenes follow (`agent-history.md` §1.1, §1.4, §1.6): a
 * message the person sent while the agent worked stays in that turn and
 * counts as theirs; a message a program sent is not the person's; the
 * time the person was there is worked out by `presenceMs`.
 */

const CODEX_MODEL = 'gpt-6.2-sol'
const CLAUDE_MODEL = 'claude-sonnet-5'

const added = (file) => `Success. Updated the following files:\nA ${file}\n`
const tests = (...names) =>
  [
    ...names.map((name) => `✔ ${name}`),
    `ℹ tests ${names.length}`,
    `ℹ pass ${names.length}`,
    'ℹ fail 0',
    '',
  ].join('\n')

/** A Codex `last_token_usage` with these input, cached and output tokens. */
const codexUsage = (input, cached, output) => ({
  input_tokens: input,
  cached_input_tokens: cached,
  cache_write_input_tokens: 0,
  output_tokens: output,
  reasoning_output_tokens: Math.floor(output / 3),
  total_tokens: input + output,
})

/** Codex's own window of a task, which is its turn's one piece of work. */
const taskWindow = (task) =>
  span(task.startedAt, task.startedAt + task.end.at * 1000)

/**
 * Writes a Claude Code CLI transcript from `events` and counts it; the
 * person typed `person` of its messages, a program the rest.
 */
function writeClaudeCli(c, base, events, person) {
  const timeline = claudeTimeline(base, c.start, events, c.state)
  count(c, timeline)
  c.user = person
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
  return {
    file,
    responses: timeline.responses.map(({ model, usage }) =>
      claudeResponse(model, usage),
    ),
  }
}

/**
 * Writes a Codex rollout of `tasks` after its `session_meta` (`meta` its
 * extra fields) and counts it; the person typed `person` of its messages,
 * a program the rest.
 */
function writeCodexTasks(c, base, tasks, person, meta = {}) {
  c.state.totals = {}
  const outs = tasks.map((task) => codexDesktopTask(base, task, c.state))
  for (const out of outs) count(c, out)
  c.user = person
  const file = codexFile(c.ctx, c.start, base.thread)
  writeCodexRollout(c, file, [
    codexMeta(base, c.start, meta),
    ...outs.flatMap((out) => out.rows),
  ])
  finish(c, base.thread)
  return {
    file,
    responses: tasks.map((task) => codexResponse(base.model, task.usage)),
  }
}

/**
 * A Codex Desktop thread of two tasks, alone in its project. Ten minutes
 * into the first, a minute after its tests had finished, the person sent
 * another message; the task went on and Codex ended it. Six minutes after
 * that the person started the second task, more than 15 minutes after
 * their message. Each task is one turn with Codex's time, the message sent
 * while it ran included; the person was there from the first message to
 * the end of the second task, the six minutes between the tasks spent
 * reading.
 */
function codexFollowUp(ctx) {
  const start = dayAt(ctx.today, 23, 8, 40)
  const c = begin(ctx, 'codex-follow-up', 'codex', 'ferry-times', start)
  const w = word(c, 'ferries')
  const base = {
    thread: uuid7(c.random, start),
    cwd: c.cwd,
    model: CODEX_MODEL,
    desktop: true,
  }
  const first = {
    startedAt: start,
    context: true,
    events: [
      {
        at: 0,
        prompt: `Turn timetable.csv into a page that shows the next three ferries from each pier${mark(c, w)}.`,
      },
      {
        at: 14,
        shell: 'head -n 4 timetable.csv',
        output:
          'pier,departs,arrives\nNorth,07:10,07:42\nNorth,07:40,08:12\nSouth,07:25,07:51\n',
        took: 1,
      },
      {
        at: 120,
        patch: 'next-ferries.js',
        lines: [
          'export function nextFerries(rows, pier, now, count = 3) {',
          '  return rows',
          '    .filter((row) => row.pier === pier && row.departs >= now)',
          '    .slice(0, count)',
          '}',
        ],
        output: added('next-ferries.js'),
        took: 1,
      },
      {
        at: 470,
        shell: 'node --test',
        output: tests('lists the next three ferries'),
        took: 70,
      },
      // Sent while the task still ran, a minute after the tests had finished.
      {
        at: 600,
        prompt: 'Show the times in each pier’s own time zone, not mine.',
      },
      {
        at: 625,
        shell: 'rg -n timeZone next-ferries.js',
        output: '',
        took: 1,
      },
      {
        at: 760,
        patch: 'pier-time.js',
        lines: [
          'export const pierTime = (time, zone) =>',
          "  new Intl.DateTimeFormat('en-GB', { timeStyle: 'short', timeZone: zone }).format(time)",
        ],
        output: added('pier-time.js'),
        took: 1,
      },
      {
        at: 1040,
        shell: 'node --test',
        output: tests(
          'lists the next three ferries',
          'shows the pier’s own time',
        ),
        took: 95,
      },
      {
        at: 1275,
        say: 'The page lists the next three ferries from each pier, in that pier’s own time zone.',
        final: true,
      },
    ],
    end: { at: 1275 },
    usage: codexUsage(38_400, 31_200, 2900),
  }
  const second = {
    startedAt: start + (first.end.at + 370) * 1000,
    context: true,
    events: [
      {
        at: 0,
        prompt:
          'Under each pier, add the day’s last ferry, even once it has left.',
      },
      {
        at: 20,
        shell: "rg -n 'slice\\(0, count\\)' next-ferries.js",
        output: '4:    .slice(0, count)\n',
        took: 1,
      },
      {
        at: 130,
        patch: 'last-ferry.js',
        lines: [
          'export const lastFerry = (rows, pier) =>',
          '  rows.filter((row) => row.pier === pier).at(-1)',
        ],
        output: added('last-ferry.js'),
        took: 1,
      },
      {
        at: 250,
        say: 'Each pier now ends with the day’s last ferry, greyed once it has left.',
        final: true,
      },
    ],
    end: { at: 250 },
    usage: codexUsage(22_100, 19_800, 1400),
  }
  const tasks = [first, second]
  const { file, responses } = writeCodexTasks(c, base, tasks, 3)

  const prompts = (task) =>
    task.events.filter((event) => event.prompt !== undefined)
  const messages = tasks.flatMap((task) =>
    prompts(task).map((event) => task.startedAt + event.at * 1000),
  )
  const pieces = tasks.map(taskWindow)
  const [, followUp, next] = messages
  if (
    !(followUp - messages[0] <= PRESENCE_MS) ||
    !(next - followUp > PRESENCE_MS) ||
    !(next - pieces[0].end <= PRESENCE_MS)
  )
    throw new Error('the follow-up scene lost its shape')
  const conversation = conversationTotals(c.key, {
    turns: 2,
    pieces,
    source: 'recorded',
    responses,
  })
  return {
    ...projectTotals('ferry-times', [conversation]),
    conversation: c.key,
    file,
    turns: tasks.map((task) => ({
      messages: prompts(task).map((event) => event.prompt),
      durationMs: task.end.at * 1000,
      reply: task.events.at(-1).say,
    })),
    messages: messages.length,
    presentMs: presenceMs([
      { messages, pieces, settled: pieces.map((piece) => piece.end) },
    ]),
  }
}

/**
 * A Claude Code CLI turn, alone in its project: nine minutes in, after a
 * tool result, the person typed another message, which Claude Code
 * queued (`attachment` `queued_command`); the agent read it, went on and
 * replied 21 minutes after the first message. One turn, two messages from
 * the person, the person there for the whole turn: the queued message's
 * stretch reaches the reply.
 */
function claudeQueued(ctx) {
  const start = dayAt(ctx.today, 21, 14, 10)
  const c = begin(ctx, 'claude-queued', 'claude-code', 'seed-library', start)
  const w = word(c, 'packets.csv')
  const base = { sessionId: uuid4(c.random), cwd: c.cwd, model: CLAUDE_MODEL }
  const ask = {
    at: 0,
    prompt: `Sort the packets in packets.csv by sowing month and write sowing.md, one section per month${mark(c, w)}.`,
  }
  const queued = {
    at: 540,
    queued: 'Also mark the packets packed more than three years ago.',
  }
  const done = {
    at: 1265,
    say: 'sowing.md has a section per sowing month; the 14 packets packed before 2023 are marked “old”.',
  }
  const events = [
    ask,
    {
      at: 7,
      call: 'Bash',
      input: {
        command: 'head -n 4 packets.csv',
        description: 'Look at the packets',
      },
      result:
        'variety,sow_from,sow_to,packed\nBorlotti,4,6,2021\nCavolo nero,3,5,2024\nCalendula,3,9,2019\n',
      took: 1,
    },
    {
      at: 150,
      call: 'Bash',
      input: {
        command: 'python3 sort_packets.py packets.csv > sowing.md',
        description: 'Sort the packets by sowing month',
      },
      result: 'wrote sowing.md: 9 months, 86 packets\n',
      took: 380,
    },
    queued,
    {
      at: 562,
      call: 'Read',
      input: { file_path: path.join(c.cwd, 'sowing.md') },
      result: '     1\t# March\n     2\t- Cavolo nero (2024)\n',
      took: 1,
    },
    {
      at: 700,
      call: 'Bash',
      input: {
        command:
          'python3 sort_packets.py packets.csv --mark-before 2023 > sowing.md',
        description: 'Mark the old packets',
      },
      result: 'wrote sowing.md: 9 months, 86 packets, 14 marked\n',
      took: 320,
    },
    done,
  ]
  const { file, responses } = writeClaudeCli(c, base, events, 2)

  const at = (event) => start + event.at * 1000
  const pieces = [span(at(ask), at(done))]
  if (
    !(at(done) - at(ask) > PRESENCE_MS) ||
    !(at(queued) - at(ask) <= PRESENCE_MS) ||
    !(at(done) - at(queued) <= PRESENCE_MS)
  )
    throw new Error('the queued scene lost its shape')
  const conversation = conversationTotals(c.key, {
    turns: 1,
    calls: events.filter((event) => event.call).length,
    pieces,
    source: 'derived',
    responses,
  })
  return {
    ...projectTotals('seed-library', [conversation]),
    conversation: c.key,
    file,
    prompt: ask.prompt,
    queued: queued.queued,
    queuedAt: at(queued),
    messages: 2,
    presentMs: presenceMs([
      { messages: [at(ask), at(queued)], pieces, settled: [at(done)] },
    ]),
  }
}

/**
 * One Claude Code CLI conversation of two turns: the agent works for more
 * than 15 minutes and replies; the person answers `wait` seconds later
 * and gets a short reply. `words.ask` ends the first message with the
 * conversation's word marked onto it.
 */
function answeredAfter(ctx, key, start, wait, words) {
  const c = begin(ctx, key, 'claude-code', 'puzzle-hunt', start)
  const w = word(c, words.natural)
  const base = { sessionId: uuid4(c.random), cwd: c.cwd, model: CLAUDE_MODEL }
  const ask = { at: 0, prompt: words.ask(mark(c, w)) }
  const replied = { at: words.work, say: words.replied }
  const answer = { at: replied.at + wait, prompt: words.answer }
  const again = { at: answer.at + words.again.after, say: words.again.say }
  const events = [
    ask,
    { ...words.call, at: 9 },
    replied,
    answer,
    { ...words.check, at: answer.at + 6 },
    again,
  ]
  const { file, responses } = writeClaudeCli(c, base, events, 2)
  const at = (event) => start + event.at * 1000
  if (!(at(replied) - at(ask) > PRESENCE_MS))
    throw new Error('the reading scene lost its shape')
  const pieces = [span(at(ask), at(replied)), span(at(answer), at(again))]
  return {
    totals: conversationTotals(c.key, {
      turns: 2,
      calls: 2,
      pieces,
      source: 'derived',
      responses,
    }),
    file,
    presence: {
      messages: [at(ask), at(answer)],
      pieces,
      settled: [at(replied), at(again)],
    },
    settledAt: at(replied),
    repliedAt: at(answer),
  }
}

/**
 * Two Claude Code CLI conversations on different days, together alone in
 * their project. In each the agent works for more than 15 minutes and
 * replies. The person answers one six minutes later: those six minutes
 * count, spent reading. They answer the other forty minutes later: that
 * gap counts nothing.
 */
function reading(ctx) {
  const answered = answeredAfter(
    ctx,
    'claude-read-reply',
    dayAt(ctx.today, 18, 10, 0),
    370,
    {
      natural: 'answers.txt',
      ask: (marked) =>
        `Check every answer in answers.txt against the clue sheet and list the ones that don’t fit${marked}.`,
      work: 1110,
      call: {
        call: 'Bash',
        input: {
          command: 'python3 check.py clues.md answers.txt',
          description: 'Check the answers',
        },
        result: 'checked 48 answers: 3 don’t fit (7, 19, 33)\n',
        took: 960,
      },
      replied:
        'Three answers don’t fit: 7 has the wrong number of letters, 19 says BLUE for a five-letter colour, and 33 repeats the answer to 12.',
      answer: 'For 19 try GREEN and check again.',
      check: {
        call: 'Bash',
        input: {
          command: 'python3 check.py clues.md answers.txt --only 19',
          description: 'Check answer 19',
        },
        result: '19: GREEN fits\n',
        took: 4,
      },
      again: { after: 95, say: 'GREEN fits 19; only 7 and 33 are left.' },
    },
  )
  const late = answeredAfter(
    ctx,
    'claude-late-reply',
    dayAt(ctx.today, 16, 15, 20),
    2400,
    {
      natural: 'grid.txt',
      ask: (marked) =>
        `Make a printable grid from grid.txt with the clue numbers in the corners${marked}.`,
      work: 1150,
      call: {
        call: 'Bash',
        input: {
          command: 'python3 grid.py grid.txt --pdf grid.pdf',
          description: 'Draw the grid',
        },
        result: 'grid.pdf: 15 × 15, 62 numbers\n',
        took: 1020,
      },
      replied:
        'grid.pdf has the 15 × 15 grid with the 62 clue numbers in their corners.',
      answer: 'Make the numbers a bit bigger.',
      check: {
        call: 'Bash',
        input: {
          command: 'python3 grid.py grid.txt --pdf grid.pdf --number-size 9',
          description: 'Draw the grid again',
        },
        result: 'grid.pdf: 15 × 15, 62 numbers at 9 pt\n',
        took: 3,
      },
      again: {
        after: 80,
        say: 'The numbers are 9 pt now; grid.pdf is updated.',
      },
    },
  )
  if (
    !(answered.repliedAt - answered.settledAt <= PRESENCE_MS) ||
    !(late.repliedAt - late.settledAt > PRESENCE_MS)
  )
    throw new Error('the reading scene lost its shape')
  const fact = (one) => ({
    conversation: one.totals.conversation,
    settledAt: one.settledAt,
    repliedAt: one.repliedAt,
    presentMs: presenceMs([one.presence]),
  })
  return {
    ...projectTotals('puzzle-hunt', [answered.totals, late.totals]),
    answered: fact(answered),
    late: fact(late),
    messages: 4,
    presentMs: presenceMs([answered.presence, late.presence]),
  }
}

/**
 * Five conversations a program started, alone in their project, on
 * different days: `codex exec` (`originator` `codex_exec`, `source`
 * `exec`); Codex run by Claude Code (`originator` `Claude Code`);
 * `claude -p` (entrypoint `sdk-cli`); a Cowork task a schedule started
 * (`sessionType` `scheduled`) in a folder the person picked; and a
 * `claude -p` run at night that the person went on with in the CLI in the
 * morning, after which a script sent one more message five minutes after
 * the agent's reply. Only the person's one message in the CLI is theirs:
 * the others count no messages and no time they were there, and the
 * program's message after the CLI reply adds no reading time. Every
 * conversation's turns, work, tokens and cost count.
 */
function programRuns(ctx, workspace) {
  const folder = projectFolder(ctx.home, 'nightly-reports')
  const runs = []
  const presence = []

  // Codex run by a program: `codex exec`, and Claude Code, which names
  // itself as the originator. Both write the task records Codex Desktop
  // writes.
  for (const [key, days, meta, prompt, reply, natural] of [
    [
      'codex-exec-run',
      30,
      { originator: 'codex_exec', source: 'exec' },
      'Summarise yesterday’s failed jobs from logs/ into report.md.',
      'report.md lists two failed jobs: backup and sync-eu.',
      'Summarise',
    ],
    [
      'codex-run-by-claude',
      29,
      { originator: 'Claude Code', source: 'vscode' },
      'Review sync_eu.py for a missing retry and answer in one paragraph.',
      'sync_eu.py gives up after the first timeout: the upload loop has no retry, so one slow response fails the whole job.',
      'sync_eu.py',
    ],
  ]) {
    const start = dayAt(ctx.today, days, 2, 0)
    const c = begin(ctx, key, 'codex', 'nightly-reports', start)
    const w = word(c, natural)
    const base = {
      thread: uuid7(c.random, start),
      cwd: c.cwd,
      model: CODEX_MODEL,
      desktop: false,
    }
    const task = {
      startedAt: start,
      events: [
        { at: 0, prompt: `${prompt}${mark(c, w)}` },
        {
          at: 6,
          shell: 'grep -l FAILED logs/*.log',
          output: 'logs/backup.log\nlogs/sync-eu.log\n',
          took: 1,
        },
        { at: 64, say: reply, final: true },
      ],
      end: { at: 64 },
      usage: codexUsage(9_800, 6_400, 520),
    }
    const { file, responses } = writeCodexTasks(c, base, [task], 0, meta)
    const piece = taskWindow(task)
    runs.push({
      file,
      sent: { person: [], program: [task.events[0].prompt] },
      messages: 0,
      ...conversationTotals(c.key, {
        turns: 1,
        pieces: [piece],
        source: 'recorded',
        responses,
      }),
    })
    presence.push({ messages: [], pieces: [piece], settled: [piece.end] })
  }

  // `claude -p`.
  {
    const start = dayAt(ctx.today, 28, 2, 0)
    const c = begin(
      ctx,
      'claude-print-run',
      'claude-code',
      'nightly-reports',
      start,
    )
    const w = word(c, 'team channel')
    const base = {
      sessionId: uuid4(c.random),
      cwd: c.cwd,
      model: CLAUDE_MODEL,
      entrypoint: 'sdk-cli',
    }
    const done = {
      at: 40,
      say: 'Two jobs failed last night: backup and sync-eu.',
    }
    const asked = `Read report.md and write a one-line summary for the team channel${mark(c, w)}.`
    const { file, responses } = writeClaudeCli(
      c,
      base,
      [
        {
          at: 0,
          prompt: asked,
        },
        {
          at: 5,
          call: 'Read',
          input: { file_path: path.join(folder, 'report.md') },
          result:
            '     1\t# Failed jobs\n     2\t- backup\n     3\t- sync-eu\n',
          took: 1,
        },
        done,
      ],
      0,
    )
    const piece = span(start, start + done.at * 1000)
    runs.push({
      file,
      sent: { person: [], program: [asked] },
      messages: 0,
      ...conversationTotals(c.key, {
        turns: 1,
        calls: 1,
        pieces: [piece],
        source: 'derived',
        responses,
      }),
    })
    presence.push({ messages: [], pieces: [piece], settled: [piece.end] })
  }

  // A Cowork task a schedule started, in the folder the person picked.
  {
    const start = dayAt(ctx.today, 27, 7, 0)
    const c = begin(ctx, 'cowork-scheduled', 'claude-code', null, start)
    c.root = 'claude-desktop'
    const w = word(c, 'Every morning')
    const session = coworkSession(workspace, c.random)
    c.cwd = session.outputs
    const sessionId = uuid4(c.random)
    const base = {
      sessionId,
      cwd: c.cwd,
      model: CLAUDE_MODEL,
      entrypoint: 'local-agent',
      version: COWORK_VERSION,
    }
    const done = {
      at: 110,
      say: 'Saved outputs/summary.md: two jobs failed last night, backup and sync-eu.',
    }
    const fired = `Every morning, read report.md in nightly-reports and save the day’s summary as summary.md${mark(c, w)}.`
    const timeline = claudeTimeline(
      base,
      start,
      [
        {
          at: 0,
          prompt: fired,
        },
        {
          at: 6,
          call: 'Read',
          input: { file_path: path.join(folder, 'report.md') },
          result:
            '     1\t# Failed jobs\n     2\t- backup\n     3\t- sync-eu\n',
          took: 1,
        },
        done,
      ],
      c.state,
    )
    count(c, timeline)
    c.user = 0
    const file = writeCowork(c, session, sessionId, timeline.rows, {
      userSelectedFolders: [folder],
      sessionType: 'scheduled',
    })
    finish(c, sessionId)
    const piece = span(start, start + done.at * 1000)
    runs.push({
      file,
      card: session.card,
      sent: { person: [], program: [fired] },
      messages: 0,
      ...conversationTotals(c.key, {
        turns: 1,
        calls: 1,
        pieces: [piece],
        source: 'derived',
        responses: timeline.responses.map(({ model, usage }) =>
          claudeResponse(model, usage),
        ),
      }),
    })
    presence.push({ messages: [], pieces: [piece], settled: [piece.end] })
  }

  // `claude -p` at night, the person in the CLI in the morning, a script after.
  {
    const start = dayAt(ctx.today, 26, 2, 0)
    const c = begin(
      ctx,
      'claude-print-then-cli',
      'claude-code',
      'nightly-reports',
      start,
    )
    const w = word(c, 'sizes.csv')
    const base = { sessionId: uuid4(c.random), cwd: c.cwd, model: CLAUDE_MODEL }
    const program = { entrypoint: 'sdk-cli' }
    const night = {
      at: 0,
      prompt: `Compare the backup bucket’s size with last week’s and write the change to size.txt${mark(c, w)}.`,
      ...program,
    }
    const measured = {
      at: 70,
      say: 'size.txt: the bucket grew 4% since last week.',
      ...program,
    }
    const morning = {
      at: 7 * 3600 + 20 * 60,
      prompt: 'Why did it grow? Look at what changed in the bucket.',
    }
    const answered = {
      at: morning.at + 230,
      say: 'The growth is eu/2026-11/: 38 GB of new snapshots from the EU sync.',
    }
    const script = {
      at: answered.at + 300,
      prompt: 'Append today’s bucket size to sizes.csv.',
      ...program,
    }
    const appended = {
      at: script.at + 50,
      say: 'Appended 1.84 TB for today to sizes.csv.',
      ...program,
    }
    const events = [
      night,
      {
        at: 5,
        call: 'Bash',
        input: {
          command: 'python3 bucket_size.py --compare 7d > size.txt',
          description: 'Compare the bucket size',
        },
        result: '',
        took: 20,
        ...program,
      },
      measured,
      morning,
      {
        at: morning.at + 8,
        call: 'Bash',
        input: {
          command: 'python3 bucket_diff.py --since 7d',
          description: 'List what changed',
        },
        result: '+ eu/2026-11/ 38 GB\n',
        took: 30,
      },
      answered,
      script,
      {
        at: script.at + 5,
        call: 'Bash',
        input: {
          command: 'python3 bucket_size.py >> sizes.csv',
          description: 'Append the size',
        },
        result: '',
        took: 2,
        ...program,
      },
      appended,
    ]
    const { file, responses } = writeClaudeCli(c, base, events, 1)
    const at = (event) => start + event.at * 1000
    if (!(at(script) - at(answered) <= PRESENCE_MS))
      throw new Error('the mixed program scene lost its shape')
    const pieces = [
      span(at(night), at(measured)),
      span(at(morning), at(answered)),
      span(at(script), at(appended)),
    ]
    runs.push({
      file,
      sent: {
        person: [morning.prompt],
        program: [night.prompt, script.prompt],
      },
      messages: 1,
      ...conversationTotals(c.key, {
        turns: 3,
        calls: 3,
        pieces,
        source: 'derived',
        responses,
      }),
    })
    presence.push({
      messages: [at(morning)],
      pieces,
      settled: [at(measured), at(answered), at(appended)],
    })
  }

  return {
    ...projectTotals('nightly-reports', runs),
    runs: runs.map(
      ({ conversation, file, card, sent, messages, turns, agentMs }) => ({
        conversation,
        file,
        ...(card && { card }),
        sent,
        messages,
        turns,
        agentMs,
      }),
    ),
    messages: 1,
    presentMs: presenceMs(presence),
  }
}

/**
 * The scenes, in a fixed order; `workspace` is the Claude desktop app's
 * folder of the account's local Cowork sessions.
 */
export function turnsAndPresenceScene(ctx, workspace) {
  return {
    codexFollowUp: codexFollowUp(ctx),
    claudeQueued: claudeQueued(ctx),
    reading: reading(ctx),
    programs: programRuns(ctx, workspace),
  }
}
