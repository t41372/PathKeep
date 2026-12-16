/**
 * Responsibilities: the Codex scenes: a thread continued over three rollouts
 * after two reverts, an archived thread, a rollout with a line cut off in
 * the middle, and a Codex Desktop thread of three tasks days apart with the
 * Agent work time it holds, its context labelled as Codex's and a
 * screenshot pasted from a temporary file that is gone.
 * Not responsible for: the rollout format (formats/codex.mjs).
 */

import os from 'node:os'
import path from 'node:path'
import { MODELS, TEMPLATES, turnsFrom } from '../bank.mjs'
import { dayAt, hex, jsonl, uuid7 } from '../basics.mjs'
import { begin, count, finish, mark, unreadWord, word } from '../context.mjs'
import {
  codexDesktopTask,
  codexFile,
  codexMeta,
  codexTurns,
  writeCodex,
  writeCodexRollout,
} from '../formats/codex.mjs'
import { SCREENSHOT, screenshot } from '../screenshot.mjs'

/** A Codex thread that was reverted twice, leaving three rollout files. */
export function codexResumedScene(ctx) {
  const c = begin(
    ctx,
    'codex-resumed',
    'codex',
    'tidepool',
    dayAt(ctx.today, 9, 10, 5),
  )
  const thread = uuid7(c.random, c.start)
  const base = { thread, cwd: c.cwd, model: MODELS.codex[0], desktop: false }
  c.state.totals = {}
  const reply = (text) => ({ text })
  const turn = (user, ...steps) => ({ user, steps })
  const segment = (turns) => {
    const out = codexTurns(base, turns, c.state)
    return out
  }
  // First rollout: two turns kept, the third reverted.
  const [w1, w2, w3] = [
    word(c, 'tide_model'),
    word(c, 'lazy_static'),
    word(c, 'predict_week'),
  ]
  const [gone1, gone2] = [unreadWord(c, 'async-std'), unreadWord(c, 'moka')]
  const kept0 = segment([
    turn(
      `Port the tide prediction from predict.py to Rust. Call the module ${w1}.`,
      reply(
        `Ported it to src/${w1}.rs. The harmonic constants load from the same CSV.`,
      ),
    ),
    turn(
      'Compare the output with the Python version for station 9414290.',
      {
        tool: 'run',
        arg: 'cargo run -- 9414290 --days 3 > rust.txt && diff rust.txt python.txt',
        out: '',
      },
      reply('No differences over three days.'),
    ),
  ])
  const reverted0 = segment([
    turn(
      `Now make it async with ${gone1}.`,
      reply('Switched the loader to async I/O.'),
    ),
  ])
  const rows0 = [codexMeta(base, c.start), ...kept0.rows, ...reverted0.rows]
  const file0 = codexFile(ctx, c.start, thread)
  writeCodexRollout(c, file0, rows0)
  count(c, kept0)
  // Second rollout, a day later: inherits the kept part of the first.
  const start1 = dayAt(ctx.today, 8, 9, 40)
  c.state.at = start1
  const rollout1 = uuid7(c.random, start1)
  const keep0 = 1 + kept0.rows.length
  const kept1 = segment([
    turn(
      `Skip async. Cache the parsed constants in ${w2} instead.`,
      reply(
        'The constants are parsed once per process and kept in a OnceLock.',
      ),
    ),
  ])
  const reverted1 = segment([
    turn(
      `Also memoize the daily table with ${gone2}.`,
      reply('Added a small memo for the daily table.'),
    ),
  ])
  const rows1 = [
    codexMeta(base, start1, {
      history_base: {
        thread_id: thread,
        end_ordinal_exclusive: keep0,
        end_byte_offset: Buffer.byteLength(jsonl(rows0.slice(0, keep0))),
      },
    }),
    ...kept1.rows,
    ...reverted1.rows,
  ]
  const file1 = codexFile(ctx, start1, `${thread}_${rollout1}`)
  writeCodexRollout(c, file1, rows1)
  count(c, kept1)
  // Third rollout, three days after the first: inherits the kept part of the second.
  const start2 = dayAt(ctx.today, 6, 15, 20)
  c.state.at = start2
  const rollout2 = uuid7(c.random, start2)
  const keep1 = 1 + kept1.rows.length
  const kept2 = segment([
    turn(
      `Write a benchmark for ${w3} with criterion.`,
      reply('Added benches/predict.rs; a week of predictions takes 1.8 ms.'),
    ),
  ])
  const rows2 = [
    codexMeta(base, start2, {
      history_base: {
        thread_id: rollout1,
        end_ordinal_exclusive: keep0 + keep1,
        end_byte_offset: Buffer.byteLength(jsonl(rows1.slice(0, keep1))),
      },
    }),
    ...kept2.rows,
  ]
  const file2 = codexFile(ctx, start2, `${thread}_${rollout2}`)
  writeCodexRollout(c, file2, rows2)
  count(c, kept2)
  finish(c, thread)
  return {
    conversation: c.key,
    files: [file0, file1, file2],
    rolloutIds: [thread, rollout1, rollout2],
    revertedWords: [gone1, gone2],
  }
}

