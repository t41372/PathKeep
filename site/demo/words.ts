/**
 * Searching the conversations, and finding in one: worked out in the page
 * from the conversations the recording holds, by the app's own rules
 * (`src-tauri/crates/agent-history/src/search/`), so a visitor can look for
 * any words. No answer to either is recorded; `record.ts` compares these
 * with the real backend's, word by word (`answers.ts`).
 *
 * Responsible for: what a search and a find answer, and where in its
 * conversation a place found is. Not responsible for: reading the
 * recording's files or playing the frames (`backend.ts`), or search by
 * meaning, which needs a model.
 */
import type {
  ChatHeader,
  ChatListPage,
  ChatListQuery,
  ChatPart,
  ChatRow,
  ChatWindow,
  ChatWindowQuery,
} from '@/lib/backend-client/agent-chats'
import type {
  FindRequest,
  SearchCard,
  SearchFrame,
  SearchMatch,
  SearchRequest,
} from '@/lib/backend-client/agent-search'
import type { RecordedCall } from './backend'
import { canonical } from './shards.ts'

/** The reads worked out here. */
export const wordCommands = new Set([
  'search_agent_conversations',
  'find_in_agent_conversation',
])

/** One recorded conversation or subagent: its header and every row, in order. */
export interface Talk {
  header: ChatHeader
  rows: ChatRow[]
}

/** The conversation a file of the recording holds; null when it has none. */
export function talkOf(calls: RecordedCall[]): Talk | null {
  let header: ChatHeader | null = null
  const rows: ChatRow[] = []
  for (const call of calls) {
    if (call.status >= 400) continue
    if (call.command === 'get_agent_conversation')
      header = call.response as ChatHeader
    if (
      call.command === 'read_agent_conversation_window' &&
      (call.args as { request: ChatWindowQuery }).request.view === 'visible'
    ) {
      const window = call.response as ChatWindow<ChatRow>
      window.rows.forEach((row, i) => (rows[window.first + i] = row))
    }
  }
  return header && { header, rows }
}

/**
 * The row of a record a search found, as the reader asks where it is before
 * it scrolls there; null for any other window.
 */
export function placeOf(
  { header, rows }: Talk,
  { view, anchor, branch, leaf, before, limit }: ChatWindowQuery,
): ChatWindow<ChatRow> | null {
  if (view !== 'visible' || anchor?.kind !== 'record' || branch || leaf != null)
    return null
  if (before !== 0 || limit !== 1) return null
  const first = rows.findIndex(
    (row) => row.sourceId === anchor.sourceId && row.ordinal === anchor.ordinal,
  )
  return first < 0
    ? null
    : {
        publication: header.publication,
        first,
        total: rows.length,
        previous: first > 0 ? first - 1 : null,
        next: first + 1 < rows.length ? first + 1 : null,
        rows: [rows[first]],
      }
}

/** The conversations a filter keeps; null when the recording never used it. */
export type Listed = (filters: SearchRequest['filters']) => Set<string> | null

/** A filter keeps what the app's own list showed for it. */
export function listedIn(calls: RecordedCall[]): Listed {
  const filter = (query: ChatListQuery) =>
    canonical({
      harnesses: query.harnesses ?? [],
      flags: query.flags ?? [],
      range: query.day ? 'all' : (query.range ?? 'all'),
      day: query.day,
      projectId: query.projectId,
    })
  const lists = new Map<string, Set<string>>()
  for (const call of calls) {
    if (call.command !== 'list_agent_conversations' || call.status >= 400)
      continue
    const { request } = call.args as { request: ChatListQuery }
    if (request.group === 'project') continue
    const ids = lists.get(filter(request)) ?? new Set()
    for (const item of (call.response as ChatListPage).items) ids.add(item.id)
    lists.set(filter(request), ids)
  }
  return (filters) => lists.get(filter(filters)) ?? null
}

/** A query the app refuses before it searches, with its code. */
export class BadQuery extends Error {
  code: string

  constructor(code: string, message: string) {
    super(message)
    this.code = code
  }
}

/** Where a match is: the part's place in the list, and its string indexes. */
type Place = { part: number; from: number; to: number }
/** The same in UTF-8 bytes of the part too, as the backend counts. */
type Hit = Place & { range: [number, number] }

