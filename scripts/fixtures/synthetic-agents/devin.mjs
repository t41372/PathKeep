/**
 * Devin's history under a fake home, written from the agent-history
 * library's own test fixture
 * (src-tauri/crates/agent-history/tests/fixtures/devin/store.sql): Devin CLI
 * and Devin Desktop keep every local session in one SQLite database,
 * `devin/cli/sessions.db`, in WAL mode, and store.sql is its tables as
 * Devin defines them. The rows are made up here, in the shapes the
 * library's tests write.
 *
 * Two sessions. "Orchard survey" has a prompt, an edit call whose result
 * carries the file change, the answer the session ended on, an earlier
 * answer on another branch, and two subagents Devin keeps inside the session
 * (each its own root, the task it was given, its replies, and its head): a
 * short one, and one whose line runs past the reader's first window of rows,
 * with a few words only it wrote near its end. "Seedling inventory" is a
 * prompt and a reply. Dates are January 2026. No summary file: store.sql
 * covers none.
 *
 * Responsibilities: the database and the facts a spec needs to find what
 * is in it. Not responsible for: what PathKeep reads from it, or the other
 * tools' folders (generate.mjs, antigravity.mjs).
 */
import { DatabaseSync } from 'node:sqlite'
import { mkdirSync, readFileSync, rmSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const STORE = fileURLToPath(
  new URL(
    '../../../src-tauri/crates/agent-history/tests/fixtures/devin/store.sql',
    import.meta.url,
  ),
)

/** What the database holds, as a spec looks for it. */
export const DEVIN = {
  main: 'd0000000-0000-4000-8000-000000000001',
  other: 'd0000000-0000-4000-8000-000000000002',
  mainTitle: 'Orchard survey',
  otherTitle: 'Seedling inventory',
  prompt: 'Map the orchard and add the new plum tree.',
  /** The answer the session ended on: the main line's last row. */
  answer: 'The map now lists the plum tree.',
  /** An answer on a branch the session left: not on the main line. */
  earlier: 'An earlier draft of the map.',
  /** The edit call and the file it changed. */
  callId: 'call-map',
  callName: 'edit_file',
  file: 'map.txt',
  /** The line the edit added, as the change shows it. */
  added: '+plum',
  /** The subagent Devin keeps inside the session. */
  subagent: 'tree-counter',
  task: 'Count the trees in the east row.',
  subagentReply: 'There are seven trees in the east row.',
  /** The subagent with the long line, and the words only it wrote, near its end. */
  walker: 'row-walker',
  walkerTask: 'Walk the west rows and note anything odd.',
  walkerRows: 120,
  walkerWords: 'forked walnut',
  walkerLast: 'Walked all 120 west rows.',
  otherPrompt: 'Count the seedlings in the nursery.',
  otherReply: 'There are forty seedlings.',
}

/** 2026-01-10 09:00 UTC, in Unix seconds as Devin keeps times. */
const START = 1768035600

/**
 * Where the app looks for Devin under the fake home (`capture/defaults.rs`):
 * the XDG data folder, or on Windows the roaming app-data folder, which
 * under `CHB_AGENT_TOOLS_HOME` is the home itself.
 */
export function devinFolder(home) {
  const base =
    process.platform === 'win32' ? home : path.join(home, '.local', 'share')
  return path.join(base, 'devin', 'cli')
}

/** One `chat_message`: Devin's JSON for a message, as the library's tests write it. */
function message(id, role, source, content, extra = {}) {
  const { extensions, ...rest } = extra
  return JSON.stringify({
    message_id: id,
    role,
    content,
    metadata: {
      telemetry: { source },
      ...(role === 'user' ? { is_user_input: true } : {}),
      ...(role === 'assistant' ? { generation_model: 'sample-model' } : {}),
      ...(extensions ? { extensions } : {}),
    },
    ...rest,
  })
}

const subagentOf = { 'subagent/agent_id': DEVIN.subagent }

/** [session, node, parent, chat_message] in the order Devin wrote them. */
const NODES = [
  [DEVIN.main, 0, null, message('m-1', 'user', 'user', DEVIN.prompt)],
  [
    DEVIN.main,
    1,
    0,
    message('m-2', 'assistant', 'assistant', '', {
      tool_calls: [
        {
          id: DEVIN.callId,
          name: DEVIN.callName,
          arguments: { file_path: DEVIN.file },
        },
      ],
    }),
  ],
  [
    DEVIN.main,
    2,
    1,
    message('m-3', 'tool', 'tool_result', `Edited ${DEVIN.file}`, {
      tool_call_id: DEVIN.callId,
      extensions: {
        'chisel/tool_result_meta': { success: true },
        'chisel/file_operations': [
          {
            operation: 'edit',
            file_path: DEVIN.file,
            prev_contents: 'apple\npear\n',
            new_contents: 'apple\npear\nplum\n',
          },
        ],
      },
    }),
  ],
  [DEVIN.main, 3, 2, message('m-4', 'assistant', 'assistant', DEVIN.answer)],
  [DEVIN.main, 4, 0, message('m-5', 'assistant', 'assistant', DEVIN.earlier)],
  [
    DEVIN.main,
    5,
    null,
    message('m-6', 'user', 'subagent_task', DEVIN.task, {
      extensions: subagentOf,
    }),
  ],
  [
    DEVIN.main,
    6,
    5,
    message('m-7', 'assistant', 'assistant', DEVIN.subagentReply, {
      extensions: subagentOf,
    }),
  ],
  [DEVIN.other, 0, null, message('m-8', 'user', 'user', DEVIN.otherPrompt)],
  [
    DEVIN.other,
    1,
    0,
    message('m-9', 'assistant', 'assistant', DEVIN.otherReply),
  ],
]

/**
 * The long subagent's nodes after the others: its task, then a reply per
 * row, the words to find at row 110, and its head.
 */
function walkerNodes() {
  const of = { extensions: { 'subagent/agent_id': DEVIN.walker } }
  const first = 7
  const nodes = [
    [
      first,
      null,
      message('w-0', 'user', 'subagent_task', DEVIN.walkerTask, of),
    ],
  ]
  for (let row = 1; row <= DEVIN.walkerRows; row += 1) {
    const text =
      row === DEVIN.walkerRows
        ? DEVIN.walkerLast
        : row === 110
          ? `Row ${row} of the west side: a ${DEVIN.walkerWords} among the apples.`
          : `Row ${row} of the west side: ${row % 9} apple trees.`
    nodes.push([
      first + row,
      first + row - 1,
      message(`w-${row}`, 'assistant', 'assistant', text, of),
    ])
  }
  return nodes
}

/** Writes Devin's database under `home` and returns its folder. */
export function writeDevin(home) {
  const cli = devinFolder(home)
  mkdirSync(cli, { recursive: true })
  const db = new DatabaseSync(path.join(cli, 'sessions.db'))
  try {
    db.exec(readFileSync(STORE, 'utf8'))
    const { journal_mode: mode } = db.prepare('PRAGMA journal_mode=WAL').get()
    if (mode !== 'wal') throw new Error(`Devin's database is in ${mode} mode`)
    db.exec(
      "INSERT INTO refinery_schema_history VALUES(21,'window_tools','synthetic','0')",
    )
    const session = db.prepare(
      `INSERT INTO sessions(id,working_directory,backend_type,model,agent_mode,
         created_at,last_activity_at,title,main_chain_id)
       VALUES(?,?,'windsurf','sample-model','smart',?,?,?,?)`,
    )
    session.run(
      DEVIN.main,
      '/synthetic/orchard',
      START,
      START + 600,
      DEVIN.mainTitle,
      3,
    )
    session.run(
      DEVIN.other,
      '/synthetic/nursery',
      START + 3600,
      START + 3660,
      DEVIN.otherTitle,
      1,
    )
    const node = db.prepare(
      `INSERT INTO message_nodes(session_id,node_id,parent_node_id,chat_message,created_at)
       VALUES(?,?,?,?,?)`,
    )
    NODES.forEach(([id, number, parent, chat], index) =>
      node.run(id, number, parent, chat, START + index * 30),
    )
    const walker = walkerNodes()
    walker.forEach(([number, parent, chat], index) =>
      node.run(DEVIN.main, number, parent, chat, START + 300 + index * 2),
    )
    const head = db.prepare('INSERT INTO subagent_heads VALUES(?,?,?,?)')
    head.run(DEVIN.main, DEVIN.subagent, 6, START + 240)
    const [last] = walker.at(-1)
    head.run(DEVIN.main, DEVIN.walker, last, START + 300 + walker.length * 2)
  } finally {
    db.close()
  }
  return { cli }
}

/** Deletes Devin's folder, as uninstalling it with its data would. */
export function removeDevin(home) {
  rmSync(path.dirname(devinFolder(home)), { recursive: true, force: true })
}
