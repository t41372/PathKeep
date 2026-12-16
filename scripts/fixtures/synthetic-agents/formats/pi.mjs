/**
 * Responsibilities: pi sessions as SessionManager writes them (format v3):
 * `sessions/--<cwd>--/<time>_<id>.jsonl`, entries chained by `parentId`,
 * usage and cost on every reply. A newer pi's session differs here only in
 * the header's `version`.
 * Not responsible for: branches (scenes/pi.mjs).
 */

import path from 'node:path'
import { PI_MODELS } from '../bank.mjs'
import {
  ALNUM,
  between,
  chars,
  hex,
  iso,
  jsonl,
  later,
  pick,
  round,
  uuid7,
} from '../basics.mjs'
import { count, finish, put, rendered } from '../context.mjs'

/** pi: drop the leading separator, turn `/`, `\` and `:` into `-`. */
const piFolder = (cwd) =>
  `--${cwd.replace(/^[/\\]/, '').replace(/[/\\:]/g, '-')}--`

function piUsage(random, price) {
  const input = between(random, 200, 4000)
  const output = between(random, 60, 1500)
  const cacheRead = between(random, 0, 30000)
  const cacheWrite = between(random, 0, 3000)
  const cost = {
    input: round((input * price.input) / 1e6),
    output: round((output * price.output) / 1e6),
    cacheRead: round((cacheRead * price.cacheRead) / 1e6),
    cacheWrite: round((cacheWrite * price.cacheWrite) / 1e6),
  }
  cost.total = round(
    cost.input + cost.output + cost.cacheRead + cost.cacheWrite,
  )
  return {
    input,
    output,
    cacheRead,
    cacheWrite,
    totalTokens: input + output + cacheRead + cacheWrite,
    cost,
  }
}

/** One pi entry, a child of the previous one unless the caller moved `parent`. */
function piEntry(state, type, fields) {
  const id = hex(state.random, 8)
  const entry = {
    type,
    id,
    parentId: state.parent,
    timestamp: iso(state.at),
    ...fields,
  }
  state.parent = id
  return entry
}

/** Renders turns as pi's SessionManager appends them (session format v3). */
export function piTurns(base, turns, state) {
  const out = rendered([base.model.model])
  out.usage.cost = 0
  for (const turn of turns) {
    later(state, 20, 240)
    out.rows.push(
      piEntry(state, 'message', {
        message: {
          role: 'user',
          content: [{ type: 'text', text: turn.user }],
          timestamp: state.at,
        },
      }),
    )
    out.firstUserMessage ??= turn.user
    out.user += 1
    let pending = []
    const flush = (stopReason) => {
      if (pending.length === 0) return
      later(state, 3, 30)
      const usage = piUsage(state.random, base.model.price)
      out.rows.push(
        piEntry(state, 'message', {
          message: {
            role: 'assistant',
            content: pending,
            api: base.model.api,
            provider: base.model.provider,
            model: base.model.model,
            usage,
            stopReason,
            timestamp: state.at,
          },
        }),
      )
      if (pending.some((block) => block.type === 'text')) out.assistant += 1
      out.usage.input += usage.input
      out.usage.output += usage.output
      out.usage.cacheRead += usage.cacheRead
      out.usage.cacheWrite += usage.cacheWrite
      out.usage.cost = round(out.usage.cost + usage.cost.total)
      pending = []
    }
    for (const step of turn.steps) {
      if (step.text) {
        flush('stop')
        pending.push({ type: 'text', text: step.text })
        continue
      }
      const id = `toolu_01${chars(state.random, ALNUM, 22)}`
      const name =
        step.tool === 'run' ? 'bash' : step.tool === 'write' ? 'write' : 'read'
      const args =
        step.tool === 'run'
          ? { command: step.arg }
          : step.tool === 'write'
            ? { path: step.arg, content: step.content }
            : { path: step.arg }
      pending.push({ type: 'toolCall', id, name, arguments: args })
      flush('toolUse')
      later(state, 1, 30)
      out.rows.push(
        piEntry(state, 'message', {
          message: {
            role: 'toolResult',
            toolCallId: id,
            toolName: name,
            content: [{ type: 'text', text: step.out }],
            isError: false,
            timestamp: state.at,
          },
        }),
      )
    }
    flush('stop')
  }
  return out
}

