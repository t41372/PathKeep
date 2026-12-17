/**
 * Responsibilities: a Claude Code conversation and a Codex Desktop thread,
 * alone in their project, whose responses each need their own price: fast
 * mode on US-only inference, cache writes kept for an hour, an advisor
 * answering inside a response (`iterations`), the priority tier, and a
 * prompt past OpenAI's long-context threshold. The scene states each
 * response's cost from the list prices in prices.mjs.
 * Not responsible for: the prices themselves (prices.mjs) or the formats.
 */

import { dayAt, jsonl, uuid4, uuid7 } from '../basics.mjs'
import { begin, count, finish, mark, put, word } from '../context.mjs'
import {
  clipped,
  conversationTotals,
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
  LONG_CONTEXT,
  PRICE_TABLE,
  claudeResponse,
  codexResponse,
} from '../prices.mjs'

const PROJECT = 'bike-routes'

/**
 * One turn of three responses on `claude-opus-5-5`: a tool call in fast
 * mode on US-only inference, a tool call whose cache writes are mostly
 * kept for an hour, and the closing reply, for which an advisor on
 * `claude-fable-5-2` answered too. The CLI timed the turn.
 */
function claudePriced(ctx) {
  const start = dayAt(ctx.today, 47, 13, 10)
  const c = begin(ctx, 'claude-priced', 'claude-code', PROJECT, start)
  const w = word(c, 'ring road')
  const base = {
    sessionId: uuid4(c.random),
    cwd: c.cwd,
    model: 'claude-opus-5-5',
  }
  const ask = {
    at: 0,
    prompt: `Plan a 60 km loop from the station that keeps off the ring road${mark(c, w)}.`,
  }
  const fast = {
    at: 9,
    call: 'Bash',
    input: {
      command: 'python3 route.py --from station --loop 60 --avoid ring-road',
      description: 'Plan the loop',
    },
    result: 'loop: 61.4 km, climb 540 m, 0 km on the ring road\n',
    took: 14,
    usage: {
      input_tokens: 1850,
      cache_creation_input_tokens: 0,
      cache_read_input_tokens: 42_300,
      output_tokens: 620,
      speed: 'fast',
      inference_geo: 'us',
    },
  }
  const hourCache = {
    at: 40,
    call: 'Read',
    input: { file_path: `${c.cwd}/routes/loop-60.gpx` },
    result:
      '     1\t<?xml version="1.0"?>\n     2\t<gpx creator="route.py"><trk><name>Loop 60</name></trk></gpx>\n',
    took: 1,
    usage: {
      input_tokens: 12,
      cache_creation_input_tokens: 9400,
      cache_creation: {
        ephemeral_5m_input_tokens: 1400,
        ephemeral_1h_input_tokens: 8000,
      },
      cache_read_input_tokens: 31_000,
      output_tokens: 410,
    },
  }
  const advised = {
    at: 96,
    say: 'The loop is 61.4 km with 540 m of climbing and never touches the ring road; the GPX is in routes/loop-60.gpx.',
    usage: {
      input_tokens: 300,
      cache_creation_input_tokens: 0,
      cache_read_input_tokens: 20_000,
      output_tokens: 80,
      iterations: [
        {
          type: 'message',
          model: null,
          input_tokens: 300,
          cache_creation_input_tokens: 0,
          cache_read_input_tokens: 20_000,
          output_tokens: 80,
        },
        {
          type: 'advisor_message',
          model: 'claude-fable-5-2',
          input_tokens: 2600,
          cache_creation_input_tokens: 0,
          cache_read_input_tokens: 0,
          output_tokens: 240,
        },
      ],
    },
  }
  const clock = { at: 97, duration: 95_000 }
  const events = [ask, fast, hourCache, advised, clock]
  const timeline = claudeTimeline(base, start, events, c.state)
  count(c, timeline)
  const file = claudeMainFile(ctx, c.cwd, base.sessionId)
  put(
    ctx,
    'claude-code',
    'conversation',
    file,
    jsonl(timeline.rows),
    c.state.at,
  )
  c.files.push(file)
  finish(c, base.sessionId)

  // In the order written: fast mode on US-only inference, the hour's
  // cache, the reply with the advisor.
  const responses = [fast, hourCache, advised].map((event) =>
    claudeResponse(base.model, event.usage),
  )
  const at = (event) => start + event.at * 1000
  return {
    ...conversationTotals(c.key, {
      turns: 1,
      calls: 2,
      pieces: clipped([span(at(ask), at(advised))], clock.duration),
      source: 'recorded',
      responses,
    }),
    file,
    responses,
    // The advisor's tokens count for its own model.
    advisor: {
      model: 'claude-fable-5-2',
      tokens: claudeResponse('claude-fable-5-2', advised.usage.iterations[1])
        .tokens,
    },
  }
}

