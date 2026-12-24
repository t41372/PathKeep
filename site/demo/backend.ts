/**
 * The demo's backend: answers the real backend gave, recorded over a
 * synthetic archive and replayed here. Nothing is saved: a change goes
 * through as far as the app can see and is kept nowhere (`writes.ts`).
 *
 * Responsible for: answering a command from the recording, in this order:
 * a batch lookup item by item; the exact call (opening the file of the day
 * or site it belongs to, see `shards.ts`); a History list worked out from
 * every recorded visit (`timeline.ts`); a page opened in a new tab; a
 * change (`writes.ts`); an Insights card's section from the batch it came
 * in; the same command with the closest arguments, for browsing only;
 * otherwise the demo's refusal. Agent conversations get exact answers or
 * none: a conversation, a project or a run is never answered with another
 * one's (see `exactOnly`). Searching them, and finding in one, is worked
 * out in the page (`words.ts`). Every app snapshot says the archive's
 * owner kept Insights in its own time zone on this computer. Not
 * responsible for: how the app reaches it (`transport/`), or making the
 * recording (`record.ts`).
 */
import type { AgentPaletteAnswer } from '@/lib/backend-client/agent-palette'
import type {
  ChatSummary,
  ChatWindowQuery,
} from '@/lib/backend-client/agent-chats'
import type {
  FindRequest,
  SearchFrame,
  SearchRequest as ConversationSearch,
} from '@/lib/backend-client/agent-search'
import type {
  ProjectList,
  ProjectQuery,
} from '@/lib/backend-client/agent-projects'
import type {
  SearchEvent,
  SearchHit,
  SearchRequest,
  SearchStarted,
  SearchStep,
} from '@/lib/backend-client/search'
import characters from '../../src-tauri/crates/vault-search-text/vendor/opencc/dictionary/TSCharacters.txt?raw'
import phrases from '../../src-tauri/crates/vault-search-text/vendor/opencc/dictionary/TWPhrasesRev.txt?raw'
import { readStoredLanguagePreference, resolveLanguage } from '@/lib/i18n'
import { CommandInvokeError } from '@/lib/ipc/command-error'
import { computerTimeZone } from '@/lib/time-zone'
import type {
  AppSnapshot,
  HistoryEntry,
  HistoryQuery,
  HistoryQueryResponse,
} from '@/lib/types'
import { canonical, chatCommands, noSuchConversation, shardOf } from './shards'
import { unpackTimeline, type PackedTimeline } from './timeline'
import {
  listedIn,
  placeOf,
  talkOf,
  wordCommands,
  wordSearch,
  type Listed,
  type Talk,
} from './words'
import { writes, type Recorded } from './writes'

/** One command the app sent while recording, and what came back. */
export interface RecordedCall {
  command: string
  args: unknown
  status: number
  response: unknown
}

/** One search the app ran while recording, and the events it streamed. */
export interface RecordedSearch {
  request: SearchRequest
  started: SearchStarted
  events: SearchEvent[]
}

/**
 * One Agent read the app ran while recording (Insights, a look at the
 * tools' folders): its command, its request, the start the backend answered
 * with, and the frames it streamed.
 */
export interface RecordedRead {
  command: string
  request: unknown
  started: { streamId: string; viewToken: string }
  frames: unknown[]
}

export interface Recording {
  /** When the recording was made; the demo's clock starts here. */
  recordedAt: string
  /** The time zone it was made in (the archive's), as an IANA name. */
  zone: string
  calls: RecordedCall[]
  searches: RecordedSearch[]
  reads: RecordedRead[]
  /** Every page the search index held, each with its latest visit. */
  pages: SearchHit[]
  /** Every saved conversation and subagent, by id; each has its own file. */
  conversations: string[]
}

type Language = 'en' | 'zh-TW' | 'zh-CN'

/** A change the demo cannot make. */
const refusal: Record<Language, string> = {
  en: 'The demo can’t do this: it runs in your browser and saves nothing.',
  'zh-TW': 'demo 做不到這件事：它在瀏覽器裡跑，什麼都不會儲存。',
  'zh-CN': 'demo 做不到这件事：它在浏览器里运行，什么都不会保存。',
}

/** Something to read that the recording does not hold. */
const notRecorded: Record<Language, string> = {
  en: 'The demo can’t show this: it only has what was read while it was recorded.',
  'zh-TW': 'demo 顯示不了這個：它只有錄製時讀過的內容。',
  'zh-CN': 'demo 显示不了这个：它只有录制时读过的内容。',
}