/**
 * pi entries at times a scene chose. `events` are in order, each `at`
 * seconds after `start`: `{ prompt }` (a message the person typed),
 * `{ call, args, result, took, error }` (a reply that only calls the tool
 * `call`, `toolUse`, and its result `took` seconds later, an error with
 * `error: true`) and `{ say }` (a reply
 * that ends the turn, `stop`). Every reply carries drawn usage and what pi
 * says it cost. Returns the entries, the counts, and each reply's usage.
 */
export function piTimeline(base, start, events, state) {
  const out = rendered([base.model.model])
  out.usage.cost = 0
  const replies = []
  const reply = (content, stopReason) => {
    const usage = piUsage(state.random, base.model.price)
    replies.push(usage)
    out.usage.input += usage.input
    out.usage.output += usage.output
    out.usage.cacheRead += usage.cacheRead
    out.usage.cacheWrite += usage.cacheWrite
    out.usage.cost = round(out.usage.cost + usage.cost.total)
    return piEntry(state, 'message', {
      message: {
        role: 'assistant',
        content,
        api: base.model.api,
        provider: base.model.provider,
        model: base.model.model,
        usage,
        stopReason,
        timestamp: state.at,
      },
    })
  }
  for (const event of events) {
    state.at = start + event.at * 1000
    if (event.prompt !== undefined) {
      out.rows.push(
        piEntry(state, 'message', {
          message: {
            role: 'user',
            content: [{ type: 'text', text: event.prompt }],
            timestamp: state.at,
          },
        }),
      )
      out.firstUserMessage ??= event.prompt
      out.user += 1
    } else if (event.say !== undefined) {
      out.rows.push(reply([{ type: 'text', text: event.say }], 'stop'))
      out.assistant += 1
    } else {
      const id = `toolu_01${chars(state.random, ALNUM, 22)}`
      out.rows.push(
        reply(
          [{ type: 'toolCall', id, name: event.call, arguments: event.args }],
          'toolUse',
        ),
      )
      state.at = start + (event.at + event.took) * 1000
      out.rows.push(
        piEntry(state, 'message', {
          message: {
            role: 'toolResult',
            toolCallId: id,
            toolName: event.call,
            content: [{ type: 'text', text: event.result }],
            isError: event.error === true,
            timestamp: state.at,
          },
        }),
      )
    }
  }
  return { ...out, replies }
}

/** The session format SessionManager writes today. */
export const PI_FORMAT = 3

export function piHeader(c, base, version = PI_FORMAT) {
  return [
    {
      type: 'session',
      version,
      id: base.id,
      timestamp: iso(c.start),
      cwd: c.cwd,
    },
    piEntry(c.state, 'model_change', {
      provider: base.model.provider,
      modelId: base.model.model,
    }),
  ]
}

export function piFile(ctx, cwd, start, id) {
  const stamp = iso(start).replace(/[:.]/g, '-')
  return path.join(
    ctx.roots.pi,
    'sessions',
    piFolder(cwd),
    `${stamp}_${id}.jsonl`,
  )
}

export function writePi(c, turns, { model, version } = {}) {
  const base = {
    id: uuid7(c.random, c.start),
    model: model ?? pick(c.random, PI_MODELS),
  }
  const rows = piHeader(c, base, version)
  const out = piTurns(base, turns, c.state)
  count(c, out)
  rows.push(...out.rows)
  const file = piFile(c.ctx, c.cwd, c.start, base.id)
  put(c.ctx, 'pi', 'conversation', file, jsonl(rows), c.state.at)
  c.files.push(file)
  finish(c, base.id)
  return { file, rows, base }
}
