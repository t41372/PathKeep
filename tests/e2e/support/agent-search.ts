/**
 * Records search and the reader's find, for the specs: a search (by words,
 * or by meaning page after page) or a find run through the backend the way
 * the window runs one, read to its last frame over the bridge
 * (`/previews/{streamId}/events`), to check the screen against; the
 * semantic index's status; and what find lights on the page (the CSS
 * highlights).
 */
import type { Page } from '@playwright/test'
import { resolveDesktopBridgeEnv } from '../../../scripts/pathkeep-dev-desktop-bridge.mjs'
import { backend } from './fixture'

export interface SearchFrame {
  type: string
  payload: {
    items?: { id: string; hits: number; snippets?: unknown[] }[]
    hits?: number
    conversations?: number
    searchedCount?: number
    filtered?: boolean
    indexLag?: number
    complete?: boolean
    partlyRead?: { conversations: number; folders: number }
    code?: string
  }
}

async function readStream(command: string, request: object) {
  const { devIpcUrl } = resolveDesktopBridgeEnv(process.env)
  const started = await backend<{ streamId: string }>(command, { request })
  const response = await fetch(
    `${devIpcUrl}/previews/${encodeURIComponent(started.streamId)}/events`,
  )
  return (await response.text())
    .split('\n')
    .filter((line) => line.startsWith('data:'))
    .map((line) => JSON.parse(line.slice('data:'.length)) as SearchFrame)
}

/**
 * A Records search to its end: the cards in arrival order (a later copy of
 * a card replaces it in place) and the finished frame.
 */
export async function wireSearch(request: object) {
  const frames = await readStream('search_agent_conversations', request)
  const order: string[] = []
  const cards = new Map<string, { id: string; hits: number }>()
  for (const frame of frames)
    if (frame.type === 'groups')
      for (const card of frame.payload.items ?? []) {
        if (!cards.has(card.id)) order.push(card.id)
        cards.set(card.id, card)
      }
  const finished = frames.find((frame) => frame.type === 'finished')
  if (!finished)
    throw new Error(
      `The search did not finish: ${frames.at(-1)?.type} ${JSON.stringify(frames.at(-1)?.payload)}`,
    )
  return {
    order,
    cards,
    hits: finished.payload.hits!,
    conversations: finished.payload.conversations!,
    searched: finished.payload.searchedCount!,
    filtered: finished.payload.filtered!,
    indexLag: finished.payload.indexLag!,
    complete: finished.payload.complete!,
    partlyRead: finished.payload.partlyRead!,
  }
}

/** One passage of a semantic search, as the backend streams it. */
export interface WirePassage {
  id: string
  title: string | null
  address: {
    conversationId: string
    sourceId: string
    ordinal: number
    publication: string
  }
  role: string
  text: string
  chunk: number
  score: number
}

/**
 * The passage's identity as Records writes it on the page
 * (`data-passage`): `<conversation>/<ordinal>:<source>/<chunk>`.
 */
export const passageKey = (passage: WirePassage) =>
  `${passage.address.conversationId}/${passage.address.ordinal}:${passage.address.sourceId}/${passage.chunk}`

/** The most pages `wireSemantic` reads before it calls the cursor a loop. */
const PAGE_LIMIT = 10_000

/** One page of a search by meaning: its passages and its `started` and `finished`. */
async function wireSemanticPage(request: object, cursor: string | null) {
  const frames = await readStream('search_agent_conversations', {
    mode: 'semantic',
    ...request,
    ...(cursor === null ? {} : { cursor }),
  })
  const started = frames.find((frame) => frame.type === 'started')
  const finished = frames.find((frame) => frame.type === 'finished')
  if (!started || !finished)
    throw new Error(
      `A page of the semantic search did not finish: ${frames.at(-1)?.type} ${JSON.stringify(frames.at(-1)?.payload)}`,
    )
  const passages = frames.flatMap((frame) =>
    frame.type === 'passages'
      ? (frame.payload.items as unknown as WirePassage[])
      : [],
  )
  const end = finished.payload as unknown as {
    hits: number
    generation: string
    stale: boolean
    nextCursor: string | null
  }
  if (end.hits !== passages.length)
    throw new Error(
      `A page says ${end.hits} passages but streamed ${passages.length}`,
    )
  const { pageSize } = started.payload as unknown as { pageSize: number }
  return { passages, pageSize, ...end }
}

