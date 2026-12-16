/**
 * Responsibilities: Codex rollouts as the tool writes them:
 * `sessions/YYYY/MM/DD/rollout-<local time>-<thread>.jsonl`, compressed once
 * older than a month, in the paginated record format; and a whole task as
 * Codex Desktop writes it, with the records around it and its own window.
 * Not responsible for: chains of rollouts or archiving (scenes/codex.mjs).
 */

import path from 'node:path'
import { MODELS } from '../bank.mjs'
import {
  ALNUM,
  between,
  chars,
  dayAt,
  hex,
  iso,
  jsonl,
  later,
  pick,
  uuid7,
  zstd,
} from '../basics.mjs'
import { count, finish, put, rendered } from '../context.mjs'

const CODEX_VERSION = '0.167.1'

/** Codex names rollouts and their day folders by local time. */
function codexStamp(at) {
  const day = new Date(at)
  const two = (value) => String(value).padStart(2, '0')
  const date = [
    String(day.getFullYear()),
    two(day.getMonth() + 1),
    two(day.getDate()),
  ]
  const time = [
    two(day.getHours()),
    two(day.getMinutes()),
    two(day.getSeconds()),
  ]
  return {
    folder: path.join(...date),
    stamp: `${date.join('-')}T${time.join('-')}`,
  }
}

function codexUsage(random) {
  const input = between(random, 4000, 30000)
  const output = between(random, 200, 3000)
  const cached = between(random, 0, input - 1000)
  const reasoning = between(random, 0, output)
  return {
    input_tokens: input,
    cached_input_tokens: cached,
    cache_write_input_tokens: 0,
    output_tokens: output,
    reasoning_output_tokens: reasoning,
    total_tokens: input + output,
  }
}

export function codexMeta(base, at, extra = {}) {
  return {
    timestamp: iso(at),
    type: 'session_meta',
    payload: {
      id: base.thread,
      session_id: base.thread,
      timestamp: iso(at),
      cwd: base.cwd,
      originator: base.desktop ? 'Codex Desktop' : 'codex_cli_rs',
      cli_version: CODEX_VERSION,
      source: base.desktop ? 'vscode' : 'cli',
      history_mode: 'paginated',
      model_provider: 'openai',
      ...extra,
    },
  }
}

/** The project instructions Codex Desktop reads from AGENTS.md. */
export const AGENTS_MD = 'Keep plots.csv the only data file.'

/**
 * Codex's note of who wrote each block of a model input message, which it
 * writes from 0.150: one kind per block, no other metadata.
 */
function labelled(content, kinds, turnId, at) {
  return {
    content,
    internal_chat_message_metadata_passthrough: {
      content_item_kinds: kinds,
      create_time: Math.floor(at / 1000),
      turn_id: turnId,
    },
  }
}

/**
 * The person's message, which Codex records twice: as a model input item
 * and as a completed `UserMessage`. It counts once. With `labels`, the
 * model input item says who wrote each block, as Codex Desktop does.
 * Each of `pasted` (`{ path, png }`) is a screenshot pasted into the
 * message: the model input carries its bytes between Codex's image
 * delimiters, the `UserMessage` only the path Codex saved it to in the
 * system's temporary folder.
 */
function promptRows(
  base,
  turnId,
  text,
  at,
  random,
  out,
  { labels = false, pasted = [] } = {},
) {
  out.firstUserMessage ??= text
  out.user += 1
  const content = [{ type: 'input_text', text }]
  const kinds = ['user.text']
  pasted.forEach(({ png }, index) => {
    content.push(
      { type: 'input_text', text: `<image name=[Image #${index + 1}]>` },
      {
        type: 'input_image',
        image_url: `data:image/png;base64,${png.toString('base64')}`,
      },
      { type: 'input_text', text: '</image>' },
    )
    kinds.push('user.text', 'user.image', 'user.text')
  })
  return [
    {
      timestamp: iso(at),
      type: 'response_item',
      payload: {
        type: 'message',
        role: 'user',
        ...(labels ? labelled(content, kinds, turnId, at) : { content }),
      },
    },
    {
      timestamp: iso(at),
      type: 'event_msg',
      payload: {
        type: 'item_completed',
        thread_id: base.thread,
        turn_id: turnId,
        item: {
          type: 'UserMessage',
          id: `item_${hex(random, 16)}`,
          content: [
            { type: 'text', text, text_elements: [] },
            ...pasted.map(({ path }) => ({ type: 'local_image', path })),
          ],
        },
        completed_at_ms: at,
      },
    },
  ]
}