const encoder = new TextEncoder()
const bytes = (text: string) => encoder.encode(text).length

/** `places` come in order, so each is counted on from the one before. */
function inBytes(parts: string[], places: Place[]): Hit[] {
  let [part, at, start] = [-1, 0, 0]
  return places.map((place) => {
    if (place.part !== part) [part, at, start] = [place.part, 0, 0]
    const text = parts[part]
    start += bytes(text.slice(at, place.from))
    at = place.from
    const end = start + bytes(text.slice(at, place.to))
    return { ...place, range: [start, end] }
  })
}

const cjk =
  '\\u2e80-\\u2fff\\u3040-\\u30ff\\u31f0-\\u31ff\\u3400-\\u4dbf\\u4e00-\\u9fff\\uac00-\\ud7af\\uf900-\\ufaff\\u{20000}-\\u{323af}'
const letter = '[\\p{Alphabetic}\\p{N}_]'
/** Runs of letters, digits and `_`; a Chinese, Japanese or Korean one alone. */
const word = new RegExp(
  `(?=[${cjk}])${letter}|(?:(?![${cjk}])${letter})+`,
  'gu',
)
const wordsOf = (text: string) =>
  [...text.matchAll(word)].map((match) => ({
    text: match[0].toLowerCase(),
    from: match.index,
    to: match.index + match[0].length,
  }))

/**
 * Reads a query: a /pattern/, a "phrase", or words that must all be in one
 * record, each of which then counts wherever it is.
 */
function reader(query: string): (parts: string[]) => Hit[] {
  const places = placesOf(query)
  return (parts) => inBytes(parts, places(parts))
}

function placesOf(query: string): (parts: string[]) => Place[] {
  const asked = query.trim()
  const pattern = /^\/(.*)\/$/s.exec(asked)?.[1]
  if (pattern !== undefined) {
    let compiled: RegExp
    try {
      compiled = new RegExp(pattern, 'giu')
    } catch {
      throw new BadQuery('invalid_regex', 'invalid search regular expression')
    }
    return (parts) =>
      parts.flatMap((text, part) =>
        [...text.matchAll(compiled)].map((match) => ({
          part,
          from: match.index,
          to: match.index + match[0].length,
        })),
      )
  }
  const phrase = /^"(.*)"$/s.exec(asked)?.[1]
  const wanted = wordsOf(phrase ?? asked).map((one) => one.text)
  if (wanted.length === 0)
    throw new BadQuery(
      'invalid_input',
      'invalid input: enter a word, phrase or /regex/',
    )
  if (phrase !== undefined)
    return (parts) =>
      parts.flatMap((text, part) => {
        const words = wordsOf(text)
        return words.flatMap(({ from }, at) =>
          wanted.every((one, i) => words[at + i]?.text === one)
            ? [{ part, from, to: words[at + wanted.length - 1].to }]
            : [],
        )
      })
  const distinct = new Set(wanted)
  return (parts) => {
    const hits = parts.flatMap((text, part) =>
      wordsOf(text)
        .filter((one) => distinct.has(one.text))
        .map((one) => ({ ...one, part })),
    )
    return new Set(hits.map((one) => one.text)).size === distinct.size
      ? hits.map(({ part, from, to }) => ({ part, from, to }))
      : []
  }
}

/** The match with a little of the text around it, on one line. */
function snippet(text: string, { from, to }: Hit) {
  // 36 characters before and 60 after; one can take two of a string's units.
  const before = [...text.slice(Math.max(0, from - 2 * 37), from)]
  const match = [...text.slice(from, to)]
  const after = [...text.slice(to, to + 2 * 61)]
  let out = before.length > 36 ? '…' : ''
  const add = (characters: string[]) => {
    for (const one of characters)
      if (!/\s/.test(one)) out += one
      else if (!out.endsWith(' ')) out += ' '
    return bytes(out)
  }
  const start = add(before.slice(-36))
  let end = add(match.slice(0, 120))
  if (match.length > 120) end = bytes((out += '…'))
  add(after.slice(0, 60))
  if (after.length > 60) out += '…'
  return { text: out, highlight: [start, end] as [number, number] }
}

