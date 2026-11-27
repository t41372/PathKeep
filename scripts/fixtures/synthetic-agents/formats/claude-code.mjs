/**
 * Responsibilities: Claude Code transcripts as the tool writes them:
 * `projects/<encoded cwd>/<session>.jsonl`, one record per content block,
 * chained by `parentUuid`.
 * Not responsible for: subagents, spilled outputs or other scene records
 * (scenes/claude-code.mjs).
 */

import { createHash } from 'node:crypto'
import path from 'node:path'
import { MODELS } from '../bank.mjs'
import {
  ALNUM,
  between,
  chars,
  iso,
  jsonl,
  later,
  pick,
  uuid4,
} from '../basics.mjs'
import { count, finish, put, rendered } from '../context.mjs'

const CLAUDE_VERSION = '2.1.322'

/** Claude Code's project folder: every non-alphanumeric character becomes `-`. */
export function claudeFolder(cwd) {
  const name = cwd.replace(/[^a-zA-Z0-9]/g, '-')
  if (name.length <= 200) return name
  const hash = createHash('sha256').update(cwd).digest('hex').slice(0, 8)
  return `${name.slice(0, 200)}-${hash}`
}

/** One transcript record, chained to the previous one by `parentUuid`. */
export function claudeRecord(base, state, type, message, chain = true) {
  const uuid = uuid4(state.random)
  const record = {
    parentUuid: state.parent,
    isSidechain: Boolean(base.agentId),
    ...(base.agentId && { agentId: base.agentId }),
    cwd: base.cwd,
    sessionId: base.sessionId,
    version: base.version ?? CLAUDE_VERSION,
    // `local-agent` for a Cowork task in the Claude desktop app.
    entrypoint: base.entrypoint ?? 'cli',
    type,
    message,
    uuid,
    timestamp: iso(state.at),
  }
  if (chain) state.parent = uuid
  return record
}

export function claudeUsage(random) {
  return {
    input_tokens: between(random, 3, 40),
    cache_creation_input_tokens: between(random, 0, 4000),
    cache_read_input_tokens: between(random, 8000, 60000),
    output_tokens: between(random, 20, 900),
  }
}

function claudeToolCall(base, step) {
  if (step.tool === 'run') return { name: 'Bash', input: { command: step.arg } }
  // A Cowork task reads the folders the person picked, outside its cwd.
  const file_path = path.isAbsolute(step.arg)
    ? step.arg
    : path.join(base.cwd, step.arg)
  return step.tool === 'write'
    ? { name: 'Write', input: { file_path, content: step.content } }
    : { name: 'Read', input: { file_path } }
}

/** Claude Code's Read output numbers the lines like `cat -n`. */
const numbered = (text) =>
  text
    .split('\n')
    .map((line, index) => `${String(index + 1).padStart(6)}\t${line}`)
    .join('\n')

/**
 * Renders turns as Claude Code writes them: every content block of a
 * response is its own record sharing the response's `message.id` and usage.
 */
export function claudeTurns(base, turns, state) {
  const out = rendered([base.model])
  const usage = (response) => {
    if (response.counted) return
    response.counted = true
    out.usage.input += response.usage.input_tokens
    out.usage.output += response.usage.output_tokens
    out.usage.cacheRead += response.usage.cache_read_input_tokens
    out.usage.cacheWrite += response.usage.cache_creation_input_tokens
  }
  for (const turn of turns) {
    later(state, 20, 240)
    out.rows.push(
      claudeRecord(base, state, 'user', {
        role: 'user',
        content: turn.content ?? turn.user,
      }),
    )
    out.firstUserMessage ??= turn.user
    out.user += 1
    let response = null
    for (const step of turn.steps) {
      later(state, 4, 40)
      response ??= {
        id: `msg_01${chars(state.random, ALNUM, 22)}`,
        usage: claudeUsage(state.random),
      }
      const message = (content) => ({
        id: response.id,
        type: 'message',
        role: 'assistant',
        model: base.model,
        content,
        usage: response.usage,
      })
      usage(response)
      if (step.text) {
        out.rows.push(
          claudeRecord(
            base,
            state,
            'assistant',
            message([{ type: 'text', text: step.text }]),
          ),
        )
        out.assistant += 1
        continue
      }
      const id = `toolu_01${chars(state.random, ALNUM, 22)}`
      step.id = id
      const call = claudeToolCall(base, step)
      out.rows.push(
        claudeRecord(
          base,
          state,
          'assistant',
          message([{ type: 'tool_use', id, ...call }]),
        ),
      )
      later(state, 1, 30)
      const result =
        step.result ?? (step.tool === 'read' ? numbered(step.out) : step.out)
      out.rows.push(
        claudeRecord(base, state, 'user', {
          role: 'user',
          content: [
            {
              tool_use_id: id,
              type: 'tool_result',
              content: result,
              is_error: false,
            },
          ],
        }),
      )
      response = null
    }
  }
  return out
}