/**
 * The usage of a turn's responses (`last`, drawn unless given), added to
 * the running totals Codex keeps.
 */
function tokenCountRow(state, out, at, last = codexUsage(state.random)) {
  for (const [field, value] of Object.entries(last))
    state.totals[field] = (state.totals[field] ?? 0) + value
  out.usage.input += last.input_tokens
  out.usage.output += last.output_tokens
  out.usage.cacheRead += last.cached_input_tokens
  out.usage.cacheWrite += last.cache_write_input_tokens
  return {
    timestamp: iso(at),
    type: 'event_msg',
    payload: {
      type: 'token_count',
      info: {
        total_token_usage: { ...state.totals },
        last_token_usage: last,
        model_context_window: state.contextWindow ?? 272000,
      },
      rate_limits: null,
    },
  }
}

/**
 * Renders turns the way a paginated Codex rollout records them (the
 * library's paginated.jsonl): the user message as a model input item and as a
 * completed UserMessage, tool calls as function calls, replies as completed
 * AgentMessage items, and token usage after each turn.
 */
export function codexTurns(base, turns, state) {
  const out = rendered([base.model])
  const row = (type, payload) => ({ timestamp: iso(state.at), type, payload })
  const completed = (turnId, item) =>
    row('event_msg', {
      type: 'item_completed',
      thread_id: base.thread,
      turn_id: turnId,
      item,
      completed_at_ms: state.at,
    })
  for (const turn of turns) {
    later(state, 20, 240)
    const turnId = uuid7(state.random, state.at)
    out.rows.push(
      row('turn_context', {
        cwd: base.cwd,
        model: base.model,
        turn_id: turnId,
      }),
    )
    out.rows.push(
      ...promptRows(base, turnId, turn.user, state.at, state.random, out),
    )
    turn.steps.forEach((step, index) => {
      later(state, 4, 40)
      if (step.text) {
        out.rows.push(
          completed(turnId, {
            type: 'AgentMessage',
            id: `item_${hex(state.random, 16)}`,
            content: [{ type: 'Text', text: step.text }],
            phase:
              index === turn.steps.length - 1 ? 'final_answer' : 'commentary',
          }),
        )
        out.assistant += 1
        return
      }
      const callId = `call_${chars(state.random, ALNUM, 24)}`
      if (step.tool === 'write') {
        // Codex writes files with its apply_patch tool, a custom tool whose
        // input is the patch itself.
        const added = step.content.split('\n').map((line) => `+${line}`)
        out.rows.push(
          row('response_item', {
            type: 'custom_tool_call',
            status: 'completed',
            call_id: callId,
            name: 'apply_patch',
            input: [
              '*** Begin Patch',
              `*** Add File: ${step.arg}`,
              ...added,
              '*** End Patch',
              '',
            ].join('\n'),
          }),
        )
        later(state, 1, 30)
        out.rows.push(
          row('response_item', {
            type: 'custom_tool_call_output',
            call_id: callId,
            output: JSON.stringify({
              output: step.out,
              metadata: { exit_code: 0, duration_seconds: 0.1 },
            }),
          }),
        )
        return
      }
      const command =
        step.tool === 'run' ? step.arg : `sed -n '1,200p' ${step.arg}`
      out.rows.push(
        row('response_item', {
          type: 'function_call',
          id: `fc_${hex(state.random, 24)}`,
          call_id: callId,
          name: 'shell',
          arguments: JSON.stringify({
            command: ['bash', '-lc', command],
            workdir: base.cwd,
          }),
        }),
      )
      later(state, 1, 30)
      out.rows.push(
        row('response_item', {
          type: 'function_call_output',
          call_id: callId,
          output: step.out,
        }),
      )
    })
    out.rows.push(tokenCountRow(state, out, state.at))
  }
  return out
}

