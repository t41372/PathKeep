/**
 * Responsibilities: the conversations that pin down what Records search
 * reads, one per tool, each with a word of its own in every kind of text its
 * format has (what the person typed, the agent's reply, its thinking, the
 * command line of the tool's own shell tool, another tool call's input, a
 * tool's output, text a tool, hook or the system put in, an attachment, a
 * metadata field); and the two conversations a tool update is later
 * simulated on (`changeAgentFormat`).
 * Not responsible for: what search should find in them (the specs), the
 * plain formats (formats/).
 */

import { createHash } from 'node:crypto'
import path from 'node:path'
import { MODELS, PI_MODELS, TEMPLATES, turnsFrom } from '../bank.mjs'
import {
  ALNUM,
  chars,
  dayAt,
  hex,
  iso,
  jsonl,
  later,
  uuid4,
  uuid7,
} from '../basics.mjs'
import { begin, count, findable, finish, mark, put, word } from '../context.mjs'
import { writeClaude } from '../formats/claude-code.mjs'
import { writeCodex } from '../formats/codex.mjs'
import {
  deepseekBytes,
  deepseekFile,
  deepseekHeader,
  deepseekSession,
  deepseekTurns,
} from '../formats/deepseek.mjs'
import { piFile, piHeader, piTurns } from '../formats/pi.mjs'

/** The kinds of text a conversation file holds, in the order the facts list them. */
export const TEXT_KINDS = [
  'person',
  'assistant',
  'thinking',
  'shellCommand',
  'personCommand',
  'toolInput',
  'toolOutput',
  'injected',
  'attachment',
  'metadata',
]

/**
 * Draws the conversation's words; `natural` is each one in presentable
 * data. The person's, the reply's and the thinking's are words a reader of
 * the conversation sees (`c.words`); the rest only go in the scene's facts.
 * A format without some kind of text leaves that kind's list empty.
 * `toolInput` words go in file contents a tool was asked to write, never in
 * a path or a tool's name, which the read model may keep.
 */
function wordsFor(c) {
  const words = Object.fromEntries(TEXT_KINDS.map((kind) => [kind, []]))
  const take = (kind, natural) => {
    const value = ['person', 'assistant', 'thinking'].includes(kind)
      ? word(c, natural)
      : findable(c.ctx, c.key, c.random, natural)
    if (value !== null) words[kind].push(value)
    return value
  }
  return { words, take }
}

/** Seeded bytes that look like what a provider signs or encrypts. */
const opaque = (random, bytes) =>
  Buffer.from(hex(random, bytes * 2), 'hex').toString('base64')

/** The file the Claude Code agent writes, the tool-input word marked in it. */
const fixedWriter = (marked) =>
  [
    'use std::{fs::File, io};',
    '',
    'pub fn write_statement(file: File, rows: &[Row]) -> io::Result<()> {',
    '    let mut writer = csv::Writer::from_writer(file);',
    '    write_rows(&mut writer, rows)?;',
    `    // Flush before the writer is dropped, or the last row is lost${marked}.`,
    '    writer.flush()?;',
    '    Ok(())',
    '}',
  ].join('\n')

/**
 * Claude Code: thinking with its signature, a Bash call (the command in
 * `input.command`) whose result is also in `toolUseResult`, a Write call
 * with the file's contents, a system reminder in an `isMeta` record, a
 * hook's line in a `system` record, lines selected in the IDE as an
 * `attachment` record, and the branch in every record's `gitBranch`.
 */
