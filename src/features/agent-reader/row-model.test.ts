/**
 * Which call a tool's result answers when the two are in different rows of
 * the reader (`agent-history.md` §4.5). Antigravity, Devin and Pi write the
 * model's text and its calls in one record and each result in a later one:
 * the call is drawn with the text, and the result belongs there with it.
 * The reader reads a window of rows at a time, so the rows are given here
 * in windows of `SIZE`, and in the groups the reader draws them in.
 *
 * Ways this can fail:
 * - The call in the text's row says it has no output, and the result's row
 *   lists the result again, as a tool with no name.
 * - A result whose call is not read (its window isn't, or is too far back)
 *   is left out of its own row too, and shows nowhere.
 * - A result whose call is in a row that draws no calls (a prompt, text the
 *   tool added, a command the person ran) is left out of its own row.
 * - A later row's own calls, or results of calls that aren't the earlier
 *   row's, move into the earlier row; or a later row that mixes the two
 *   loses its own calls.
 * - A result joins the wrong call: an earlier call with the same ID, or a
 *   call with that ID in another source.
 * - A result moved to its call loses what it is found and read by: find's
 *   token, where to read an output left out, that it was cut, how it went.
 * - A result that showed before shows no more: a call's second answer, or
 *   a result written before its call.
 * - A result shows twice, or a call and its result in one run (one block
 *   per record: Claude Code, Codex) show differently than before.
 * - At a window's edge: joined while one of the two windows isn't read, or
 *   the call takes a result that the result's own row still shows.
 */
import { describe, expect, it } from 'vitest'
import type { ChatRow } from '@/lib/backend-client/agent-chats'
import { callJoins, toolCalls, type ToolCall } from './row-model'

const SIZE = 4

interface Spec {
  source?: string
  /** A prompt (`person`), or text the tool added (`tool`). */
  sender?: ChatRow['sender']
  text?: string
  /** Call IDs, each a call named `tool-{id}`. */
  calls?: string[]
  /** `[call ID, output]`. */
  results?: [string | null, string][]
  /** Calls and results in this order instead: `call:id` or `result:id:output`. */
  ops?: string[]
  truncated?: boolean
  omitted?: boolean
}

function row(ordinal: number, spec: Spec): ChatRow {
  const parts: ChatRow['parts'] = []
  const operations: ChatRow['operations'] = []
  if (spec.text) parts.push({ kind: 'text', text: spec.text })
  const ops = spec.ops ?? [
    ...(spec.calls ?? []).map((id) => `call:${id}`),
    ...(spec.results ?? []).map(
      ([id, output]) => `result:${id ?? ''}:${output}`,
    ),
  ]
  for (const op of ops) {
    const [kind, id, output] = op.split(':')
    if (kind === 'call') {
      parts.push({ kind: 'callInput', text: `{"path":"${id}.txt"}` })
      operations.push({ kind: 'call', name: `tool-${id}`, callId: id })
    } else {
      parts.push(
        spec.omitted
          ? { kind: 'callResult', text: '', omitted: { bytes: 9, label: null } }
          : { kind: 'callResult', text: output },
      )
      operations.push({
        kind: 'result',
        callId: id || null,
        status: 'ok',
        durationMs: 40,
      })
    }
  }
  return {
    sourceId: spec.source ?? 'main',
    ordinal,
    nativeId: null,
    parentId: null,
    kind: 'message',
    role: spec.sender ? 'user' : spec.text ? 'assistant' : 'tool',
    sender: spec.sender ?? null,
    at: null,
    parts,
    notices: [],
    bytes: 0,
    truncated: spec.truncated ?? false,
    boundary: null,
    turnOrdinal: 0,
    turnNumber: 1,
    versionCount: null,
    footer: null,
    response: null,
    operations,
    attachments: [],
  }
}

const line = (...specs: Spec[]) => specs.map((spec, rank) => row(rank, spec))

/** The windows of `rows` the reader holds: all of them, or `read`. */
function windowsOf(rows: ChatRow[], read?: number[]) {
  const windows = new Map<number, { first: number; rows: ChatRow[] }>()
  for (let first = 0; first < rows.length; first += SIZE)
    if (!read || read.includes(first / SIZE))
      windows.set(first / SIZE, {
        first,
        rows: rows.slice(first, first + SIZE),
      })
  return windows
}

const said = (call: ToolCall) => `${call.name ?? '?'}=${call.output ?? '-'}`

/**
 * What each group draws, `[first, last]` ranks, as `name=output` (`?` for
 * a result with no call, `-` for a call with no output).
 */