/**
 * One task as Codex Desktop writes it from 0.165 on: the records that open
 * it, the person's messages, the agent's work and replies, the usage, and
 * the record that ends it. Codex writes its own window on that last
 * record: `started_at` and `completed_at` in Unix seconds, `duration_ms`.
 *
 * In order: `thread_settings_applied` for each of `task.settings` (when
 * the person came back to the thread or changed a setting);
 * `task_started`; with `task.context`, the developer and context items
 * Codex puts in and `world_state`;
 * `turn_context`; with `task.appsPage`, two `function_call_output` records
 * about the app's open page, with no `call_id` and no call (Codex writes
 * them at some task starts, before the person's message); then
 * `task.events`; then `token_count` and `task_complete`, or
 * `turn_aborted` and the `<turn_aborted>` item when `task.end.aborted`.
 * With `base.labels`, the model input messages say who wrote each block,
 * as Codex does from 0.150, and the context starts with the project's
 * AGENTS.md; without it they are written as before 0.150.
 *
 * `task.startedAt` is a whole second (Codex's `started_at`). Every other
 * time is in seconds after it: `settings` are before 0 (a number, or
 * `{ at, serviceTier }` for a record that also names the service tier),
 * each event has an `at`, and `task.end.at` is `completed_at`. Events
 * are `{ at, prompt, pasted }` (a message from the person, `pasted` as in
 * `promptRows`), `{ at, say, final }`
 * (a reply),
 * `{ at, shell, output, took }` (a shell call, its output `took` seconds
 * later), `{ at, patch, lines, output, took }` (apply_patch adding a
 * file) and `{ at, exec, output, took, ran }` (a call of the exec tool
 * newer Codex versions run commands with: its output `took` seconds later,
 * and for each `{ line, output, exit, ends }` of `ran` the record Codex
 * writes when that command ends, `ends` seconds after the call, under an ID
 * of its own that names no call; it can end after the call has answered). Nothing may come after `task.end.at`, so the task's last work is
 * at `completed_at`. `task.usage` is the `last_token_usage` Codex writes
 * at the end, in its own fields; without it the usage is drawn.
 */