function claudeScope(ctx) {
  const c = begin(
    ctx,
    'claude-search-scope',
    'claude-code',
    'ledger',
    dayAt(ctx.today, 2, 10, 20),
  )
  const { words, take } = wordsFor(c)
  const person = take('person', 'ledger export')
  const assistant = take('assistant', 'flush()')
  const thinking = take('thinking', 'never flushed')
  const shell = take('shellCommand', '--nocapture')
  const toolInput = take('toolInput', 'write_statement')
  const toolOutput = take('toolOutput', 'last_row_survives')
  const reminder = take('injected', 'linter')
  const hook = take('injected', 'PostToolUse')
  const attachment = take('attachment', 'write_rows')
  const branch = take('metadata', 'flush-last-row')
  const output = [
    'running 1 test',
    'test export::csv::tests::last_row_survives ... FAILED',
    '',
    'failures:',
    '',
    '---- export::csv::tests::last_row_survives stdout ----',
    "thread 'export::csv::tests::last_row_survives' panicked at src/export/csv.rs:112:9:",
    `assertion failed: rows.len() == 3${mark(c, toolOutput)}`,
    '',
    'failures:',
    '    export::csv::tests::last_row_survives',
    '',
    'test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 41 filtered out',
  ].join('\n')
  const turns = [
    {
      user: `The ledger export drops the last row of every statement. Find out why${mark(c, person)}.`,
      steps: [
        {
          tool: 'run',
          arg: `cargo test -p ledger export::csv -- ${shell}`,
          out: output,
        },
        {
          tool: 'write',
          arg: 'src/export/statement.rs',
          content: fixedWriter(mark(c, toolInput)),
          out: `File created successfully at: ${path.join(c.cwd, 'src/export/statement.rs')}`,
        },
        {
          text: `The CSV writer was dropped before its buffer was flushed, so the last row never reached the file. It now calls flush() before it returns${mark(c, assistant)}.`,
        },
      ],
    },
  ]
  writeClaude(c, turns, {
    model: MODELS['claude-code'][1],
    edit: (rows, base) => {
      const envelope = (type, at, fields) => ({
        parentUuid: null,
        isSidechain: false,
        cwd: base.cwd,
        sessionId: base.sessionId,
        version: rows[0].version,
        entrypoint: 'cli',
        type,
        ...fields,
        uuid: uuid4(c.random),
        timestamp: at,
      })
      // Inserted records join the parentUuid chain where they stand.
      const insert = (index, added) => {
        added[0].parentUuid = rows[index - 1].uuid
        for (let at = 1; at < added.length; at += 1)
          added[at].parentUuid = added[at - 1].uuid
        if (rows[index]) rows[index].parentUuid = added.at(-1).uuid
        rows.splice(index, 0, ...added)
      }
      // Thinking is its own record of the response that then calls the tool.
      const call = rows.findIndex(
        (row) => row.message?.content?.[0]?.type === 'tool_use',
      )
      insert(call, [
        envelope('assistant', rows[call].timestamp, {
          message: {
            ...rows[call].message,
            content: [
              {
                type: 'thinking',
                thinking: `The last row is missing only when the statement ends without a newline. That points at a writer that is never flushed${mark(c, thinking)}.`,
                signature: opaque(c.random, 96),
              },
            ],
          },
        }),
      ])
      const result = rows.findIndex(
        (row) => row.message?.content?.[0]?.type === 'tool_result',
      )
      rows[result].toolUseResult = {
        stdout: output,
        stderr: '',
        interrupted: false,
        isImage: false,
      }
      const wrote = rows.findLastIndex(
        (row) => row.message?.content?.[0]?.type === 'tool_result',
      )
      rows[wrote].toolUseResult = {
        type: 'create',
        filePath: path.join(base.cwd, 'src/export/statement.rs'),
        content: fixedWriter(mark(c, toolInput)),
        structuredPatch: [],
      }
      const at = rows[result].timestamp
      insert(result + 1, [
        envelope('user', at, {
          isMeta: true,
          message: {
            role: 'user',
            content: [
              {
                type: 'text',
                text: `<system-reminder>\nsrc/export/csv.rs was changed by the user or a linter after you read it. Take the change into account${mark(c, reminder)}.\n</system-reminder>`,
              },
            ],
          },
        }),
        envelope('system', at, {
          subtype: 'informational',
          content: `PostToolUse:Bash hook: cargo fmt --check found nothing to change${mark(c, hook)}`,
          level: 'info',
          isMeta: false,
          toolUseID: rows[call + 1].message.content[0].id,
        }),
        envelope('attachment', at, {
          attachment: {
            type: 'selected_lines_in_ide',
            filename: path.join(base.cwd, 'src/export/csv.rs'),
            displayPath: 'src/export/csv.rs',
            lineStart: 104,
            lineEnd: 106,
            content: `    let mut writer = csv::Writer::from_writer(file);\n    write_rows(&mut writer, rows)?;${mark(c, attachment, [' // ', ''])}\n    Ok(())`,
          },
        }),
      ])
      for (const row of rows) row.gitBranch = `fix/${branch}`
    },
  })
  return { conversation: c.key, words }
}

