/**
 * Searching the conversations, and finding in one: worked out in the page
 * from the conversations the recording holds, by the app's own rules
 * (`src-tauri/crates/agent-history/src/search/`), so a visitor can look for
 * any words. No answer to either is recorded; `record.ts` compares these
 * with the real backend's, word by word (`answers.ts`).
 *
 * Responsible for: what a search and a find answer, and where in its
 * conversation a place found is. Not responsible for: what the words of a
 * query match (`query.ts`), reading the recording's files or playing the
 * frames (`backend.ts`), or search by meaning, which needs a model.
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
  SpellingChange,
} from '@/lib/backend-client/agent-search'
import type { RecordedCall } from './backend'
import {
  queryReader,
  similarTo,
  type Dictionaries,
  type Found,
  type Place,
  type Query,
} from './query.ts'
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

/** A match with its range in UTF-8 bytes of the part, as the backend counts. */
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

/**
 * The match with a little of the text around it, on one line, and every one
 * of `matches` that is in there.
 */
function snippet(text: string, { from, to }: Place, matches: Place[] = []) {
  // 36 characters before and 60 after; one can take two of a string's units.
  const before = [...text.slice(Math.max(0, from - 2 * 37), from)]
  const match = [...text.slice(from, to)]
  const after = [...text.slice(to, to + 2 * 61)]
  let out = before.length > 36 ? '…' : ''
  /** Where each character of the text begins in `out`, in bytes. */
  const begins = new Map<number, number>()
  const add = (characters: string[], at: number) => {
    for (const one of characters) {
      begins.set(at, bytes(out))
      at += one.length
      if (!/\s/.test(one)) out += one
      else if (!out.endsWith(' ')) out += ' '
    }
    return bytes(out)
  }
  const shown = before.slice(-36)
  const start = add(shown, from - shown.join('').length)
  let end = add(match.slice(0, 120), from)
  if (match.length > 120) end = bytes((out += '…'))
  const rest = after.slice(0, 60)
  begins.set(to + rest.join('').length, add(rest, to))
  if (after.length > 60) out += '…'
  return {
    text: out,
    highlight: [start, end] as [number, number],
    highlights: matches.flatMap((one): [number, number][] => {
      const [a, b] = [begins.get(one.from), begins.get(one.to)]
      return a === undefined || b === undefined ? [] : [[a, b]]
    }),
  }
}