const language = (): Language =>
  resolveLanguage(readStoredLanguagePreference()) as Language

/**
 * Commands answered exactly or not at all. Each is about one conversation,
 * project, run or report, and the closest recorded arguments would be
 * another one's: a visitor would read a conversation under the wrong title.
 */
const exactOnly = (command: string) => /agent|archive_run/.test(command)

/** Whether a command only reads, by the backend's naming. */
const isRead = (command: string) =>
  /^(get|list|read|query|preview|search|find|load|detect)_/.test(command)

/** The conversation a reader command asks about, if it is one. */
function conversationOf(command: string, args: unknown): string | null {
  const id = (args as { request?: { id?: unknown } } | null)?.request?.id
  return chatCommands.has(command) && typeof id === 'string' ? id : null
}

const keyOf = (command: string, args: unknown) =>
  `${command} ${canonical(args)}`

/**
 * Commands that look up a batch of items, one answer per item, for the rows
 * on screen. Which rows those are depends on where the visitor scrolled, so
 * each item is answered from every item the recording looked up.
 */
type Lookup = {
  items: (args: Record<string, unknown>) => unknown[]
  key: (item: unknown) => string
  /** Builds the reply from the recorded answers, by item key. */
  reply: (items: unknown[], known: Map<string, unknown>) => unknown
  /** Each recorded answer's items, keyed like the request's. */
  learn: (
    args: Record<string, unknown>,
    response: unknown,
  ) => [string, unknown][]
}
type Entry = { url: string }
const perItem = (field: string, fallback: (item: Entry) => object): Lookup => ({
  items: (args) => (args[field] as unknown[]) ?? [],
  key: (item) => (item as Entry).url,
  learn: (_, response) =>
    (response as Entry[]).map((answer) => [answer.url, answer]),
  reply: (items, known) =>
    (items as Entry[]).map((item) => ({
      ...fallback(item),
      ...(known.get(item.url) as object),
      ...item,
    })),
})
const lookups: Record<string, Lookup> = {
  load_history_favicons: perItem('entries', () => ({ favicon: null })),
  // The recording ran offline; the demo shows every page without a preview
  // image rather than "blocked".
  load_history_og_images: {
    items: (args) => (args.entries as unknown[]) ?? [],
    key: (item) => (item as Entry).url,
    learn: () => [],
    reply: (items) =>
      (items as Entry[]).map(({ url }) => ({
        url,
        ogImage: null,
        fetchStatus: 'missing',
      })),
  },
  load_site_favicons: {
    items: (args) => (args.domains as string[]) ?? [],
    key: (domain) => domain as string,
    learn: (_, response) =>
      (response as { domain: string }[]).map((answer) => [
        answer.domain,
        answer,
      ]),
    reply: (domains, known) =>
      (domains as string[]).map(
        (domain) => known.get(domain) ?? { domain, favicon: null },
      ),
  },
  get_star_status: {
    items: (args) =>
      ((args.request as { entityKeys?: string[] })?.entityKeys ??
        []) as unknown[],
    key: (key) => key as string,
    learn: (_, response) => Object.entries(response as Record<string, boolean>),
    reply: (keys, known) =>
      Object.fromEntries(
        (keys as string[]).map((key) => [key, known.get(key) ?? false]),
      ),
  },
}

const exact = new Map<string, RecordedCall>()
const byCommand = new Map<string, RecordedCall[]>()
const known = new Map<string, Map<string, unknown>>()
const searches = new Map<string, RecordedSearch>()
const reads = new Map<string, RecordedRead>()
/** Every saved conversation and subagent the recording opened. */
let conversations = new Set<string>()
/** Every one of them with its rows; read when first searched. */
let talks: Promise<Talk[]> | undefined
let listed: Listed = () => null
let pages: SearchHit[] = []
let lastStep: SearchStep | null = null
/** Every visit, newest first; read from `recording/timeline.json` when first needed. */
let timeline: HistoryEntry[] | undefined
/** How a recorded word search (⌘K) said the index stood. */
let searchState: HistoryQueryResponse['searchState'] = null