/** A Codex thread that was archived: moved and compressed. */
export function codexArchivedScene(ctx) {
  const c = begin(
    ctx,
    'codex-archived',
    'codex',
    'infra-scripts',
    dayAt(ctx.today, 95, 16, 45),
  )
  const w = word(c, 'cloudtrail')
  const { file } = writeCodex(c, turnsFrom(TEMPLATES[12].turns, w), {
    archived: true,
  })
  return { conversation: c.key, file }
}

/** A Codex rollout with a half-written line in the middle. */
export function malformedScene(ctx) {
  const c = begin(
    ctx,
    'codex-malformed',
    'codex',
    'pathkeep',
    dayAt(ctx.today, 25, 11, 0),
  )
  const w = word(c, 'resumes_interrupted_import')
  let line = -1
  const { file } = writeCodex(c, turnsFrom(TEMPLATES[0].turns, w), {
    model: MODELS.codex[0],
    edit: (rows) => {
      // A write cut short by a crash, followed by the records written after a restart.
      line = rows.findIndex(
        (row) => row.payload.type === 'function_call_output',
      )
      const text = JSON.stringify(rows[line])
      rows[line] = text.slice(0, Math.floor(text.length * 0.6))
    },
  })
  return { conversation: c.key, file, line }
}

/**
 * A task's turn by the rule in `agent-history.md` §1.4. A task is one turn
 * however many messages the person sent while it ran: it starts at the
 * first message and its time is Codex's `duration_ms`, which the tool
 * recorded. The other messages stay in it as the person's.
 */
function taskTurn(task) {
  const prompts = task.events.filter((event) => event.prompt !== undefined)
  const startedAt = task.startedAt + prompts[0].at * 1000
  return {
    startedAt,
    endedAt: task.startedAt + task.end.at * 1000,
    durationMs: task.end.at * 1000,
    source: 'recorded',
    messages: prompts.length,
    prompts: prompts.map((event) => event.prompt),
  }
}

/** Clock time covered by the turns, where they overlap counted once. */
function unionMs(turns) {
  const spans = turns
    .map((turn) => [turn.startedAt, turn.startedAt + turn.durationMs])
    .sort((a, b) => a[0] - b[0])
  let total = 0
  let reach = -Infinity
  for (const [start, end] of spans)
    if (end > reach) {
      total += end - Math.max(start, reach)
      reach = end
    }
  return total
}