/**
 * A search by meaning read to its last page, as Records reads it: each page
 * is the same request with the page before's `nextCursor`. Gives every
 * passage in the order streamed (closest first, across pages), each page's
 * `finished.hits`, their sum, the page size `started` named, and the last
 * page's generation and staleness. A page whose `hits` differs from its
 * passages, or that does not finish, throws. `request` is the full-text
 * one; `mode: 'semantic'` and the cursor are added here.
 */
export async function wireSemantic(request: object) {
  const pages = [await wireSemanticPage(request, null)]
  for (let last = pages[0]; last.nextCursor !== null; last = pages.at(-1)!) {
    if (pages.length === PAGE_LIMIT)
      throw new Error(`The semantic search ran past ${PAGE_LIMIT} pages`)
    pages.push(await wireSemanticPage(request, last.nextCursor))
  }
  const last = pages.at(-1)!
  return {
    passages: pages.flatMap((page) => page.passages),
    pages: pages.map((page) => page.hits),
    hits: pages.reduce((sum, page) => sum + page.hits, 0),
    pageSize: pages[0].pageSize,
    generation: last.generation,
    stale: last.stale,
  }
}

/** `get_agent_semantic_index`: whether the index may exist, what serves and what builds. */
export function semanticStatus() {
  return backend<{
    enabled: boolean
    serving: { generation: string; provider: string; model: string } | null
    stale?: boolean
    job: { jobId: string; state: string; passages: number } | null
    reason?: string
  }>('get_agent_semantic_index', { request: {} })
}

/** One occurrence as find sends it (the fields the specs read). */
export interface FoundMatch {
  /** `title` for a subagent's title. */
  role: string
  /** Clipped around the match; `highlight` is the match in it, in bytes. */
  text: string
  highlight: [number, number]
  position: number[]
  address: { sourceId: string; ordinal: number } | null
  part: number | null
  subagentId: string | null
}

/** Find in one conversation to its end: how many occurrences. */
export async function wireFind(id: string, query: string) {
  return (await wireFindFrames(id, query)).hits
}

/**
 * Find in one conversation to its end: the occurrences in the order they
 * arrived (what was said first, then the scan, which repeats it) and the
 * count it finished with.
 */
export async function wireFindFrames(id: string, query: string) {
  const frames = await readStream('find_in_agent_conversation', { id, query })
  const finished = frames.find((frame) => frame.type === 'finished')
  if (!finished) throw new Error(`Find did not finish in ${id}`)
  const arrived = frames.flatMap((frame) =>
    frame.type === 'matches'
      ? ((frame.payload.items ?? []) as unknown as FoundMatch[])
      : [],
  )
  return { arrived, hits: finished.payload.hits! }
}

/**
 * Where find's occurrences are, in the conversation's order, each named as
 * the page names the part it is drawn in (`data-part`).
 */
export async function wireFindPlaces(id: string, query: string) {
  const { arrived } = await wireFindFrames(id, query)
  const each = new Map(arrived.map((match) => [match.position.join(), match]))
  return [...each.values()]
    .sort(({ position: a }, { position: b }) => {
      const at = a.findIndex((value, i) => value !== b[i])
      return at < 0 ? a.length - b.length : a[at] - b[at]
    })
    .map(({ role, subagentId, address, part }) =>
      role === 'title'
        ? `title:${subagentId}`
        : `${address!.sourceId}:${address!.ordinal}:${part}`,
    )
}

/**
 * What find lights now: every lit text, and the current one with the
 * whole text of the part it is in and that part's names.
 */
export function findHighlights(page: Page) {
  return page.evaluate(() => {
    const all = CSS.highlights.get('pathkeep-find')
    const current = CSS.highlights.get('pathkeep-find-current')
    const [range] = current ? [...current] : []
    const part = (range?.startContainer.parentElement ?? null)?.closest(
      '[data-part]',
    )
    return {
      lit: all ? [...all].map((item) => (item as Range).toString()) : [],
      current: range ? (range as Range).toString() : null,
      part: part?.textContent ?? null,
      places: part?.getAttribute('data-part')?.split(' ') ?? [],
    }
  })
}