export function takeRecording(recording: Recording) {
  for (const call of recording.calls) {
    exact.set(keyOf(call.command, call.args), call)
    byCommand.set(call.command, [...(byCommand.get(call.command) ?? []), call])
    const lookup = lookups[call.command]
    if (lookup && call.status < 400) {
      const map = known.get(call.command) ?? new Map<string, unknown>()
      for (const [key, value] of lookup.learn(
        call.args as Record<string, unknown>,
        call.response,
      ))
        map.set(key, value)
      known.set(call.command, map)
    }
  }
  for (const read of recording.reads ?? [])
    if (read.frames.some((frame) => ends.has((frame as { type: string }).type)))
      reads.set(keyOf(read.command, read.request), read)
  for (const search of recording.searches ?? []) {
    searches.set(canonical(search.request), search)
    for (const event of search.events)
      if (event.type === 'step' && !event.data.provisional)
        lastStep = event.data
  }
  pages = recording.pages ?? []
  conversations = new Set(recording.conversations ?? [])
  listed = listedIn(recording.calls)
  searchState =
    (
      recording.calls.find(
        (call) =>
          call.command === 'query_history' &&
          (call.response as HistoryQueryResponse)?.searchState,
      )?.response as HistoryQueryResponse | undefined
    )?.searchState ?? null
}

/** The recording's files, each fetched once, when first needed. */
const opened = new Map<string, Promise<unknown>>()
function open<T>(name: string): Promise<T | null> {
  if (!opened.has(name))
    opened.set(
      name,
      fetch(`./recording/${name}.json`).then((response) =>
        response.ok ? response.json() : null,
      ),
    )
  return opened.get(name) as Promise<T | null>
}

/** A day's, a site's or a conversation's calls, taken in with the first use. */
const shards = new Map<string, Promise<RecordedCall[]>>()
function openShard(shard: string): Promise<RecordedCall[]> {
  const known = shards.get(shard)
  if (known) return known
  const calls = open<RecordedCall[]>(shard).then((calls) => {
    for (const call of calls ?? []) {
      exact.set(keyOf(call.command, call.args), call)
      byCommand.set(call.command, [
        ...(byCommand.get(call.command) ?? []),
        call,
      ])
    }
    return calls ?? []
  })
  shards.set(shard, calls)
  return calls
}
async function openShardOf(command: string, args: unknown) {
  const shard = shardOf(command, args)
  if (shard) await openShard(shard)
}

/** Every visit, newest first, as History lists them. */
async function everyVisit(): Promise<HistoryEntry[]> {
  timeline ??= unpackTimeline(
    (await open<PackedTimeline>('timeline')) ?? {
      pages: [],
      profiles: [],
      apps: [],
      visits: [],
    },
  )
  return timeline
}

/** Every word of `query` in the page's title or address. */
const matchesWords = (query: string) => {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean)
  return (visit: HistoryEntry) => {
    const text = `${visit.title ?? ''} ${visit.url}`.toLowerCase()
    return words.every((word) => text.includes(word))
  }
}

/**
 * A History list the recording has no exact answer for, worked out from
 * what it holds: words (⌘K) over every page; anything else (a date range,
 * a browser, a site, a page further down) over every visit.
 */
async function historyList(
  query: HistoryQuery,
): Promise<HistoryQueryResponse | null> {
  if (query.regexMode) return null
  const kept = (visit: HistoryEntry) =>
    (!query.profileId || visit.profileId === query.profileId) &&
    (!query.browserKind ||
      visit.profileId.startsWith(`${query.browserKind}:`)) &&
    (!query.domain ||
      visit.domain === query.domain ||
      visit.domain.endsWith(`.${query.domain}`)) &&
    (query.startTimeMs == null || visit.visitTime >= query.startTimeMs) &&
    (query.endTimeMs == null || visit.visitTime <= query.endTimeMs)
  let rows: HistoryEntry[]
  if (query.q) {
    if (!query.groupByUrl) return null
    rows = pages
      .map((hit) => hit.visit)
      .filter((visit) => kept(visit) && matchesWords(query.q ?? '')(visit))
    rows.sort(
      (a, b) =>
        (query.sort === 'relevance'
          ? (b.visitCount ?? 0) - (a.visitCount ?? 0)
          : 0) || b.visitTime - a.visitTime,
    )
  } else {
    const visits = await everyVisit()
    if (visits.length === 0) return null
    rows = visits.filter(kept)
  }
  if (query.sort === 'oldest') rows.reverse()
  const cursorOf = (row: HistoryEntry) =>
    query.q ? `demo:${row.url}` : `${row.visitTime}|${row.id}`
  const start = query.cursor
    ? rows.findIndex((row) => cursorOf(row) === query.cursor) + 1
    : 0
  const limit = query.limit ?? 100
  const items = rows.slice(start, start + limit)
  const hasNext = start + limit < rows.length
  return {
    searchState: query.q ? searchState : null,
    total: items.length,
    totalExact: false,
    totalVisits: query.q
      ? items.reduce((sum, row) => sum + (row.visitCount ?? 1), 0)
      : null,
    items,
    page: 1,
    pageSize: limit,
    pageCount: 1,
    hasPrevious: start > 0,
    hasNext,
    nextCursor:
      hasNext && items.length > 0 ? cursorOf(items[items.length - 1]) : null,
  }
}