/** A `system` record, chained like the others. */
function claudeSystem(base, state, fields) {
  const uuid = uuid4(state.random)
  const record = {
    parentUuid: state.parent,
    isSidechain: false,
    cwd: base.cwd,
    sessionId: base.sessionId,
    version: base.version ?? CLAUDE_VERSION,
    entrypoint: base.entrypoint ?? 'cli',
    type: 'system',
    ...fields,
    level: 'info',
    uuid,
    timestamp: iso(state.at),
  }
  state.parent = uuid
  return record
}

/**
 * A message typed while the agent was working, as Claude Code keeps it: an
 * `attachment` record of type `queued_command` in prompt mode, chained like
 * the others, with `origin` when the scene gives its kind.
 */
function claudeQueued(base, state, prompt, origin) {
  const uuid = uuid4(state.random)
  const record = {
    parentUuid: state.parent,
    isSidechain: false,
    cwd: base.cwd,
    sessionId: base.sessionId,
    version: base.version ?? CLAUDE_VERSION,
    entrypoint: base.entrypoint ?? 'cli',
    type: 'attachment',
    attachment: {
      type: 'queued_command',
      prompt,
      commandMode: 'prompt',
      ...(origin && { origin: { kind: origin } }),
    },
    uuid,
    timestamp: iso(state.at),
  }
  state.parent = uuid
  return record
}

/**
 * A Claude Code transcript with every record at a time the scene chose and
 * every response's usage as the scene wrote it. `events` are in order, each
 * `at` seconds after `start`, and each may name the `entrypoint` its
 * records carry (a session `claude -p` started and the person went on with
 * in the CLI holds both); else the base's:
 * - `{ prompt, source }`: a message the person typed; `source`, when
 *   given, is written as `promptSource`;
 * - `{ queued, origin }`: a message typed while the agent was working
 *   (`attachment` `queued_command`); `origin`, when given, is its
 *   `origin.kind`;
 * - `{ notify }`: a task notification, `notify` being the text inside
 *   `<task-notification>`;
 * - `{ meta }`: a user record the tool marks `isMeta`;
 * - `{ fire }`: a scheduled task firing (`system` `scheduled_task_fire`);
 * - `{ call, input, result, took }`: a response that only calls the tool
 *   `call` (`stop_reason` `tool_use`), and its result `took` seconds later;
 * - `{ calls }`: a response that calls several tools at once, each
 *   `{ id, call, input }` (`id` from `claudeCallId`) in a record of its
 *   own that shares the response's `message.id` and usage; each result
 *   comes later as its own event;
 * - `{ result, to }`: the result of the call whose id is `to`;
 * - `{ say }`: a response with text that ends the agent's work
 *   (`stop_reason` `end_turn`);
 * - `{ progress }`: a response with text after which the agent goes on
 *   (`stop_reason` null);
 * - `{ duration }`: the CLI's `turn_duration` record, in milliseconds.
 * A response's `usage` is written as given (Claude's own fields, with
 * `speed`, `inference_geo`, `cache_creation` or `iterations` where the
 * scene sets them), else drawn; its `model` is the event's or the base's.
 * Returns the rows, the counts, and each response's model and usage.
 */