export function codexDesktopTask(base, task, state) {
  const out = rendered([base.model])
  const turnId = uuid7(state.random, task.startedAt)
  const time = (seconds) => task.startedAt + seconds * 1000
  const row = (seconds, type, payload) => ({
    timestamp: iso(time(seconds)),
    type,
    payload,
  })
  const message = (seconds, role, text) =>
    row(seconds, 'response_item', {
      type: 'message',
      role,
      content: [{ type: 'input_text', text }],
    })
  const completed = (seconds, item) =>
    row(seconds, 'event_msg', {
      type: 'item_completed',
      thread_id: base.thread,
      turn_id: turnId,
      item,
      completed_at_ms: time(seconds),
    })
  const { end } = task
  const last = Math.max(
    ...task.events.map(
      (event) =>
        event.at +
        Math.max(event.took ?? 0, ...(event.ran ?? []).map((run) => run.ends)),
    ),
  )
  if (task.startedAt % 1000 !== 0 || last > end.at)
    throw new Error('a task starts on a whole second and ends after its work')

  for (const setting of task.settings ?? []) {
    const { at, serviceTier } =
      typeof setting === 'number' ? { at: setting } : setting
    out.rows.push(
      row(at, 'event_msg', {
        type: 'thread_settings_applied',
        thread_id: base.thread,
        thread_settings: {
          model: base.model,
          ...(serviceTier && { service_tier: serviceTier }),
        },
      }),
    )
  }
  out.rows.push(
    row(0, 'event_msg', {
      type: 'task_started',
      turn_id: turnId,
      root_turn_id: turnId,
      started_at: time(0) / 1000,
      model_context_window: state.contextWindow ?? 272000,
      collaboration_mode_kind: 'default',
      turn_attribution: 'user',
    }),
  )
  const environment = `<environment_context>\n  <cwd>${base.cwd}</cwd>\n  <approval_policy>on-request</approval_policy>\n  <sandbox_mode>workspace-write</sandbox_mode>\n  <shell>zsh</shell>\n</environment_context>`
  if (task.context) {
    out.rows.push(
      message(
        0,
        'developer',
        '<permissions instructions>\nFilesystem sandboxing defines which files can be read or written. The sandbox is workspace-write.\n</permissions instructions>',
      ),
      message(
        0,
        'developer',
        '<apps_instructions>\nThe person may have an app page open beside the thread.\n</apps_instructions>',
      ),
      row(0, 'response_item', {
        type: 'additional_tools',
        id: `tools_${hex(state.random, 16)}`,
        role: 'developer',
        tools: ['codex_apps'],
      }),
      base.labels
        ? // The project's AGENTS.md and the environment, in one message
          // Codex labels as its own, with no other metadata.
          row(0, 'response_item', {
            type: 'message',
            role: 'user',
            ...labelled(
              [
                {
                  type: 'input_text',
                  text: `# AGENTS.md instructions for ${base.cwd}\n\n<INSTRUCTIONS>\n${AGENTS_MD}\n</INSTRUCTIONS>`,
                },
                {
                  type: 'input_text',
                  text: environment,
                },
              ],
              ['agents_md.instructions', 'environments.environment_context'],
              turnId,
              time(0),
            ),
          })
        : message(0, 'user', environment),
      row(0, 'world_state', {
        full: true,
        state: {
          agents_md: {
            directory: base.cwd,
            text: base.labels ? AGENTS_MD : '',
          },
          apps_instructions: '',
          cloud_skills: [],
          collaboration_mode: {
            instructions: '',
            mode: 'default',
            model: base.model,
          },
        },
      }),
    )
  }
  out.rows.push(
    row(0, 'turn_context', {
      cwd: base.cwd,
      model: base.model,
      turn_id: turnId,
    }),
  )
  if (task.appsPage)
    for (const [name, output] of [
      ['codex_apps_open_page', 'No app page is open.'],
      ['codex_apps_selected_page_part_1_of_1', 'Nothing is selected.'],
    ])
      out.rows.push(
        row(0, 'response_item', {
          type: 'function_call_output',
          id: `item_${hex(state.random, 16)}`,
          internal_chat_message_metadata_passthrough: {},
          name,
          namespace: 'agent',
          output,
        }),
      )

  let reply = null
  for (const event of task.events) {
    if (event.prompt !== undefined) {
      out.rows.push(
        ...promptRows(
          base,
          turnId,
          event.prompt,
          time(event.at),
          state.random,
          out,
          { labels: base.labels, pasted: event.pasted },
        ),
      )
    } else if (event.say !== undefined) {
      out.rows.push(
        completed(event.at, {
          type: 'AgentMessage',
          id: `item_${hex(state.random, 16)}`,
          content: [{ type: 'Text', text: event.say }],
          phase: event.final ? 'final_answer' : 'commentary',
        }),
      )
      out.assistant += 1
      reply = event.say
    } else if (event.patch !== undefined) {
      const callId = `call_${chars(state.random, ALNUM, 24)}`
      out.rows.push(
        row(event.at, 'response_item', {
          type: 'custom_tool_call',
          status: 'completed',
          call_id: callId,
          name: 'apply_patch',
          input: [
            '*** Begin Patch',
            `*** Add File: ${event.patch}`,
            ...event.lines.map((line) => `+${line}`),
            '*** End Patch',
            '',
          ].join('\n'),
        }),
        row(event.at + event.took, 'response_item', {
          type: 'custom_tool_call_output',
          call_id: callId,
          output: JSON.stringify({
            output: event.output,
            metadata: { exit_code: 0, duration_seconds: 0.1 },
          }),
        }),
      )
    } else if (event.exec !== undefined) {
      const callId = `call_${chars(state.random, ALNUM, 24)}`
      const steps = [
        [
          event.at,
          row(event.at, 'response_item', {
            type: 'custom_tool_call',
            status: 'completed',
            call_id: callId,
            name: 'exec',
            input: event.exec,
          }),
        ],
        [
          event.at + event.took,
          row(event.at + event.took, 'response_item', {
            type: 'custom_tool_call_output',
            call_id: callId,
            output: event.output,
          }),
        ],
        ...event.ran.map((run) => [
          event.at + run.ends,
          completed(event.at + run.ends, {
            type: 'CommandExecution',
            id: `exec-${uuid7(state.random, time(event.at + run.ends))}`,
            command: ['/bin/zsh', '-lc', run.line],
            cwd: base.cwd,
            aggregated_output: run.output,
            exit_code: run.exit,
            duration: {
              secs: Math.floor(run.ends),
              nanos: Math.round((run.ends % 1) * 1e9),
            },
            parsed_cmd: [{ type: 'unknown', cmd: run.line }],
            process_id: String(parseInt(hex(state.random, 4), 16)),
            source: 'unified_exec_startup',
            status: run.exit === 0 ? 'completed' : 'failed',
          }),
        ]),
      ]
      // In time order; a record written as another is keeps its place.
      steps.sort((a, b) => a[0] - b[0])
      out.rows.push(...steps.map(([, record]) => record))
    } else {
      const callId = `call_${chars(state.random, ALNUM, 24)}`
      out.rows.push(
        row(event.at, 'response_item', {
          type: 'function_call',
          id: `fc_${hex(state.random, 24)}`,
          call_id: callId,
          name: 'shell',
          arguments: JSON.stringify({
            command: ['bash', '-lc', event.shell],
            workdir: base.cwd,
          }),
        }),
        row(event.at + event.took, 'response_item', {
          type: 'function_call_output',
          call_id: callId,
          output: event.output,
        }),
      )
    }
  }

  out.rows.push(tokenCountRow(state, out, time(end.at), task.usage))
  const window = {
    turn_id: turnId,
    root_turn_id: turnId,
    started_at: time(0) / 1000,
    completed_at: time(end.at) / 1000,
    duration_ms: end.at * 1000,
  }
  if (end.aborted) {
    out.rows.push(
      row(end.at, 'event_msg', {
        type: 'turn_aborted',
        ...window,
        reason: 'interrupted',
      }),
      message(
        end.at,
        'user',
        '<turn_aborted>\nThe user interrupted the previous turn on purpose. Any running commands were stopped.\n</turn_aborted>',
      ),
    )
  } else {
    out.rows.push(
      row(end.at, 'event_msg', {
        type: 'task_complete',
        ...window,
        time_to_first_token_ms: between(state.random, 800, 3000),
        last_agent_message: reply,
      }),
    )
  }
  state.at = time(end.at)
  return out
}