/**
 * ⌘K's Agent conversations and projects for text the walk never typed,
 * over every conversation and project the recording lists, the way the
 * backend picks them: titles and project names that hold the text, any
 * case, put-away conversations included, the trash never; the newest six
 * conversations and five projects.
 */
function palette(text: string): AgentPaletteAnswer {
  const needle = text.trim().toLowerCase()
  const conversations = new Map<string, ChatSummary>()
  const collect = (value: unknown) => {
    if (Array.isArray(value)) value.forEach(collect)
    else if (value && typeof value === 'object') {
      const row = value as ChatSummary
      if (typeof row.harness === 'string' && 'titleSource' in row)
        conversations.set(row.id, row)
      else Object.values(value).forEach(collect)
    }
  }
  for (const call of byCommand.get('list_agent_conversations') ?? [])
    if (call.status < 400) collect(call.response)
  const projects = new Map<string, ProjectList['items'][number]>()
  for (const call of byCommand.get('list_agent_projects') ?? [])
    if (call.status < 400)
      for (const card of (call.response as ProjectList).items)
        projects.set(card.id, card)
  const newest =
    <T>(time: (item: T) => number | null) =>
    (a: T, b: T) =>
      (time(b) ?? 0) - (time(a) ?? 0)
  return {
    conversations: [...conversations.values()]
      .filter(
        (row) =>
          !row.trashed &&
          (needle
            ? (row.title ?? '').toLowerCase().includes(needle)
            : !row.archived),
      )
      .sort(newest((row) => row.lastActivityAt))
      .slice(0, 6),
    projects: [...projects.values()]
      .filter(
        (card) =>
          card.displayName && card.displayName.toLowerCase().includes(needle),
      )
      .sort(newest((card) => card.lastActivity))
      .slice(0, 5)
      .map((card) => ({
        id: card.id,
        name: card.displayName,
        mainFolder: card.mainFolder,
        lastActivityAt: card.lastActivity,
      })),
  }
}

/**
 * Projects found by text the walk never typed (a name, any folder or
 * remote, any case), from the same list without it.
 */
function projectsFound(args: unknown): ProjectList | null {
  const request = (args as { request: ProjectQuery }).request
  if (!request.text) return null
  const all = exact.get(
    keyOf('list_agent_projects', {
      ...(args as object),
      request: { ...request, text: undefined },
    }),
  )
  if (!all || all.status >= 400) return null
  const list = replay(all) as ProjectList
  const needle = request.text.toLowerCase()
  const items = list.items.filter((card) =>
    [card.displayName, ...card.folderPaths, ...card.remotes].some((value) =>
      value.toLowerCase().includes(needle),
    ),
  )
  return { ...list, items, matching: items.length, nextCursor: null }
}

/** Every leaf of a JSON value, by its path. */
function leaves(value: unknown, at = '', into = new Map<string, unknown>()) {
  if (value && typeof value === 'object')
    for (const [key, inner] of Object.entries(value))
      leaves(inner, `${at}.${key}`, into)
  else into.set(at, value)
  return into
}

const DAY = 86_400_000
const asTime = (value: unknown) =>
  typeof value === 'string' && /^\d{4}-\d{2}-\d{2}/.test(value)
    ? Date.parse(value)
    : typeof value === 'number' && value > 1e12
      ? value
      : null

/**
 * How alike two calls' arguments are: one point per equal leaf, less a
 * little for each day between dates in the same place. A custom date range
 * gets the recorded range closest to it.
 */