function draw(rows: ChatRow[], groups: [number, number][], read?: number[]) {
  const windows = windowsOf(rows, read)
  const joins = callJoins((index) => windows.get(index) ?? null, SIZE)
  return groups.map(([first, last]) =>
    toolCalls(rows.slice(first, last + 1), { first, joins }).map(said),
  )
}

/** Rows that say nothing, to move the next ones along. */
const filler = (count: number): Spec[] =>
  Array.from({ length: count }, () => ({ text: 'and so on' }))

describe('a result in a row after its call', () => {
  it('shows with the call in the text’s row, and its own row shows it no more', () => {
    const rows = line(
      { sender: 'person', text: 'Map the orchard.' },
      { text: 'Here is the map.', calls: ['a'] },
      { results: [['a', 'legend']] },
    )
    expect(
      draw(rows, [
        [1, 1],
        [2, 2],
      ]),
    ).toEqual([['tool-a=legend'], []])
  })

  it('shows in its own row when its call’s window is not read', () => {
    const rows = line(
      ...filler(3),
      { text: 'Here.', calls: ['a'] },
      {
        results: [['a', 'legend']],
      },
    )
    expect(draw(rows, [[4, 4]], [1])).toEqual([['?=legend']])
    // Read, they join.
    expect(
      draw(rows, [
        [3, 3],
        [4, 4],
      ]),
    ).toEqual([['tool-a=legend'], []])
  })

  it('shows in its own row when its call is in a row that draws no calls', () => {
    for (const sender of ['person', 'tool'] as const) {
      const rows = line(
        { sender, text: 'Context.', calls: ['a'] },
        { results: [['a', 'legend']] },
      )
      expect(draw(rows, [[1, 1]])).toEqual([['?=legend']])
    }
  })

  it('leaves a later row its own calls, their results, and results of other calls', () => {
    const rows = line(
      { text: 'Two reads.', calls: ['a', 'b'] },
      // Mixed: b's result, then a call of its own that the next row answers.
      { ops: ['result:b:bee', 'call:c'] },
      { results: [['c', 'sea']] },
      { results: [['a', 'ay']] },
      { results: [['z', 'zed']] },
    )
    expect(
      draw(rows, [
        [0, 0],
        [1, 4],
      ]),
    ).toEqual([
      ['tool-a=ay', 'tool-b=bee'],
      ['tool-c=sea', '?=zed'],
    ])
  })

  it('answers the nearest call before it with its ID, in its own source', () => {
    const reused = line(
      { text: 'First.', calls: ['x'] },
      { results: [['x', 'one']] },
      { text: 'Again.', calls: ['x'] },
      { results: [['x', 'two']] },
    )
    expect(
      draw(reused, [
        [0, 0],
        [1, 1],
        [2, 2],
        [3, 3],
      ]),
    ).toEqual([['tool-x=one'], [], ['tool-x=two'], []])
    const sources = line(
      { source: 'parent', text: 'Here.', calls: ['a'] },
      { source: 'child', results: [['a', 'legend']] },
    )
    expect(
      draw(sources, [
        [0, 0],
        [1, 1],
      ]),
    ).toEqual([['tool-a=-'], ['?=legend']])
  })

  it('keeps what it is found and read by, and how it went', () => {
    const rows = line(
      { text: 'Here.', calls: ['a'] },
      { results: [['a', '']], truncated: true, omitted: true },
    )
    const windows = windowsOf(rows)
    const joins = callJoins((index) => windows.get(index) ?? null, SIZE)
    const [call] = toolCalls([rows[0]], { first: 0, joins })
    expect(call).toMatchObject({
      name: 'tool-a',
      inputToken: 'main:0:1',
      outputToken: 'main:1:0',
      outputAt: { row: rows[1], index: 0 },
      outputOmitted: true,
      truncated: true,
      status: 'ok',
      durationMs: 40,
    })
  })

  it('does not take a second answer from the row that shows it, or join a result to a call after it', () => {
    const twice = line(
      { text: 'Here.', calls: ['a'] },
      { results: [['a', 'first']] },
      { text: 'Meanwhile.' },
      { results: [['a', 'second']] },
    )
    expect(
      draw(twice, [
        [0, 0],
        [1, 1],
        [3, 3],
      ]),
    ).toEqual([['tool-a=first'], [], ['?=second']])
    const early = line(
      { results: [['a', 'early']] },
      { text: 'Here.', calls: ['a'] },
    )
    expect(
      draw(early, [
        [0, 0],
        [1, 1],
      ]),
    ).toEqual([['?=early'], ['tool-a=-']])
  })

  it('takes its result once when the row names the call twice', () => {
    const rows = line(
      { text: 'Here.', calls: ['a', 'a'] },
      { results: [['a', 'legend']] },
    )
    expect(
      draw(rows, [
        [0, 0],
        [1, 1],
      ]),
    ).toEqual([['tool-a=-', 'tool-a=legend'], []])
  })

  it('joins across a window’s edge only while both windows are read', () => {
    const rows = line(
      ...filler(3),
      { text: 'Here.', calls: ['a'] },
      {
        results: [['a', 'legend']],
      },
    )
    expect(
      draw(
        rows,
        [
          [3, 3],
          [4, 4],
        ],
        [0, 1],
      ),
    ).toEqual([['tool-a=legend'], []])
    expect(draw(rows, [[3, 3]], [0])).toEqual([['tool-a=-']])
    expect(draw(rows, [[4, 4]], [1])).toEqual([['?=legend']])
  })

  it('stays in its own row two windows from its call, and the call takes nothing', () => {
    const rows = line(
      ...filler(3),
      { text: 'Here.', calls: ['a'] },
      ...filler(SIZE),
      { results: [['a', 'legend']] },
    )
    expect(
      draw(rows, [
        [3, 3],
        [8, 8],
      ]),
    ).toEqual([['tool-a=-'], ['?=legend']])
  })
})

