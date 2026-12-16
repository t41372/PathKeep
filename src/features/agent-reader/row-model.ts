/**
 * What a row of the conversation is, for drawing: a prompt, a reply, a
 * thought, tool calls, or something only the raw records show; and the
 * tool calls of one or more rows put together, each with its input, its
 * result and how it went.
 *
 * Rows that hold nothing but tool calls and their results join the rows
 * next to them that do the same, so one step of work reads as one line
 * (`agent-history.md` §4.5); a row that also holds text keeps its calls to
 * itself. A run is drawn at its first row; the rows after it draw nothing.
 * A run whose first row is not read yet starts at the first row that is.
 *
 * A result in a later row than its call is drawn with the call
 * (`callJoins`): Antigravity, Devin and Pi write the model's text and its
 * calls in one record and each result in a record after it.
 *
 * Responsibilities: those decisions. Not responsible for: drawing.
 */
import type {
  ChatChildCard,
  ChatEdit,
  ChatOperation,
  ChatRow,
} from '@/lib/backend-client/agent-chats'

/** Whether any part of `row` is left to the backed-up records. */
export function hasOmitted(row: ChatRow) {
  return row.parts.some((part) => part.omitted)
}

export function hasText(row: ChatRow) {
  return row.parts.some((part) => part.kind === 'text' && part.text.trim())
}

function hasCalls(row: ChatRow) {
  return (
    row.parts.some(
      (part) => part.kind === 'callInput' || part.kind === 'callResult',
    ) || row.operations.some((op) => op.kind === 'call' || op.kind === 'result')
  )
}

/**
 * A row that is only tool calls and results: it joins its neighbours.
 * Thinking keeps a row on its own only while thinking is shown.
 */
export function isToolOnly(row: ChatRow, showThinking = true) {
  return (
    !isPersonCommand(row) &&
    hasCalls(row) &&
    !hasText(row) &&
    omittedTextIndexes(row).length === 0 &&
    !(showThinking && row.parts.some((p) => p.kind === 'thinking'))
  )
}

/**
 * A command the person ran themselves, outside the agent's tools: pi
 * records `!command` as a `bashExecution` message holding the command and
 * its output. It is the person's, not a step of the agent's work.
 */
export function isPersonCommand(row: ChatRow) {
  return row.role === 'bashExecution'
}

/**
 * A message with words in it, drawn as a bubble: the person's prompt, or a
 * program's. Who wrote it is the backend's call (`sender`), by the rule
 * that counts the person's messages.
 */
export function isPrompt(row: ChatRow) {
  return (
    (row.sender === 'person' || row.sender === 'program') &&
    hasText(row) &&
    !row.parts.some((part) => part.kind === 'callResult')
  )
}

/**
 * Text the tool put in the conversation as a user message (context and
 * instructions it gave the model, notifications): not the person's words,
 * so it folds to one line (`agent-history.md` §4.5).
 */
export function isToolText(row: ChatRow) {
  return (
    row.sender === 'tool' &&
    hasText(row) &&
    !row.parts.some((part) => part.kind === 'callResult')
  )
}

/**
 * Whether the reader draws the row's tool calls: a prompt, text the tool
 * added and a command the person ran are drawn without them
 * (`row-view.tsx`), so a result can't move to a call in one of those.
 */
export function drawsCalls(row: ChatRow) {
  return !isPrompt(row) && !isToolText(row) && !isPersonCommand(row)
}

/** Where the parts of `kind` are in `row.parts`. */
export function partIndexes(
  row: ChatRow,
  kind: ChatRow['parts'][number]['kind'],
) {
  const indexes: number[] = []
  row.parts.forEach((part, index) => {
    if (part.kind === kind) indexes.push(index)
  })
  return indexes
}

/**
 * Find's tokens for the parts of `kind` the row holds (`find-target.ts`).
 * A part left out (`omitted`) draws, and is found, where it is read.
 */
export function partTokensOf(
  row: ChatRow,
  kind: ChatRow['parts'][number]['kind'],
) {
  return partIndexes(row, kind)
    .filter((index) => !row.parts[index].omitted)
    .map((index) => `${row.sourceId}:${row.ordinal}:${index}`)
    .join(' ')
}