function likeness(
  wanted: Map<string, unknown>,
  recorded: Map<string, unknown>,
) {
  let score = 0
  for (const [at, value] of wanted) {
    const other = recorded.get(at)
    if (other === value) score += 1
    else {
      const [a, b] = [asTime(value), asTime(other)]
      if (a !== null && b !== null)
        score -= Math.min(Math.abs(a - b) / DAY, 3650) / 3650
    }
  }
  return score
}

function refuse(command: string): never {
  console.warn('[demo] not recorded:', command)
  throw new CommandInvokeError(refusal[language()] ?? refusal.en, {
    code: 'demo',
  })
}

/** Something to read that the recording does not hold, said as such. */
function unrecorded(command: string, args?: unknown): never {
  console.warn('[demo] not recorded:', command, JSON.stringify(args ?? null))
  throw new CommandInvokeError(notRecorded[language()] ?? notRecorded.en, {
    code: 'demo',
  })
}

/**
 * A conversation the archive does not hold (an address typed by hand): the
 * backend's own answer for one, recorded with a made-up id.
 */
async function noSuchOne(command: string, args: unknown) {
  const request = (args as { request: Record<string, unknown> }).request
  const asked = {
    ...(args as object),
    request: { ...request, id: noSuchConversation },
  }
  await openShardOf(command, asked)
  const call = exact.get(keyOf(command, asked))
  return call ? replay(call) : unrecorded(command)
}

function replay(call: RecordedCall) {
  if (call.status >= 400) {
    const envelope = (call.response ?? {}) as Record<string, string | null>
    throw new CommandInvokeError(
      envelope.message ?? `"${call.command}" failed.`,
      {
        cause: call.response,
        code: envelope.code,
        actionHint: envelope.actionHint,
        retryHint: envelope.retryHint,
      },
    )
  }
  return structuredClone(call.response)
}

/**
 * Insights read their cards in two batches (`features/insights/overview.ts`);
 * a card reads its own only when its copy went stale, after a backup, say.
 * The recording holds those sections only inside their batch: by the
 * command a card reads with, its batch and the field there.
 */
const inBatch: Record<string, [batch: string, field: string]> = {
  get_digest_summary: ['get_intelligence_primary_overview', 'digestSummary'],
  get_top_sites: ['get_intelligence_primary_overview', 'topSites'],
  get_refind_pages: ['get_intelligence_primary_overview', 'refindPages'],
  get_search_engine_ranking: [
    'get_intelligence_primary_overview',
    'searchEngineRanking',
  ],
  get_top_search_concepts: [
    'get_intelligence_primary_overview',
    'topSearchConcepts',
  ],
  get_query_families: ['get_intelligence_primary_overview', 'queryFamilies'],
  get_activity_mix: ['get_intelligence_primary_overview', 'activityMix'],
  get_discovery_trend: [
    'get_intelligence_primary_overview',
    'discoveryTrendDay',
  ],
  get_habit_patterns: ['get_intelligence_primary_overview', 'habitPatterns'],
  get_stable_sources: ['get_intelligence_secondary_overview', 'stableSources'],
  get_search_effectiveness: [
    'get_intelligence_secondary_overview',
    'searchEffectiveness',
  ],
  get_friction_signals: [
    'get_intelligence_secondary_overview',
    'frictionSignals',
  ],
  get_reopened_investigations: [
    'get_intelligence_secondary_overview',
    'reopenedInvestigations',
  ],
  get_breadth_index: ['get_intelligence_secondary_overview', 'breadthIndex'],
  get_path_flows: ['get_intelligence_secondary_overview', 'pathFlows'],
  get_compare_sets: ['get_intelligence_secondary_overview', 'compareSets'],
  get_multi_browser_diff: [
    'get_intelligence_secondary_overview',
    'multiBrowserDiff',
  ],
}

type CardRequest = {
  dateRange?: unknown
  profileId?: unknown
  cursor?: unknown
  sortBy?: unknown
}

/** The range and profile a card or batch is for, without its page or order. */
const scopeOf = (args: unknown) => {
  const request = (args as { request?: CardRequest } | null)?.request
  return canonical({
    dateRange: request?.dateRange,
    profileId: request?.profileId ?? null,
  })
}

/**
 * A card's section from the batch for the same range: what the backend
 * computed for that card there. Only a first page in the usual order, the
 * one a batch holds.
 */