/**
 * Codex: the permissions and AGENTS.md text Codex puts in as developer and
 * user items before the first prompt, a reasoning item with its summary and
 * encrypted content, a shell call (the command in `arguments.command`) and
 * its output, an apply_patch call whose patch adds a file, and the branch in
 * `session_meta.git`. Codex keeps no attachment text.
 */
function codexScope(ctx) {
  const c = begin(
    ctx,
    'codex-search-scope',
    'codex',
    'tidepool',
    dayAt(ctx.today, 3, 14, 35),
  )
  const { words, take } = wordsFor(c)
  const person = take('person', 'retries forever')
  const assistant = take('assistant', 'backoff')
  const thinking = take('thinking', 'counter')
  const shell = take('shellCommand', 'retry::tests')
  const toolInput = take('toolInput', 'stops_after_five_attempts_on_429')
  const toolOutput = take('toolOutput', 'gives_up_after_five')
  // Codex writes this text in every conversation.
  const permissions = take('injected', null)
  const instructions = take('injected', 'CHANGES.md')
  const branch = take('metadata', 'retry-after-limit')
  const output = [
    'running 1 test',
    'test retry::tests::gives_up_after_five ... FAILED',
    '',
    "thread 'retry::tests::gives_up_after_five' panicked at src/retry.rs:57:9:",
    `assertion failed: attempts <= 5${mark(c, toolOutput)}`,
    '',
    'test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 18 filtered out',
  ].join('\n')
  const turns = [
    {
      user: `The tidepool sync job retries forever when the API answers 429${mark(c, person)}.`,
      steps: [
        {
          tool: 'run',
          arg: `cargo test -p tidepool-sync ${shell}`,
          out: output,
        },
        {
          tool: 'write',
          arg: 'tests/retry_limit.rs',
          content: [
            '#[tokio::test]',
            'async fn stops_after_five_attempts_on_429() {',
            '    let server = MockServer::always(429).with_retry_after(1);',
            `    // Retry-After must not reset the attempt counter${mark(c, toolInput)}.`,
            '    assert_eq!(sync_once(&server).await.attempts, 5);',
            '}',
          ].join('\n'),
          out: 'Success. Updated the following files:\nA tests/retry_limit.rs\n',
        },
        {
          text: `The backoff resets whenever a 429 comes with Retry-After, so the attempt counter never reaches the limit. It now counts every attempt and stops after five${mark(c, assistant)}.`,
        },
      ],
    },
  ]
  writeCodex(c, turns, {
    edit: (rows) => {
      const [meta] = rows
      meta.payload.git = {
        commit_hash: hex(c.random, 40),
        branch: `fix/${branch}`,
        repository_url: 'git@github.com:example/tidepool.git',
      }
      const item = (role, text) => ({
        timestamp: meta.timestamp,
        type: 'response_item',
        payload: {
          type: 'message',
          role,
          content: [{ type: 'input_text', text }],
        },
      })
      rows.splice(
        1,
        0,
        item(
          'developer',
          `<permissions instructions>\nFilesystem sandboxing defines which files can be read or written. The sandbox is workspace-write${mark(c, permissions)}.\n</permissions instructions>`,
        ),
        item(
          'user',
          `# AGENTS.md instructions for ${meta.payload.cwd}\n\n<INSTRUCTIONS>\nRun cargo fmt and cargo clippy before you say a change is done${c.ctx.presentable ? `, and note each fix in ${instructions}` : ` (${instructions})`}.\n</INSTRUCTIONS>`,
        ),
        item(
          'user',
          `<environment_context>\n  <cwd>${meta.payload.cwd}</cwd>\n  <approval_policy>on-request</approval_policy>\n  <sandbox_mode>workspace-write</sandbox_mode>\n  <shell>zsh</shell>\n</environment_context>`,
        ),
      )
      const call = rows.findIndex(
        (row) => row.payload?.type === 'function_call',
      )
      const summary = `**Looking at the retry loop**\n\nThe counter is reset in the Retry-After branch, which is the one a 429 takes${mark(c, thinking)}.`
      rows.splice(
        call,
        0,
        {
          timestamp: rows[call].timestamp,
          type: 'response_item',
          payload: {
            type: 'reasoning',
            summary: [{ type: 'summary_text', text: summary }],
            content: null,
            encrypted_content: `gAAAAA${opaque(c.random, 180)}`,
          },
        },
        {
          timestamp: rows[call].timestamp,
          type: 'event_msg',
          payload: { type: 'agent_reasoning', text: summary },
        },
      )
    },
  })
  return { conversation: c.key, words }
}