export function textOf(row: ChatRow) {
  return row.parts
    .filter((part) => part.kind === 'text' && !part.omitted)
    .map((part) => part.text)
    .join('\n\n')
}

export function thinkingOf(row: ChatRow) {
  return row.parts
    .filter((part) => part.kind === 'thinking' && !part.omitted)
    .map((part) => part.text)
    .join('\n\n')
}

/**
 * Where the row's text parts left to the backed-up records are: text the
 * tool added, which a very large conversation's pages leave out. (Its
 * thinking reads from the backup inside the thought, `row-view.tsx`.)
 */
export function omittedTextIndexes(row: ChatRow) {
  const indexes: number[] = []
  row.parts.forEach((part, index) => {
    if (part.omitted && part.kind === 'text') indexes.push(index)
  })
  return indexes
}

export function thinkingMs(row: ChatRow) {
  let total: number | null = null
  for (const op of row.operations)
    if (op.kind === 'thinking') total = (total ?? 0) + op.durationMs
  return total
}

export interface ToolCall {
  key: string
  /** `null` for a result whose call is in a row not read. */
  name: string | null
  /** A command Codex ran (`ChatOperation.command`). */
  command: boolean
  input: string | null
  output: string | null
  status: 'ok' | 'error' | 'denied' | null
  durationMs: number | null
  edit: ChatEdit | null
  /** The output was cut to fit the window. */
  truncated: boolean
  /** Find's tokens for its input and its output part. */
  inputToken: string | null
  outputToken: string | null
  /**
   * The input's one-line argument, when the input itself was left to the
   * backed-up records (`ChatPart.omitted`).
   */
  label: string | null
  /** The row and part that hold the output, to read it when it was left out. */
  outputAt: { row: ChatRow; index: number } | null
  outputOmitted: boolean
  /**
   * The row of an edit whose diff a very large conversation's pages left
   * out, and which of the row's calls it is: the diff is read from there.
   */
  diffAt: { row: ChatRow; call: number } | null
}

type ResultOp = Extract<ChatOperation, { kind: 'result' }>

/** What the row's `n`th result says: the row's `n`th result part is its output. */
function resultIn(row: ChatRow, outputIndexes: number[], n: number) {
  const index = outputIndexes[n]
  const part = index === undefined ? undefined : row.parts[index]
  return {
    output: part?.text ?? null,
    outputToken:
      index === undefined ? null : `${row.sourceId}:${row.ordinal}:${index}`,
    outputAt: index === undefined ? null : { row, index },
    outputOmitted: Boolean(part?.omitted),
    truncated: row.truncated,
  }
}

function answer(
  call: ToolCall,
  op: ResultOp,
  said: ReturnType<typeof resultIn>,
) {
  call.output = said.output
  call.outputToken = said.outputToken
  call.outputAt = said.outputAt
  call.outputOmitted = said.outputOmitted
  call.status ??= op.status
  call.durationMs ??= op.durationMs ?? null
  call.truncated = said.truncated
}

/** Where `rows` are: the rank of the first, and the rows read around them. */
export interface RowsAt {
  first: number
  joins: CallJoins
}

/**
 * The calls of `rows` in order, each result joined to its call. Given
 * where the rows are (`at`), a call whose result is in a row after them
 * shows it, and a result whose call is in a row before them is left to
 * that row (`callJoins`).
 */