function fromBatch(command: string, args: unknown): unknown {
  const where = inBatch[command]
  const request = (args as { request?: CardRequest } | null)?.request
  if (!where || !request || request.cursor != null) return undefined
  if (request.sortBy != null && request.sortBy !== 'visits') return undefined
  const [batch, field] = where
  const scope = scopeOf(args)
  const call = byCommand
    .get(batch)
    ?.find(
      (recorded) => recorded.status < 400 && scopeOf(recorded.args) === scope,
    )
  if (!call) return undefined
  return structuredClone((call.response as Record<string, unknown>)[field])
}

/** What the recording says now, for building the answer to a change. */
const recorded: Recorded = {
  latest<T>(command: string) {
    const call = byCommand.get(command)?.findLast((one) => one.status < 400)
    if (!call) refuse(command)
    return replay(call) as T
  },
  every<T>(command: string) {
    return (byCommand.get(command) ?? [])
      .filter((call) => call.status < 400)
      .map((call) => replay(call) as T)
  },
  exactly<T>(command: string, args: unknown) {
    const call = exact.get(keyOf(command, args))
    return call ? (replay(call) as T) : undefined
  },
  refuse,
}

/** The commands whose answer is the app snapshot, which holds the settings. */
const snapshotCommands = new Set([
  'app_snapshot',
  'save_config',
  'store_ai_provider_api_key',
  'clear_ai_provider_api_key',
])

/**
 * The archive's owner kept Insights in its own time zone on the visitor's
 * computer, so the app does not offer to move them: they stay in the zone
 * the recording computed them in (`features/insights/zone.ts`).
 */
const keptZone = (snapshot: AppSnapshot): AppSnapshot => ({
  ...snapshot,
  config: { ...snapshot.config, insightsZoneKeptFor: computerTimeZone() },
})

export async function answer(command: string, args: unknown): Promise<unknown> {
  const reply = await fromRecording(command, args)
  return snapshotCommands.has(command) ? keptZone(reply as AppSnapshot) : reply
}