type Said = {
  role: SearchMatch['role']
  fold: SearchMatch['fold']
  text: string
}

/** The command a shell call ran; null for a call to any other tool. */
function commandOf(call: string): string | null {
  const [, tool, input] = /^(\w+)\n(.*)$/s.exec(call) ?? []
  if (!/^(bash|shell)$/i.test(tool ?? '')) return null
  const { command } = JSON.parse(input) as { command: string | string[] }
  return Array.isArray(command) ? command[command.length - 1] : command
}

/**
 * What was said in a row: the person's words and commands, the agent's
 * words, thinking and commands. What a tool put in or gave back is not.
 */
function saidIn({ header }: Talk, row: ChatRow): Said[] {
  // Codex writes its thinking twice.
  if (row.kind === 'event_msg.agent_reasoning') return []
  // An agent wrote its subagents' prompts.
  const asked =
    row.sender === 'person' || (row.sender === 'program' && !header.parentId)
  return row.parts.flatMap((part): Said[] => {
    const { kind, text } = part
    if (row.role === 'user')
      return asked ? [{ role: 'user', fold: null, text }] : []
    if (row.role === 'bashExecution')
      return kind === 'callInput' ? [{ role: 'user', fold: null, text }] : []
    if (kind === 'thinking') return [{ role: 'thinking', fold: kind, text }]
    if (kind === 'text')
      return row.role === 'assistant'
        ? [{ role: 'agent', fold: null, text }]
        : []
    // DeepSeek Harness writes a call twice: proposed, then run.
    const command =
      kind === 'callInput' && row.kind !== 'assistant/message'
        ? commandOf(text)
        : null
    return command === null
      ? []
      : [{ role: 'agent', fold: null, text: command }]
  })
}

/**
 * Markdown as find reads it, without its marks, for what the recording has:
 * a block of HTML, a numbered list, code, paragraphs.
 */