export function toolCalls(rows: readonly ChatRow[], at?: RowsAt): ToolCall[] {
  const calls: ToolCall[] = []
  const byId = new Map<string, ToolCall>()
  const last = at ? at.first + rows.length - 1 : 0
  for (const [n, row] of rows.entries()) {
    const rank = at ? at.first + n : 0
    const token = (index: number | undefined) =>
      index === undefined ? null : `${row.sourceId}:${row.ordinal}:${index}`
    const inputIndexes = partIndexes(row, 'callInput')
    const outputIndexes = partIndexes(row, 'callResult')
    const inputs = inputIndexes.map((index) => row.parts[index])
    let input = 0
    let output = 0
    let calledHere = 0
    for (const [opIndex, op] of row.operations.entries()) {
      if (op.kind === 'call') {
        const left = op.edit && op.edit.diff === null && hasOmitted(row)
        const call: ToolCall = {
          key: `${row.sourceId}:${row.ordinal}:${calls.length}`,
          name: op.name,
          command: op.command === true,
          input: inputs[input]?.text ?? null,
          output: null,
          status: op.status ?? null,
          durationMs: op.durationMs ?? null,
          edit: op.edit ?? null,
          truncated: false,
          inputToken: token(inputIndexes[input]),
          outputToken: null,
          label: inputs[input]?.omitted?.label ?? null,
          outputAt: null,
          outputOmitted: false,
          diffAt: left ? { row, call: calledHere } : null,
        }
        calledHere += 1
        input += 1
        calls.push(call)
        // Answered in a row after these: it shows that answer, and no result
        // here joins it in its place.
        const later =
          at && op.callId ? at.joins.answerOf(row, rank, opIndex) : null
        if (later && later.rank > last)
          answer(
            call,
            later.op,
            resultIn(later.row, partIndexes(later.row, 'callResult'), later.n),
          )
        else if (op.callId) byId.set(op.callId, call)
      } else if (op.kind === 'result') {
        const said = resultIn(row, outputIndexes, output)
        output += 1
        // It answers a call in a row before these, and shows there.
        const from =
          at && op.callId ? at.joins.callOf(row, rank, opIndex) : null
        if (at && from !== null && from < at.first) continue
        const call = op.callId ? byId.get(op.callId) : undefined
        if (call) answer(call, op, said)
        else
          calls.push({
            key: `${row.sourceId}:${row.ordinal}:${calls.length}`,
            name: null,
            command: false,
            input: null,
            output: said.output,
            status: op.status,
            durationMs: op.durationMs ?? null,
            edit: null,
            truncated: said.truncated,
            inputToken: null,
            outputToken: said.outputToken,
            label: null,
            outputAt: said.outputAt,
            outputOmitted: said.outputOmitted,
            diffAt: null,
          })
      }
    }
  }
  return calls
}

/** The rows of one window the reader read, from rank `first`. */
export interface WindowRows {
  first: number
  rows: readonly ChatRow[]
}

/** A result in another row: where it is, and which of the row's results it is. */
export interface ResultAt {
  row: ChatRow
  rank: number
  op: ResultOp
  n: number
}

/**
 * Which call a result answers when they are in different rows. A result
 * answers the call just before it with its call ID in its source, when no
 * other result of that ID comes between them: one answer to one call, and
 * any further result of that call stays in its own row. Only the result's
 * window and the one before are looked in, so a result further from its
 * call, or one whose call is not read, shows in its own row, as does one
 * whose call is in a row that draws no calls (`drawsCalls`).
 */
export interface CallJoins {
  /** The rank of the call the result at `op` of `row` answers, or `null`. */
  callOf: (row: ChatRow, rank: number, op: number) => number | null
  /** The result that answers the call at `op` of `row`, or `null`. */
  answerOf: (row: ChatRow, rank: number, op: number) => ResultAt | null
}

/** A call or a result with a call ID, in a window. */
interface CallEvent {
  rank: number
  /** Its place among the row's operations. */
  op: number
  row: ChatRow
  /** A result: which of the row's results it is. `null`: a call. */
  result: number | null
  /** A call: the reader draws its row's calls. */
  drawn: boolean
}

const eventsByWindow = new WeakMap<
  readonly ChatRow[],
  Map<string, CallEvent[]>
>()

const callKey = (sourceId: string, callId: string) => `${sourceId}\0${callId}`

/** A window's calls and results by call ID, in order; worked out once per window read. */
function eventsOf(window: WindowRows) {
  const known = eventsByWindow.get(window.rows)
  if (known) return known
  const events = new Map<string, CallEvent[]>()
  for (const [n, row] of window.rows.entries()) {
    const drawn = drawsCalls(row)
    let results = 0
    for (const [op, operation] of row.operations.entries()) {
      if (operation.kind !== 'call' && operation.kind !== 'result') continue
      const result = operation.kind === 'result' ? results++ : null
      if (!operation.callId) continue
      const key = callKey(row.sourceId, operation.callId)
      const event = { rank: window.first + n, op, row, result, drawn }
      const list = events.get(key)
      if (list) list.push(event)
      else events.set(key, [event])
    }
  }
  eventsByWindow.set(window.rows, events)
  return events
}