/**
 * A Codex Desktop thread of three tasks, days apart, in a project only it
 * works in. Nobody worked in the days between them. The second and third
 * tasks start with the two records about the app's open page that Codex
 * Desktop writes before the person's message, and in the second that
 * message comes a second after Codex's `started_at`. The second task also
 * has a message the person sent while it ran, a minute after the work
 * before it had stopped, and the person stopped the third (`turn_aborted`).
 * The facts give each turn and the Agent work time, worked out from what is
 * written here (`taskTurn`), not from PathKeep.
 */
export function codexDesktopTasksScene(ctx) {
  const c = begin(
    ctx,
    'codex-desktop-tasks',
    'codex',
    'garden-plots',
    dayAt(ctx.today, 19, 11, 20),
  )
  const w = word(c, 'holder')
  const thread = uuid7(c.random, c.start)
  const base = {
    thread,
    cwd: c.cwd,
    model: MODELS.codex[0],
    desktop: true,
    labels: true,
  }
  // Codex Desktop saves a pasted image in the system's temporary folder,
  // which the system empties; the model input keeps the bytes.
  const png = screenshot()
  const pastedAt = path.join(
    os.tmpdir(),
    `codex-clipboard-${hex(c.random, 12)}.png`,
  )
  const printed = 'Leave the names off the printed list.'
  const listed = {
    line: 'ls',
    output:
      'free-plots.js\nindex.html\nplots.csv\nprint.css\nstyles.css\ntaken-plots.js\ntest\n',
  }
  const served = {
    line: 'npx serve .',
    output: 'Serving on http://localhost:3000\nInterrupted.\n',
    seconds: 58,
  }
  const commands = {
    before:
      'I’ll keep the waiting list in waiting.csv and show it under the free plots. First a look at how the page is served.',
    listed,
    served,
  }
  c.state.totals = {}
  const added = (file) => `Success. Updated the following files:\nA ${file}\n`
  const tests = (...names) =>
    [
      ...names.map((name) => `✔ ${name}`),
      `ℹ tests ${names.length}`,
      `ℹ pass ${names.length}`,
      'ℹ fail 0',
      '',
    ].join('\n')
  const tasks = [
    {
      startedAt: c.start,
      context: true,
      events: [
        {
          at: 0,
          prompt: `The sign-up page should list the free plots: the rows of plots.csv with nobody in the holder column${mark(c, w)}.`,
        },
        {
          at: 18,
          shell: "sed -n '1,20p' plots.csv",
          output:
            'plot,bed,holder\nA1,raised,Okafor\nA2,raised,\nB1,ground,Lindqvist\nB2,ground,\nC1,shade,Moreau\n',
          took: 1,
        },
        {
          at: 95,
          patch: 'free-plots.js',
          lines: [
            "export async function freePlots(url = 'plots.csv') {",
            '  const text = await (await fetch(url)).text()',
            "  const [, ...rows] = text.trim().split('\\n')",
            '  return rows',
            "    .map((line) => line.split(','))",
            '    .filter(([, , holder]) => !holder)',
            '    .map(([plot, bed]) => ({ plot, bed }))',
            '}',
          ],
          output: added('free-plots.js'),
          took: 1,
        },
        {
          at: 150,
          say: 'free-plots.js reads plots.csv and keeps the rows with an empty holder. Checking it with the test runner next.',
        },
        {
          at: 240,
          shell: 'node --test',
          output: tests('lists the plots nobody holds'),
          took: 22,
        },
        {
          at: 420,
          say: 'The sign-up page now lists A2 and B2, the two plots nobody holds. free-plots.js reads plots.csv when the page loads.',
          final: true,
        },
      ],
      end: { at: 420 },
    },
    {
      startedAt: dayAt(ctx.today, 14, 13, 5),
      settings: [-41, -1],
      context: true,
      appsPage: true,
      events: [
        // A second after Codex's `started_at`, as in real rollouts.
        {
          at: 1,
          prompt: 'Taken plots should show who holds them, first names only.',
        },
        {
          at: 25,
          shell: 'rg -n holder free-plots.js',
          output: '6:    .filter(([, , holder]) => !holder)\n',
          took: 1,
        },
        {
          at: 140,
          patch: 'taken-plots.js',
          lines: [
            'export function takenPlots(rows) {',
            '  return rows',
            '    .filter(([, , holder]) => holder)',
            '    .map(([plot, bed, holder]) => ({',
            '      plot,',
            '      bed,',
            '      holder: holder.trim().split(/\\s+/)[0],',
            '    }))',
            '}',
          ],
          output: added('taken-plots.js'),
          took: 1,
        },
        {
          at: 200,
          say: 'Taken plots now show the first word of the holder column. Running the tests.',
        },
        {
          at: 300,
          shell: 'node --test',
          output: tests(
            'lists the plots nobody holds',
            'shows first names only',
          ),
          took: 30,
        },
        // Sent while the task still ran, a minute after the tests had
        // finished: it stays in the task's turn.
        { at: 395, prompt: printed, pasted: [{ path: pastedAt, png }] },
        {
          at: 417,
          shell: "rg -n '@media print' styles.css",
          output: '41:@media print {\n',
          took: 1,
        },
        {
          at: 535,
          patch: 'print.css',
          lines: [
            '@media print {',
            '  .holder {',
            '    display: none;',
            '  }',
            '}',
          ],
          output: added('print.css'),
          took: 1,
        },
        {
          at: 675,
          shell: 'node --test',
          output: tests(
            'lists the plots nobody holds',
            'shows first names only',
          ),
          took: 35,
        },
        {
          at: 906,
          say: 'Taken plots show first names on screen, and print.css leaves them off the printed list.',
          final: true,
        },
      ],
      end: { at: 906 },
    },
    {
      startedAt: dayAt(ctx.today, 12, 10, 40),
      settings: [-2],
      context: true,
      appsPage: true,
      events: [
        {
          at: 0,
          prompt: 'Add a waiting list for when every plot is taken.',
        },
        // The newest task ran its commands through Codex's exec tool.
        {
          at: 30,
          exec: listed.line,
          output: `Process exited with code 0\nOutput:\n${listed.output}`,
          took: 1,
          ran: [{ ...listed, exit: 0, ends: 0.4 }],
        },
        {
          at: 75,
          say: commands.before,
        },
        // Still serving when the person stopped the task: the call answered
        // while the server ran, and the command's record came when it stopped.
        {
          at: 120,
          exec: served.line,
          output:
            'Process running with session ID 3\nOutput:\nServing on http://localhost:3000\n',
          took: 2,
          ran: [{ ...served, exit: 130, ends: served.seconds }],
        },
      ],
      end: { at: 180, aborted: true },
    },
  ]
  const rows = [codexMeta(base, c.start)]
  for (const task of tasks) {
    const out = codexDesktopTask(base, task, c.state)
    rows.push(...out.rows)
    count(c, out)
  }
  const file = codexFile(ctx, c.start, thread)
  writeCodexRollout(c, file, rows)
  finish(c, thread)

  const windows = tasks.map((task) => ({
    startedAt: task.startedAt,
    completedAt: task.startedAt + task.end.at * 1000,
    durationMs: task.end.at * 1000,
    end: task.end.aborted ? 'turn_aborted' : 'task_complete',
    appsPage: Boolean(task.appsPage),
  }))
  const turns = tasks.map(taskTurn)
  return {
    conversation: c.key,
    project: 'garden-plots',
    file,
    tasks: windows,
    turns,
    idle: windows.slice(1).map((task, index) => ({
      from: windows[index].completedAt,
      to: task.startedAt,
    })),
    agentWorkMs: unionMs(turns),
    summedMs: turns.reduce((sum, turn) => sum + turn.durationMs, 0),
    recordedTurns: turns.filter((turn) => turn.source === 'recorded').length,
    pasted: { prompt: printed, bytes: png.length, ...SCREENSHOT },
    commands,
  }
}