const shown = (text: string) =>
  text
    .replace(/^<[a-z][a-z\d-]*( [\w-]+)*>\n(.+\n?)*/gim, '')
    .replace(/^\d+\. /gm, '')
    .replace(/`([^`]+)`/g, '$1')
    .replace(/\n\s*\n/g, '\n')

/** A part as find reads it: everything on the screen, folded or not. */
function partOf(row: ChatRow, { kind, text }: ChatPart): Said {
  if (kind === 'thinking') return { role: kind, fold: kind, text }
  if (kind !== 'text') return { role: 'tool', fold: 'tool', text }
  return row.role === 'user'
    ? { role: 'user', fold: null, text }
    : { role: 'agent', fold: null, text: shown(text) }
}

/** A conversation, then its subagents and theirs, in the order shown. */
function family(talks: Talk[], root: Talk): { talk: Talk; path: string[] }[] {
  const below = (
    talk: Talk,
    path: string[],
  ): { talk: Talk; path: string[] }[] => [
    { talk, path },
    ...talks
      .filter((one) => one.header.parentId === talk.header.summary.id)
      .sort(
        ({ header: { summary: a } }, { header: { summary: b } }) =>
          (a.startedAt ?? 0) - (b.startedAt ?? 0) || (a.id < b.id ? -1 : 1),
      )
      .flatMap((one) => below(one, [...path, one.header.summary.id])),
  ]
  return below(root, [])
}

const addressOf = ({ header }: Talk, row: ChatRow) => ({
  conversationId: header.summary.id,
  publication: header.publication,
  sourceId: row.sourceId,
  ordinal: row.ordinal,
})

type Payload<Type> = Extract<SearchFrame, { type: Type }>['payload']

/** A search's frames: how many conversations, what it found, the totals. */
function frames(
  searched: number,
  filtered: boolean,
  found: { hits: number; conversations: number },
  middle:
    | { type: 'groups'; payload: Payload<'groups'> }
    | { type: 'matches'; payload: Payload<'matches'> },
): SearchFrame[] {
  const answer = [
    {
      type: 'started',
      payload: { total: searched, indexLag: 0, indexedThrough: null, filtered },
    },
    middle,
    {
      type: 'finished',
      payload: {
        searchedCount: searched,
        ...found,
        filtered,
        indexLag: 0,
        complete: true,
        partlyRead: { conversations: 0, folders: 0 },
      },
    },
  ]
  return answer.map(
    (frame, i) =>
      ({ ...frame, streamId: 'demo', sequence: String(i) }) as SearchFrame,
  )
}

/** A search of every conversation; null when the filter is not recorded. */
export function searchTalks(
  talks: Talk[],
  { query, roles, filters }: SearchRequest,
  listed: Listed,
): SearchFrame[] | null {
  const find = reader(query)
  const kept = listed(filters)
  if (!kept) return null
  const cards = talks
    .filter(({ header }) => !header.parentId && kept.has(header.summary.id))
    .sort(
      (a, b) =>
        (b.header.summary.lastActivityAt ?? 0) -
        (a.header.summary.lastActivityAt ?? 0),
    )
    .map((root): SearchCard => {
      const { summary } = root.header
      let hits = 0
      let titleHit = false
      const snippets: SearchMatch[] = []
      for (const { talk, path } of family(talks, root)) {
        const inTitle = find([talk.header.summary.title ?? '']).length
        hits += inTitle
        titleHit ||= inTitle > 0
        for (const row of talk.rows) {
          const said = saidIn(talk, row).filter((one) =>
            (roles as string[]).includes(one.role),
          )
          for (const hit of find(said.map((one) => one.text))) {
            hits += 1
            if (snippets.length === 3) continue
            const { text, role, fold } = said[hit.part]
            snippets.push({
              ...snippet(text, hit),
              range: hit.range,
              role,
              part: null,
              occurrence: hits,
              address: { ...addressOf(talk, row), nativeId: null },
              subagentId: path.at(-1) ?? null,
              path,
              fold,
            })
          }
        }
      }
      return {
        id: summary.id,
        title: summary.title,
        harness: summary.harness,
        project: summary.project,
        lastActivityAt: summary.lastActivityAt,
        onlyInPathKeep: summary.onlyInPathKeep,
        archived: summary.archived,
        hits,
        titleHit,
        snippets,
      }
    })
    .filter((card) => card.hits > 0)
  const filtered =
    roles.length < 3 ||
    Boolean(filters.harnesses?.length || filters.flags?.length) ||
    Boolean(filters.projectId || filters.day) ||
    (filters.range ?? 'all') !== 'all'
  return frames(
    kept.size,
    filtered,
    {
      hits: cards.reduce((sum, card) => sum + card.hits, 0),
      conversations: cards.length,
    },
    { type: 'groups', payload: { items: cards } },
  )
}

/** Every place in one conversation and its subagents, in the order shown. */
export function findInTalks(
  talks: Talk[],
  { id, query, leaf }: FindRequest,
): SearchFrame[] | null {
  const find = reader(query)
  const root = talks.find(({ header }) => header.summary.id === id)
  // Another version of a conversation is not in the recording.
  if (!root || leaf != null) return null
  const items = family(talks, root).flatMap(({ talk, path }, member) => {
    const subagentId = path.at(-1) ?? null
    const title = subagentId ? (talk.header.summary.title ?? '') : ''
    const inTitle = find([title]).map((hit): SearchMatch => ({
      ...snippet(title, hit),
      range: hit.range,
      role: 'title',
      part: null,
      address: null,
      subagentId,
      path,
      fold: 'subagent',
      position: [member, 0, hit.range[0]],
    }))
    const sources = [...new Set(talk.rows.map((row) => row.sourceId))]
    const inRows = talk.rows.flatMap((row) => {
      const parts = row.parts.map((part) => partOf(row, part))
      return find(parts.map((one) => one.text)).map((hit): SearchMatch => {
        const { text, role, fold } = parts[hit.part]
        const source = sources.indexOf(row.sourceId) + 1
        return {
          ...snippet(text, hit),
          range: hit.range,
          role,
          part: hit.part,
          position: [member, source, row.ordinal, hit.part, hit.range[0]],
          address: { ...addressOf(talk, row), nativeId: row.nativeId },
          subagentId,
          path,
          fold,
        }
      })
    })
    return [...inTitle, ...inRows]
  })
  return frames(
    1,
    false,
    { hits: items.length, conversations: items.length > 0 ? 1 : 0 },
    { type: 'matches', payload: { items, hits: items.length } },
  )
}