/**
 * `CallJoins` over the windows read, `windowAt(index)` holding ranks
 * `index * size` onward (`null` until read). Each window is asked for
 * once: make new joins when a window arrives.
 */
export function callJoins(
  windowAt: (index: number) => WindowRows | null,
  size: number,
): CallJoins {
  const windows = new Map<number, WindowRows | null>()
  const eventsIn = (index: number, key: string) => {
    if (index < 0) return []
    let window = windows.get(index)
    if (window === undefined) {
      window = windowAt(index)
      windows.set(index, window)
    }
    return window ? (eventsOf(window).get(key) ?? []) : []
  }
  // The call or result of the same ID just before (-1) or after (1) the one
  // at `op` of the row at `rank`, in its window or the next one that way.
  const beside = (row: ChatRow, rank: number, op: number, way: 1 | -1) => {
    const operation = row.operations[op]
    if (!operation || operation.kind === 'thinking' || !operation.callId)
      return null
    const key = callKey(row.sourceId, operation.callId)
    const home = Math.floor(rank / size)
    const here = eventsIn(home, key)
    const at = here.findIndex((event) => event.rank === rank && event.op === op)
    if (at < 0) return null
    const near = here[at + way]
    if (near) return near
    const there = eventsIn(home + way, key)
    return (way === 1 ? there[0] : there.at(-1)) ?? null
  }
  return {
    callOf: (row, rank, op) => {
      const event = beside(row, rank, op, -1)
      return event && event.result === null && event.drawn ? event.rank : null
    },
    answerOf: (row, rank, op) => {
      if (!drawsCalls(row)) return null
      const event = beside(row, rank, op, 1)
      if (!event || event.result === null) return null
      const result = event.row.operations[event.op] as ResultOp
      return { row: event.row, rank: event.rank, op: result, n: event.result }
    },
  }
}

/** One line out of a call's input: the path, command or pattern it names. */
export function callArgument(input: string | null) {
  if (!input) return ''
  try {
    const value = JSON.parse(input) as unknown
    if (value && typeof value === 'object' && !Array.isArray(value)) {
      const record = value as Record<string, unknown>
      for (const key of [
        'file_path',
        'path',
        'command',
        'cmd',
        'pattern',
        'query',
        'url',
        'description',
        'prompt',
      ]) {
        const field = record[key]
        if (typeof field === 'string' && field.trim()) return oneLine(field)
        if (
          Array.isArray(field) &&
          field.every((item) => typeof item === 'string')
        )
          return oneLine(field.join(' '))
      }
    }
  } catch {
    // Not JSON: the input itself.
  }
  return oneLine(input)
}

function oneLine(text: string) {
  return text.replace(/\s+/g, ' ').trim().slice(0, 200)
}

/** Where each subagent was sent off: `sourceId:ordinal` → its cards. */
export function launchesOf(children: ChatChildCard[]) {
  const map = new Map<string, ChatChildCard[]>()
  for (const child of children) {
    if (!child.launch) continue
    const key = `${child.launch.sourceId}:${child.launch.ordinal}`
    const list = map.get(key)
    if (list) list.push(child)
    else map.set(key, [child])
  }
  return map
}

export function rowKey(row: Pick<ChatRow, 'sourceId' | 'ordinal'>) {
  return `${row.sourceId}:${row.ordinal}`
}

/** The turn a row belongs to, `sourceId:turnOrdinal`; `null` before the first prompt. */
export function turnKey(row: Pick<ChatRow, 'sourceId' | 'turnOrdinal'>) {
  return row.turnOrdinal === null ? null : `${row.sourceId}:${row.turnOrdinal}`
}

/** The reading column: a line length people can read (`agent-history.md` §4.5). */
export const COLUMN = 'mx-auto max-w-[760px] px-6 py-1.5'