/** `sessions/YYYY/MM/DD/rollout-<local time>-<thread>[_<rollout>].jsonl[.zst]`. */
export function codexFile(
  ctx,
  at,
  name,
  { archived = false, compressed = false } = {},
) {
  const { folder, stamp } = codexStamp(at)
  const file = `rollout-${stamp}-${name}.jsonl${compressed ? '.zst' : ''}`
  return archived
    ? path.join(ctx.roots.codex, 'archived_sessions', file)
    : path.join(ctx.roots.codex, 'sessions', folder, file)
}

export function writeCodexRollout(c, file, rows) {
  const bytes = file.endsWith('.zst') ? zstd(rows) : jsonl(rows)
  put(c.ctx, 'codex', 'conversation', file, bytes, c.state.at)
  c.files.push(file)
}

/**
 * A one-file Codex thread; rollouts older than a month are compressed,
 * and so is one written with `compressed`.
 */
export function writeCodex(
  c,
  turns,
  { model, archived = false, edit, compressed: zst } = {},
) {
  const thread = uuid7(c.random, c.start)
  const base = {
    thread,
    cwd: c.cwd,
    model: model ?? pick(c.random, MODELS.codex),
    desktop: c.random() < 0.3,
  }
  c.state.totals = {}
  const out = codexTurns(base, turns, c.state)
  count(c, out)
  const rows = [codexMeta(base, c.start), ...out.rows]
  edit?.(rows)
  const compressed = zst ?? (archived || c.start < dayAt(c.ctx.today, 30, 0, 0))
  const file = codexFile(c.ctx, c.start, thread, { archived, compressed })
  writeCodexRollout(c, file, rows)
  finish(c, thread)
  return { file, thread, rows }
}