export function claudeTimeline(base, start, events, state) {
  const out = rendered([base.model])
  const responses = []
  const time = (seconds) => start + seconds * 1000
  const response = (own, event, content, stop) =>
    blocks(own, event, [content], stop)[0]
  // One response, each content block its own record.
  const blocks = (own, event, contents, stop) => {
    const usage = event.usage ?? claudeUsage(state.random)
    const model = event.model ?? own.model
    responses.push({ model, usage })
    if (!out.models.includes(model)) out.models.push(model)
    out.usage.input += usage.input_tokens
    out.usage.output += usage.output_tokens
    out.usage.cacheRead += usage.cache_read_input_tokens ?? 0
    out.usage.cacheWrite += usage.cache_creation_input_tokens ?? 0
    const id = `msg_01${chars(state.random, ALNUM, 22)}`
    return contents.map((content) =>
      claudeRecord(own, state, 'assistant', {
        id,
        type: 'message',
        role: 'assistant',
        model,
        content,
        stop_reason: stop,
        stop_sequence: null,
        usage,
      }),
    )
  }
  const result = (own, id, content) =>
    claudeRecord(own, state, 'user', {
      role: 'user',
      content: [
        { tool_use_id: id, type: 'tool_result', content, is_error: false },
      ],
    })
  for (const event of events) {
    state.at = time(event.at)
    const own = event.entrypoint
      ? { ...base, entrypoint: event.entrypoint }
      : base
    if (event.prompt !== undefined) {
      const row = claudeRecord(own, state, 'user', {
        role: 'user',
        content: event.prompt,
      })
      if (event.source) row.promptSource = event.source
      out.rows.push(row)
      out.firstUserMessage ??= event.prompt
      out.user += 1
    } else if (event.queued !== undefined) {
      out.rows.push(claudeQueued(own, state, event.queued, event.origin))
      out.user += 1
    } else if (event.notify !== undefined) {
      out.rows.push(
        claudeRecord(own, state, 'user', {
          role: 'user',
          content: `<task-notification>\n${event.notify}\n</task-notification>`,
        }),
      )
    } else if (event.meta !== undefined) {
      const row = claudeRecord(own, state, 'user', {
        role: 'user',
        content: event.meta,
      })
      row.isMeta = true
      out.rows.push(row)
    } else if (event.fire !== undefined) {
      out.rows.push(
        claudeSystem(own, state, {
          subtype: 'scheduled_task_fire',
          content: event.fire,
        }),
      )
    } else if (event.duration !== undefined) {
      out.rows.push(
        claudeSystem(own, state, {
          subtype: 'turn_duration',
          durationMs: event.duration,
        }),
      )
    } else if (event.say !== undefined) {
      out.rows.push(
        response(own, event, [{ type: 'text', text: event.say }], 'end_turn'),
      )
      out.assistant += 1
    } else if (event.progress !== undefined) {
      out.rows.push(
        response(own, event, [{ type: 'text', text: event.progress }], null),
      )
      out.assistant += 1
    } else if (event.calls !== undefined) {
      const contents = event.calls.map(({ id, call, input }) => [
        { type: 'tool_use', id, name: call, input },
      ])
      out.rows.push(...blocks(own, event, contents, 'tool_use'))
    } else if (event.to !== undefined) {
      out.rows.push(result(own, event.to, event.result))
    } else {
      const id = claudeCallId(state.random)
      out.rows.push(
        response(
          own,
          event,
          [{ type: 'tool_use', id, name: event.call, input: event.input }],
          'tool_use',
        ),
      )
      state.at = time(event.at + event.took)
      out.rows.push(result(own, id, event.result))
    }
  }
  return { ...out, responses }
}

/** A tool call's id, as Claude Code writes one. */
export const claudeCallId = (random) => `toolu_01${chars(random, ALNUM, 22)}`

export function claudeMainFile(ctx, cwd, sessionId) {
  return path.join(
    ctx.roots['claude-code'],
    'projects',
    claudeFolder(cwd),
    `${sessionId}.jsonl`,
  )
}

/** A plain Claude Code conversation; `edit` may add records before writing. */
export function writeClaude(c, turns, { model, title, edit } = {}) {
  const sessionId = uuid4(c.random)
  const base = {
    sessionId,
    cwd: c.cwd,
    model: model ?? pick(c.random, MODELS['claude-code']),
  }
  const out = claudeTurns(base, turns, c.state)
  count(c, out)
  const rows = out.rows
  edit?.(rows, base)
  if (title) rows.push({ type: 'custom-title', sessionId, customTitle: title })
  // Claude Code has no header record: the session starts with its first message.
  c.start = Date.parse(rows[0].timestamp)
  const file = claudeMainFile(c.ctx, c.cwd, sessionId)
  put(c.ctx, 'claude-code', 'conversation', file, jsonl(rows), c.state.at)
  c.files.push(file)
  finish(c, sessionId, title)
  return { file, sessionId, rows, base }
}