/**
 * pi: a thinking block with its signature, a bash call (the command in
 * `arguments.command`) and its result, a write call with the file's
 * contents, a command the person ran with `!` (`bashExecution`, its
 * `command` and its `output`), an extension's message to the model
 * (`custom_message`) and an extension's own state (`custom`, never sent to
 * the model). pi keeps no attachment text.
 */
function piScope(ctx) {
  const c = begin(
    ctx,
    'pi-search-scope',
    'pi',
    'infra-scripts',
    dayAt(ctx.today, 4, 15, 5),
  )
  const { words, take } = wordsFor(c)
  const person = take('person', 'staging host')
  const assistant = take('assistant', '41 more days')
  const thinking = take('thinking', 'left out')
  const shell = take('shellCommand', 'Skipping')
  const ran = take('personCommand', '--no-pager')
  const toolInput = take('toolInput', 'last 30 days')
  const toolOutput = take('toolOutput', 'not yet due')
  const ranOutput = take('toolOutput', 'certbot-renew.timer')
  const injected = take('injected', 'other hosts')
  const state = take('metadata', 'certbot-notes')
  const turns = [
    {
      user: `Why did the certificate renewal skip the staging host last night${mark(c, person)}?`,
      steps: [
        {
          tool: 'run',
          arg: `journalctl -u certbot-renew --since yesterday | grep ${shell}`,
          out: `Nov 21 03:00:12 staging certbot[4121]: Skipping staging.example.net: not yet due for renewal${mark(c, toolOutput)}\nNov 21 03:00:12 staging certbot[4121]: 0 renewed, 1 skipped`,
        },
        {
          tool: 'write',
          arg: 'notes/certbot-renewal.md',
          content: `# Certificate renewal\n\nCertbot renews a certificate only in its last 30 days, so a host with 41 days left is skipped on purpose${mark(c, toolInput)}.\n`,
          out: 'Successfully wrote 142 bytes to notes/certbot-renewal.md',
        },
        {
          text: `It was skipped on purpose: the certificate is valid for 41 more days and certbot renews only in the last 30${mark(c, assistant)}.`,
        },
      ],
    },
  ]
  const base = { id: uuid7(c.random, c.start), model: PI_MODELS[0] }
  const rows = piHeader(c, base)
  const out = piTurns(base, turns, c.state)
  count(c, out)
  const call = out.rows.find((row) =>
    row.message?.content?.some((block) => block.type === 'toolCall'),
  )
  call.message.content.unshift({
    type: 'thinking',
    thinking: `The log for last night should say why the staging host was left out${mark(c, thinking)}.`,
    thinkingSignature: opaque(c.random, 96),
  })
  rows.push(...out.rows)
  const entry = (type, fields) => {
    later(c.state, 1, 5)
    const id = hex(c.random, 8)
    const value = {
      type,
      id,
      parentId: c.state.parent,
      timestamp: iso(c.state.at),
      ...fields,
    }
    c.state.parent = id
    return value
  }
  rows.push(
    entry('custom', {
      customType: 'git-status',
      data: { branch: `ops/${state}`, dirty: false },
    }),
    entry('custom_message', {
      customType: 'todo-reminder',
      content: `Open items: check the renewal timer on the other hosts too${mark(c, injected)}.`,
      display: true,
    }),
    entry('message', {
      message: {
        role: 'bashExecution',
        command: `systemctl list-timers certbot-renew.timer --no-pager${mark(c, ran, [' | grep ', ''])}`,
        output: `Sun 2026-11-23 03:00:00 UTC 13h left Sat 2026-11-22 03:00:12 UTC 10h ago certbot-renew.timer certbot-renew.service${mark(c, ranOutput)}`,
        exitCode: 0,
        cancelled: false,
        truncated: false,
        timestamp: c.state.at,
      },
    }),
  )
  const file = piFile(ctx, c.cwd, c.start, base.id)
  put(ctx, 'pi', 'conversation', file, jsonl(rows), c.state.at)
  c.files.push(file)
  finish(c, base.id)
  return { conversation: c.key, words }
}