describe('a call and its result in one run', () => {
  it('shows as before', () => {
    const rows = line(
      { text: 'Reading.' },
      { calls: ['a'] },
      { calls: ['b'] },
      { results: [['a', 'ay']] },
      { results: [['b', 'bee']] },
    )
    const run = rows.slice(1)
    const before = toolCalls(run)
    expect(before.map(said)).toEqual(['tool-a=ay', 'tool-b=bee'])
    const windows = windowsOf(rows)
    const joins = callJoins((index) => windows.get(index) ?? null, SIZE)
    expect(toolCalls(run, { first: 1, joins })).toEqual(before)
  })
})

/** A repeatable stream of numbers in [0, 1) (Park–Miller). */
function random(seed: number) {
  let state = seed
  return () => {
    state = (state * 48_271) % 2_147_483_647
    return state / 2_147_483_647
  }
}

describe('every result', () => {
  it('that showed before still shows, once, however the rows are grouped and read', () => {
    const next = random(7)
    const pick = <T>(items: readonly T[]) =>
      items[Math.floor(next() * items.length)]
    for (let trial = 0; trial < 400; trial += 1) {
      let n = 0
      const specs: Spec[] = Array.from(
        { length: 2 + Math.floor(next() * 14) },
        () => {
          const ops = Array.from({ length: Math.floor(next() * 3) }, () =>
            next() < 0.5
              ? `call:${pick(['a', 'b', 'c'])}`
              : `result:${pick(['a', 'b', 'c', ''])}:out${(n += 1)}`,
          )
          return {
            source: pick(['main', 'main', 'main', 'child']),
            text: next() < 0.4 ? 'text' : undefined,
            ops,
          }
        },
      )
      const rows = line(...specs)
      const windowCount = Math.ceil(rows.length / SIZE)
      const read = Array.from({ length: windowCount }, (_, i) => i).filter(
        () => next() < 0.8,
      )
      // Groups: contiguous read rows, cut anywhere.
      const groups: [number, number][] = []
      let start: number | null = null
      for (let rank = 0; rank <= rows.length; rank += 1) {
        const readHere =
          rank < rows.length && read.includes(Math.floor(rank / SIZE))
        if (start !== null && (!readHere || next() < 0.4)) {
          groups.push([start, rank - 1])
          start = null
        }
        if (readHere && start === null) start = rank
      }
      const outputs = (calls: ToolCall[][]) =>
        calls.flat().flatMap((call) => (call.output ? [call.output] : []))
      const before = outputs(
        groups.map(([first, last]) => toolCalls(rows.slice(first, last + 1))),
      )
      const windows = windowsOf(rows, read)
      const joins = callJoins((index) => windows.get(index) ?? null, SIZE)
      const after = outputs(
        groups.map(([first, last]) =>
          toolCalls(rows.slice(first, last + 1), { first, joins }),
        ),
      )
      const context = JSON.stringify({ specs, read, groups })
      expect(new Set(after).size, context).toBe(after.length)
      for (const output of before) expect(after, context).toContain(output)
    }
  })
})