async function fromRecording(command: string, args: unknown): Promise<unknown> {
  const lookup = lookups[command]
  if (lookup) {
    const items = lookup.items((args ?? {}) as Record<string, unknown>)
    return lookup.reply(items, known.get(command) ?? new Map())
  }

  await openShardOf(command, args)
  const hit = exact.get(keyOf(command, args))
  if (hit) return replay(hit)

  const chat = conversationOf(command, args)
  if (chat !== null && !conversations.has(chat)) return noSuchOne(command, args)
  if (chat !== null && command === 'read_agent_conversation_window') {
    const talk = talkOf(await openShard(`chat/${chat}`))
    const { request } = args as { request: ChatWindowQuery }
    const place = talk && placeOf(talk, request)
    if (place) {
      console.info('[demo] searched in the page: a place in', chat)
      return place
    }
  }

  if (command === 'query_history') {
    const list = await historyList((args as { query: HistoryQuery }).query)
    if (list) {
      console.info(
        '[demo] listed in the page:',
        (args as { query: HistoryQuery }).query,
      )
      return list
    }
  }

  if (command === 'query_agent_palette') {
    console.info('[demo] searched in the page: ⌘K', args)
    return palette((args as { request: { text: string } }).request.text)
  }
  if (command === 'list_agent_projects') {
    const found = projectsFound(args)
    if (found) {
      console.info('[demo] listed in the page: projects', args)
      return found
    }
  }

  if (command === 'open_visited_page' || command === 'open_external_url') {
    const url = (args as { url?: string } | undefined)?.url
    if (url && /^https?:\/\//.test(url))
      window.open(url, '_blank', 'noopener,noreferrer')
    return ''
  }

  const write = writes[command]
  if (write) {
    // A mark on a conversation is answered with its header, from its file.
    const id = (args as { request?: { id?: unknown } } | null)?.request?.id
    if (command === 'edit_agent_conversation' && typeof id === 'string')
      await openShardOf('get_agent_conversation', { request: { id } })
    return write(args as never, recorded)
  }

  const section = fromBatch(command, args)
  if (section !== undefined) {
    console.info('[demo] taken from its batch:', command)
    return section
  }

  const calls = byCommand.get(command)
  if (!calls || exactOnly(command))
    return isRead(command) ? unrecorded(command, args) : refuse(command)
  const wanted = leaves(args)
  let best = calls[0]
  let bestScore = -Infinity
  for (const call of calls) {
    const score = likeness(wanted, leaves(call.args))
    if (score > bestScore) [best, bestScore] = [call, score]
  }
  console.info('[demo] nearest answer:', command)
  return replay(best)
}

/** Frames that end an Agent read. */
const ends = new Set(['finished', 'cancelled', 'error'])

const words = wordSearch({ characters, phrases })

/** A search of every recorded conversation, or a find in one. */
async function wordsFound(
  command: string,
  request: unknown,
): Promise<SearchFrame[] | null> {
  // By meaning: that needs a model.
  if ((request as { mode?: string }).mode) return null
  talks ??= Promise.all(
    [...conversations].map(async (id) => talkOf(await openShard(`chat/${id}`))),
  ).then((all) => all.filter((talk) => talk !== null))
  return command === 'find_in_agent_conversation'
    ? words.findInTalks(await talks, request as FindRequest)
    : words.searchTalks(await talks, request as ConversationSearch, listed)
}

/**
 * An Agent read: words looked up in the page, or the recorded read for the
 * same request, read to its end. Otherwise a refusal, never another read's
 * frames. It has no `code`: the screens show a read's code as the archive's
 * answer, and its message where there is none.
 */
export async function readFor(
  command: string,
  request: unknown,
): Promise<RecordedRead> {
  const read = reads.get(keyOf(command, request))
  if (read) return read
  const frames = wordCommands.has(command)
    ? await wordsFound(command, request)
    : null
  if (frames) {
    console.info('[demo] searched in the page:', command, request)
    const started = { streamId: 'demo', viewToken: 'demo' }
    return { command, request, started, frames }
  }
  console.warn('[demo] not recorded:', command, request)
  throw new Error(notRecorded[language()] ?? notRecorded.en)
}

/**
 * A search: the recorded one when the walk typed the same; otherwise the
 * demo searches the recorded pages itself, every word in the title or the
 * address (or the pattern, in regex mode). The ranking is simpler than the
 * app's, the pages are the same.
 */
export function searchFor(request: SearchRequest): RecordedSearch {
  const recorded = searches.get(canonical(request))
  if (recorded) return structuredClone(recorded)
  console.info('[demo] searched in the page:', request.query)
  const query = (request.query ?? '').trim()
  let test: (text: string) => number
  if (request.regex) {
    let pattern: RegExp | null = null
    try {
      pattern = new RegExp(query, 'iu')
    } catch {
      // The app says so itself before it searches.
    }
    test = (text) => (pattern?.test(text) ? 1 : 0)
  } else {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean)
    test = (text) => {
      const lower = text.toLowerCase()
      return words.every((word) => lower.includes(word)) ? words.length : 0
    }
  }
  const hits = pages
    .filter(({ visit }) => {
      if (request.profileId && visit.profileId !== request.profileId)
        return false
      if (
        request.browserKind &&
        !visit.profileId.startsWith(`${request.browserKind}:`)
      )
        return false
      if (request.domain && !visit.domain.endsWith(request.domain)) return false
      if (request.startTimeMs != null && visit.visitTime < request.startTimeMs)
        return false
      if (request.endTimeMs != null && visit.visitTime > request.endTimeMs)
        return false
      return !request.starred
    })
    .map((hit) => ({
      ...hit,
      score: test(hit.visit.title ?? '') * 2 + test(hit.visit.url),
    }))
    .filter((hit) => hit.score > 0)
  const order: Record<string, (a: SearchHit, b: SearchHit) => number> = {
    newest: (a, b) => b.visit.visitTime - a.visit.visitTime,
    oldest: (a, b) => a.visit.visitTime - b.visit.visitTime,
    visits: (a, b) => (b.visit.visitCount ?? 0) - (a.visit.visitCount ?? 0),
    relevance: (a, b) =>
      b.score - a.score ||
      (b.visit.visitCount ?? 0) - (a.visit.visitCount ?? 0),
  }
  hits.sort(order[request.sort ?? 'relevance'] ?? order.relevance)
  const visits = hits.reduce((sum, hit) => sum + (hit.visit.visitCount ?? 1), 0)
  const step = {
    ...(lastStep as SearchStep),
    page: 1,
    items: hits,
    provisional: false,
    count: { value: hits.length, exact: true },
    visits: { value: visits, exact: true },
    cursor: null,
  }
  return {
    request,
    started: { sessionId: `demo-${Date.now()}`, indexer: step.indexer },
    events: [
      { type: 'indexer', data: step.indexer },
      { type: 'step', data: step },
    ],
  }
}