/**
 * DeepSeek Harness: a CSV the person attached (its object under
 * `attachments/v1/file-objects`), context the harness put in as a developer
 * message and as a user message whose source is not the person, a reasoning
 * block, a bash call (the command in `arguments.command`) and its result, a
 * write call with the file's contents, and the session's `agentPreset`.
 */
function deepseekScope(ctx) {
  const c = begin(
    ctx,
    'deepseek-search-scope',
    'deepseek',
    'ledger',
    dayAt(ctx.today, 5, 17, 45),
  )
  const { words, take } = wordsFor(c)
  const person = take('person', "bank's total")
  const assistant = take('assistant', 'sums match')
  const thinking = take('thinking', 'counted twice')
  const shell = take('shellCommand', 'itemize')
  const toolInput = take('toolInput', 'in_month')
  const toolOutput = take('toolOutput', 'bank total')
  const developer = take('injected', 'writes outside')
  const context = take('injected', 'working directory')
  const attachment = take('attachment', 'statement-2026-10.csv')
  const preset = take('metadata', 'bookkeeper')
  const turns = [
    {
      user: `The October statement I attached does not add up to the bank's total${mark(c, person)}.`,
      steps: [
        {
          tool: 'run',
          arg: `python3 -m ledger.check statement-2026-10.csv --${shell}`,
          out: `rows: 212\nsum: 18,402.55\nbank total: 18,415.05\ndifference: 12.50 on 2026-10-01${mark(c, toolOutput)}`,
        },
        {
          tool: 'write',
          arg: 'ledger/cutoff.py',
          content: `def in_month(day, start, end):\n    # The first of the month belongs to that month only${mark(c, toolInput)}.\n    return start <= day < end\n`,
          out: 'Wrote 112 bytes to ledger/cutoff.py',
        },
        {
          text: `The first of October is counted in September too: the cut-off uses < where it needs <=. With that fixed the sums match${mark(c, assistant)}.`,
        },
      ],
    },
  ]
  const base = deepseekSession(c)
  c.state.seq = 0
  c.state.turn = 0
  const out = deepseekTurns(base, turns, c.state)
  count(c, out)
  const [frame] = out.frames
  const csv = Buffer.from(
    `date,account,amount\n2026-10-01,cash,12.50\n2026-10-02,card,-40.00\n# exported by ledger for the October check${mark(c, attachment)}\n`,
  )
  const digest = createHash('sha256').update(csv).digest('hex')
  put(
    ctx,
    'deepseek',
    'attachment',
    path.join(
      ctx.roots.deepseek,
      'attachments',
      'v1',
      'file-objects',
      digest.slice(0, 2),
      digest,
    ),
    csv,
    c.start,
  )
  const asked = frame.findIndex((event) => event.type === 'user/message')
  frame[asked].data.content.push({
    type: 'file',
    attachment: {
      attachmentId: `sha256:${digest}`,
      bytes: csv.length,
      name: 'statement-2026-10.csv',
      mediaType: 'text/csv',
    },
  })
  const message = (type, role, kind, text) => {
    const data = {
      id: `msg_${hex(c.random, 16)}`,
      role,
      source: { kind },
      content: [{ type: 'text', text }],
    }
    return {
      type,
      seq: 0,
      time: frame[asked].time,
      data: type === 'user/message' ? data : { message: data },
      surfaceOp: 'append',
    }
  }
  frame.splice(
    asked,
    0,
    message(
      'developer/message',
      'developer',
      'runtime-context',
      `Work in ${base.cwd}. Ask before you run anything that writes outside it${mark(c, developer)}.`,
    ),
    message(
      'user/message',
      'user',
      'runtime-context',
      `<environment>\nshell: zsh\ntoday: 2026-11-18\n</environment>\nThe person's files are in the working directory${mark(c, context)}.`,
    ),
  )
  const reply = frame.findLast(
    (event) =>
      event.type === 'assistant/message' &&
      event.data.message.content.some((block) => block.type === 'text'),
  )
  reply.data.message.content.unshift({
    type: 'reasoning',
    text: `A difference of exactly one day's amount means a boundary is counted twice${mark(c, thinking)}.`,
  })
  frame.forEach((event, index) => {
    event.seq = index
  })
  const header = { ...deepseekHeader(base, 4), agentPreset: preset }
  const file = deepseekFile(ctx, base, 'session.v4.jsonl.zstd')
  put(
    ctx,
    'deepseek',
    'conversation',
    file,
    deepseekBytes(header, out.frames),
    c.state.at,
  )
  c.files.push(file)
  finish(c, base.id)
  return { conversation: c.key, words }
}