type Said = {
  role: SearchMatch['role']
  fold: SearchMatch['fold']
  text: string
  /** Which part of the row says it, and where in that part, in bytes. */
  part: number
  at: number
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
  return row.parts.flatMap(({ kind, text }, part): Said[] => {
    const whole = { text, part, at: 0 }
    if (row.role === 'user')
      return asked ? [{ role: 'user', fold: null, ...whole }] : []
    if (row.role === 'bashExecution')
      return kind === 'callInput'
        ? [{ role: 'user', fold: null, ...whole }]
        : []
    if (kind === 'thinking') return [{ role: 'thinking', fold: kind, ...whole }]
    if (kind === 'text')
      return row.role === 'assistant'
        ? [{ role: 'agent', fold: null, ...whole }]
        : []
    // DeepSeek Harness writes a call twice: proposed, then run.
    const command =
      kind === 'callInput' && row.kind !== 'assistant/message'
        ? commandOf(text)
        : null
    if (command === null) return []
    const at = bytes(text.slice(0, Math.max(0, text.indexOf(command))))
    return [{ role: 'agent', fold: null, text: command, part, at }]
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
function partOf(
  row: ChatRow,
  { kind, text }: ChatPart,
): Omit<Said, 'part' | 'at'> {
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
  { understood }: Query,
  found: { hits: number; conversations: number },
  middle:
    | { type: 'groups'; payload: Payload<'groups'> }
    | { type: 'matches'; payload: Payload<'matches'> },
  retried: { changes: SpellingChange[] } | null = null,
): SearchFrame[] {
  const answer = [
    {
      type: 'started',
      payload: {
        total: searched,
        indexLag: 0,
        indexedThrough: null,
        filtered,
        understood,
      },
    },
    ...(retried && retried.changes.length > 0
      ? [{ type: 'spellings', payload: retried }]
      : []),
    middle,
    {
      type: 'finished',
      payload: {
        searchedCount: searched,
        ...found,
        filtered,
        indexLag: 0,
        complete: true,
        similarSpellings: retried !== null,
        partlyRead: { conversations: 0, folders: 0 },
      },
    },
  ]
  return answer.map(
    (frame, i) =>
      ({ ...frame, streamId: 'demo', sequence: String(i) }) as SearchFrame,
  )
}

/** Whether a conversation's last day is within `after:` and `before:`. */
function within(
  at: number | null,
  { after, before }: Query['understood'],
  timeZone: string | undefined,
): boolean {
  if (!after && !before) return true
  if (at === null) return false
  // `sv` writes a date as the search does: 2026-12-23.
  const day = new Date(at).toLocaleDateString('sv', { timeZone })
  const written = (one: string) => one.replaceAll('/', '-')
  return (
    (!after || day >= written(after)) &&
    (!before || day.slice(0, before.length) <= written(before))
  )
}

/** What one conversation, its subagents included, answers a query with. */
interface Answer {
  card: SearchCard
  exact: boolean
  instead: Found['instead']
}

/** Search and find, given the tables that make 说话 and 說話 one word. */
export function wordSearch(dictionaries: Dictionaries) {
  const { read, wordsOf } = queryReader(dictionaries)

  function answerOf(
    talks: Talk[],
    root: Talk,
    query: Query,
    roles: SearchRequest['roles'],
  ): Answer | null {
    const { summary } = root.header
    const inTitle = query.title?.(summary.title ?? '')
    if (inTitle?.places.length === 0) return null
    let hits = 0
    let titleHit = false
    let exact = false
    const titles: Place[] = []
    const instead = [...(inTitle?.instead ?? [])]
    /** The snippets with the exact words come before the others. */
    const snippets: { exact: SearchMatch[]; other: SearchMatch[] } = {
      exact: [],
      other: [],
    }
    const take = (found: Found) => {
      hits += found.places.length
      exact ||= found.exact
      instead.push(...found.instead)
    }
    if (!query.body && inTitle) {
      take(inTitle)
      titleHit = true
      titles.push(...inTitle.places)
    }
    for (const { talk, path } of query.body ? family(talks, root) : []) {
      const named = query.find([talk.header.summary.title ?? ''])
      take(named)
      titleHit ||= named.places.length > 0
      if (path.length === 0) titles.push(...named.places)
      for (const row of talk.rows) {
        const said = saidIn(talk, row)
        const asked = said.filter((one) =>
          (roles as string[]).includes(one.role),
        )
        const found = query.find(asked.map((one) => one.text))
        const { places } = found
        if (places.length === 0) continue
        const best = Math.max(
          0,
          places.findIndex((one) => one.exact),
        )
        const [hit] = inBytes(
          asked.map((one) => one.text),
          [places[best]],
        )
        const { text, role, fold } = asked[hit.part]
        // The reader finds in everything said, whatever was asked for here.
        const everywhere = query.find(said.map((one) => one.text)).places
        const shown: SearchMatch = {
          ...snippet(
            text,
            hit,
            places.filter((one) => one.part === hit.part),
          ),
          range: hit.range,
          role,
          part: null,
          occurrence: hits + best + 1,
          recordOccurrence: Math.max(
            0,
            everywhere.findIndex(
              (one) =>
                said[one.part] === asked[hit.part] && one.from === hit.from,
            ),
          ),
          address: { ...addressOf(talk, row), nativeId: null },
          subagentId: path.at(-1) ?? null,
          path,
          fold,
        }
        snippets[hit.exact ? 'exact' : 'other'].push(shown)
        take(found)
      }
    }
    if (hits === 0) return null
    const shown = [...snippets.exact, ...snippets.other].slice(0, 3)
    const card: SearchCard = {
      id: summary.id,
      title: summary.title,
      harness: summary.harness,
      tool: summary.tool,
      project: summary.project,
      lastActivityAt: summary.lastActivityAt,
      onlyInPathKeep: summary.onlyInPathKeep,
      archived: summary.archived,
      hits,
      titleHit,
      titleHighlights: inBytes([summary.title ?? ''], titles).map(
        (one) => one.range,
      ),
      shownHits: shown.reduce(
        (sum, one) => sum + (one.highlights?.length ?? 0),
        titles.length,
      ),
      snippets: shown,
    }
    return { card, exact: exact && (inTitle?.exact ?? true), instead }
  }

  /** A search of every conversation; null when the filter is not recorded. */
  function searchTalks(
    talks: Talk[],
    { query: typed, roles, filters, order }: SearchRequest,
    listed: Listed,
  ): SearchFrame[] | null {
    const query = read(typed)
    const kept = listed(filters)
    if (!kept) return null
    const roots = talks
      .filter(
        ({ header: { parentId, summary } }) =>
          !parentId &&
          kept.has(summary.id) &&
          within(summary.lastActivityAt, query.understood, filters.timeZone),
      )
      .sort(
        (a, b) =>
          (b.header.summary.lastActivityAt ?? 0) -
          (a.header.summary.lastActivityAt ?? 0),
      )
    const answersTo = (asked: Query) =>
      roots
        .map((root) => answerOf(talks, root, asked, roles))
        .filter((one) => one !== null)
    let answers = answersTo(query)
    let retried: { changes: SpellingChange[] } | null = null
    if (answers.length === 0 && query.correctable.length > 0) {
      const known = new Set(
        talks
          .flatMap((talk) => [
            ...wordsOf(talk.header.summary.title ?? ''),
            ...talk.rows.flatMap((row) =>
              saidIn(talk, row)
                .filter((one) => (roles as string[]).includes(one.role))
                .flatMap((one) => wordsOf(one.text)),
            ),
          ])
          .map((one) => one.whole),
      )
      for (const distance of [1, 2])
        if (answers.length === 0)
          answers = answersTo(
            read(typed, similarTo(query.correctable, known, distance)),
          )
      // Only the words that led to something, each once, in order.
      const used = new Map<string, Set<string>>()
      for (const [from, to] of answers.flatMap((one) => one.instead))
        used.set(from, (used.get(from) ?? new Set()).add(to))
      retried = {
        changes: [...used]
          .map(([from, to]) => ({ from, to: [...to].sort() }))
          .sort((a, b) => (a.from < b.from ? -1 : 1)),
      }
    }
    if (order === 'relevance')
      answers.sort(
        (a, b) =>
          Number(b.exact) - Number(a.exact) ||
          Number(b.card.titleHit) - Number(a.card.titleHit),
      )
    const { after, before } = query.understood
    const filtered =
      roles.length < 3 ||
      Boolean(filters.harnesses?.length || filters.flags?.length) ||
      Boolean(filters.projectId || filters.day || after || before) ||
      (filters.range ?? 'all') !== 'all'
    return frames(
      after || before ? roots.length : kept.size,
      filtered,
      query,
      {
        hits: answers.reduce((sum, { card }) => sum + card.hits, 0),
        conversations: answers.length,
      },
      { type: 'groups', payload: { items: answers.map(({ card }) => card) } },
      retried,
    )
  }

  /** Every place in one conversation and its subagents, in the order shown. */
  function findInTalks(
    talks: Talk[],
    { id, query: typed, leaf, spellings }: FindRequest,
  ): SearchFrame[] | null {
    const query = read(typed, spellings)
    const root = talks.find(({ header }) => header.summary.id === id)
    // Another version of a conversation is not in the recording.
    if (!root || leaf != null) return null
    const items = family(talks, root).flatMap(({ talk, path }, member) => {
      const subagentId = path.at(-1) ?? null
      const title = subagentId ? (talk.header.summary.title ?? '') : ''
      const inTitle = inBytes([title], query.find([title]).places).map(
        (hit, i): SearchMatch => {
          const { text, highlight } = snippet(title, hit)
          return {
            text,
            highlight,
            range: hit.range,
            role: 'title',
            part: null,
            recordOccurrence: i,
            address: null,
            subagentId,
            path,
            fold: 'subagent',
            position: [member, 0, hit.range[0]],
          }
        },
      )
      const sources = [...new Set(talk.rows.map((row) => row.sourceId))]
      const inRows = talk.rows.flatMap((row) => {
        const parts = row.parts.map((part) => partOf(row, part))
        const texts = parts.map((one) => one.text)
        const { places } = query.find(texts)
        if (places.length === 0) return []
        const hits = inBytes(texts, places)
        const numbers = numbersOf(hits, row, saidIn(talk, row))
        return hits.map((hit, i): SearchMatch => {
          const { role, fold } = parts[hit.part]
          const { text, highlight } = snippet(texts[hit.part], hit)
          const source = sources.indexOf(row.sourceId) + 1
          return {
            text,
            highlight,
            range: hit.range,
            role,
            part: hit.part,
            recordOccurrence: numbers[i],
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
      query,
      { hits: items.length, conversations: items.length > 0 ? 1 : 0 },
      { type: 'matches', payload: { items, hits: items.length } },
    )
  }

  return { searchTalks, findInTalks }
}

/**
 * Each match's number in its record, which a search result opens it by:
 * what was said comes first, then what a tool put in or gave back.
 */
function numbersOf(hits: Hit[], row: ChatRow, said: Said[]): number[] {
  const isSaid = ({ part, range }: Hit) =>
    said.some(
      (one) =>
        one.part === part &&
        one.at <= range[0] &&
        range[1] <= one.at + bytes(one.text),
    )
  const inOrder = said.every(
    ({ part, text }, i) => part === i && text === row.parts[part].text,
  )
  if (inOrder) return hits.map((_, i) => i)
  const first = hits.filter(isSaid).length
  let [a, b] = [0, first]
  return hits.map((hit) => (isSaid(hit) ? a++ : b++))
}