/**
 * A Codex Desktop thread of two tasks on `gpt-6.2-astra` on one day: the
 * person chose the priority tier for the first (`thread_settings_applied`
 * with `service_tier`), and the default tier for the second, whose prompt
 * is past 272,000 tokens and has cache writes.
 */
function codexPriced(ctx) {
  const model = 'gpt-6.2-astra'
  const c = begin(
    ctx,
    'codex-priced',
    'codex',
    PROJECT,
    dayAt(ctx.today, 45, 10, 0),
  )
  const w = word(c, 'cue sheet')
  const thread = uuid7(c.random, c.start)
  const base = { thread, cwd: c.cwd, model, desktop: true }
  c.state.totals = {}
  // The model's own context window, far past the long-context threshold.
  c.state.contextWindow = 1_050_000
  const priority = {
    startedAt: c.start,
    settings: [{ at: -2, serviceTier: 'priority' }],
    context: true,
    events: [
      {
        at: 0,
        prompt: `Export the loop as a printable cue sheet${mark(c, w)}.`,
      },
      {
        at: 18,
        shell: 'python3 cues.py routes/loop-60.gpx > cues.md',
        output: '',
        took: 2,
      },
      {
        at: 140,
        say: 'cues.md has 23 cues, one line each, with the distance from the station.',
        final: true,
      },
    ],
    end: { at: 140 },
    usage: {
      input_tokens: 48_000,
      cached_input_tokens: 41_000,
      cache_write_input_tokens: 0,
      output_tokens: 2300,
      reasoning_output_tokens: 900,
      total_tokens: 50_300,
    },
  }
  const long = {
    startedAt: dayAt(ctx.today, 45, 14, 20),
    settings: [{ at: -2, serviceTier: 'default' }],
    context: true,
    events: [
      {
        at: 0,
        prompt:
          'Compare the loop with every ride in rides/ and list the ten closest.',
      },
      {
        at: 25,
        shell: 'python3 compare.py routes/loop-60.gpx rides/*.gpx --top 10',
        output:
          '1. 2026-05-03 club ride, 92% shared\n2. 2026-06-14 solo, 88% shared\n',
        took: 9,
      },
      {
        at: 200,
        say: 'The closest is the club ride of 3 May, 92% of the loop; the list of ten is above.',
        final: true,
      },
    ],
    end: { at: 200 },
    usage: {
      input_tokens: 301_500,
      cached_input_tokens: 289_000,
      cache_write_input_tokens: 1200,
      output_tokens: 3100,
      reasoning_output_tokens: 1400,
      total_tokens: 304_600,
    },
  }
  if (
    priority.usage.input_tokens > LONG_CONTEXT ||
    !(long.usage.input_tokens > LONG_CONTEXT)
  )
    throw new Error('the tasks of this scene lost their context sizes')
  const outs = [priority, long].map((task) =>
    codexDesktopTask(base, task, c.state),
  )
  for (const out of outs) count(c, out)
  const file = codexFile(ctx, c.start, thread)
  writeCodexRollout(c, file, [
    codexMeta(base, c.start),
    ...outs.flatMap((out) => out.rows),
  ])
  finish(c, thread)

  const responses = [
    codexResponse(model, priority.usage, { priority: true }),
    codexResponse(model, long.usage),
  ]
  const window = (task) =>
    span(task.startedAt, task.startedAt + task.end.at * 1000)
  return {
    ...conversationTotals(c.key, {
      turns: 2,
      pieces: [window(priority), window(long)],
      source: 'recorded',
      responses,
    }),
    file,
    /** The priority-tier response, then the long-context one. */
    responses,
  }
}

/**
 * The pricing scene: both conversations, in a project of their own, with
 * the price table version the expected costs come from.
 */
export function pricingScene(ctx) {
  const claude = claudePriced(ctx)
  const codex = codexPriced(ctx)
  return {
    ...projectTotals(PROJECT, [claude, codex]),
    priceTable: PRICE_TABLE,
    claude,
    codex,
  }
}