/** One conversation per tool; see `AgentScenes.searchScope`. */
export function searchScopeScene(ctx) {
  return {
    'claude-code': claudeScope(ctx),
    codex: codexScope(ctx),
    pi: piScope(ctx),
    deepseek: deepseekScope(ctx),
  }
}

/**
 * Two ordinary conversations in plain files, Claude Code and Codex, that
 * `changeAgentFormat` later appends records of a newer format to.
 */
export function formatChangeScene(ctx) {
  const claude = begin(
    ctx,
    'claude-format-change',
    'claude-code',
    'notes-site',
    dayAt(ctx.today, 6, 9, 10),
  )
  writeClaude(
    claude,
    turnsFrom(
      TEMPLATES.filter((t) => t.stacks.includes('web'))[1].turns,
      word(claude, 'compact-mode'),
    ),
  )
  const codex = begin(
    ctx,
    'codex-format-change',
    'codex',
    'infra-scripts',
    dayAt(ctx.today, 6, 9, 40),
  )
  writeCodex(
    codex,
    turnsFrom(
      TEMPLATES.filter((t) => t.stacks.includes('ops'))[0].turns,
      word(codex, 'postgres'),
    ),
  )
  return { claude: claude.key, codex: codex.key }
}

/** Ids a newer Claude Code writes, for the records `changeAgentFormat` adds. */
export const claudeMessageId = (random) => `msg_01${chars(random, ALNUM, 22)}`
