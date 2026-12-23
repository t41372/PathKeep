/**
 * Checks the page's own search of the conversations (`words.ts`) while the
 * recording is made: asks the real backend for every word said in them, and
 * a few things no single word stands for, and stops the recording if one
 * answer differs (what the query was read as, a card, a count, a snippet,
 * a place, their order).
 *
 * Responsible for: what is asked, and what an answer says once it has
 * ended. Not responsible for: reaching the backend (`record.ts`).
 */
import type {
  FindRequest,
  SearchCard,
  SearchFrame,
  SearchMatch,
  SearchRequest,
  SearchRole,
} from '@/lib/backend-client/agent-search'
import { canonical } from './shards.ts'
import type { Dictionaries } from './query.ts'
import { wordSearch, type Listed, type Talk } from './words.ts'

/**
 * Frames arrive in pieces and some twice; this is what the screen ends
 * with, without the cards of the conversations `apart`.
 */
function ended(frames: SearchFrame[], apart: Set<string>) {
  const cards = new Map<string, SearchCard>()
  const readAs: object[] = []
  const places = new Map<string, SearchMatch>()
  let end = { hits: 0, conversations: 0 }
  for (const { type, payload } of frames) {
    if (type === 'groups')
      for (const card of payload.items) cards.set(card.id, card)
    else if (type === 'matches')
      for (const match of payload.items)
        places.set(String(match.position), match)
    else if (type === 'started') readAs.push(payload.understood)
    else if (type === 'spellings') readAs.push(payload.changes)
    else if (type === 'finished') end = { ...payload }
    else if (type === 'error')
      throw new Error(`A search ended with ${payload.code}.`)
  }
  for (const id of apart) {
    end.hits -= cards.get(id)?.hits ?? 0
    end.conversations -= Number(cards.delete(id))
  }
  const inOrder = [...places.values()].sort((a, b) => {
    const [x, y] = [a.position ?? [], b.position ?? []]
    const at = x.findIndex((value, i) => value !== y[i])
    return at < 0 ? x.length - y.length : x[at] - (y[at] ?? -1)
  })
  return { readAs, totals: [end], cards: [...cards.values()], places: inOrder }
}

/** The first way the page's answer differs from the app's, in words. */
function difference(
  page: SearchFrame[],
  app: SearchFrame[],
  apart: Set<string>,
): string | null {
  const [a, b] = [ended(page, apart), ended(app, apart)]
  for (const kind of ['readAs', 'totals', 'cards', 'places'] as const)
    for (let i = 0; i < Math.max(a[kind].length, b[kind].length); i += 1) {
      const [one, other] = [canonical(a[kind][i]), canonical(b[kind][i])]
      if (one !== other)
        return `${kind} ${i}: ${one.slice(0, 400)}, the app ${other.slice(0, 400)}`
    }
  return null
}

/** An answer, or the code it was refused with, before a frame was sent. */
async function answerOf<T>(read: () => T | Promise<T>) {
  try {
    return { frames: await read() }
  } catch (error) {
    const { code } = error as { code?: string }
    if (!code) throw error
    return { refused: code }
  }
}

/** Searches no single word stands for; each is also found in one conversation. */
const harder: {
  query: string
  roles?: SearchRole[]
  filters?: SearchRequest['filters']
  order?: SearchRequest['order']
}[] = [
  { query: 'retry attempt' },
  { query: 'cargo test' },
  { query: "what's" },
  { query: 'recipes/soda-bread.md' },
  { query: 'ZEBRA crossing' },
  { query: '"no brood"' },
  { query: '"running running"' },
  { query: '/star.?charts|retr(y|ies)/' },
  { query: '/\\bAPI\\b/' },
  { query: '/^the/' },
  { query: '/\\d{3,}/' },
  { query: '記帳本' },
  { query: '記' },
  { query: '记账本' },
  { query: '本記帳' },
  { query: '記 帳' },
  { query: 'recip' },
  { query: '"recip"' },
  { query: 'RÉCIPES' },
  { query: 'soda OR brood' },
  { query: 'the -bread' },
  { query: 'the -"no brood"' },
  { query: 'recipies' },
  { query: 'recipies OR carog' },
  { query: '"recipies"' },
  { query: 'zzzz' },
  { query: '-bread' },
  { query: '""' },
  { query: '_' },
  { query: '/(/' },
  { query: 'the after:soon' },
  { query: 'intitle:the' },
  { query: 'the after:2020' },
  { query: 'the before:2020-01-01' },
  { query: 'the', order: 'relevance' },
  { query: 'recip', order: 'relevance' },
  { query: 'cargo', roles: ['agent'] },
  { query: 'systemctl', roles: ['user'] },
  { query: 'the', roles: ['thinking'] },
  { query: 'the', roles: ['user', 'agent'] },
  { query: 'the', filters: { harnesses: ['deepseek'] } },
  { query: 'the', filters: { range: '90d' } },
  { query: 'the', filters: { range: 'today' } },
  { query: 'the', filters: { flags: ['hasEdits'] } },
]

/**
 * Throws when an answer of the page differs from the backend's. `apart`
 * names the conversations the app reads more of than the recording holds.
 */
export async function compareWithBackend({
  dictionaries,
  talks,
  listed,
  apart,
  zone,
  ask,
}: {
  dictionaries: Dictionaries
  talks: Talk[]
  listed: Listed
  apart: Set<string>
  zone: string
  ask: (command: string, request: object) => Promise<SearchFrame[]>
}) {
  const { searchTalks, findInTalks } = wordSearch(dictionaries)
  const differ: string[] = []
  let asked = 0
  const compare = async (
    request: object,
    look: () => SearchFrame[] | null,
    command: string,
    without: Set<string>,
  ) => {
    const app = await answerOf(() => ask(command, request))
    const page = await answerOf(look)
    asked += 1
    let way: string | null
    if (app.refused || page.refused)
      way =
        app.refused === page.refused
          ? null
          : `${page.refused ?? 'answered'}, the app ${app.refused ?? 'answered'}`
    else
      way = page.frames
        ? difference(page.frames, app.frames!, without)
        : 'not in the recording'
    if (way) differ.push(`${canonical(request)}: ${way}`)
  }
  const search = async ({
    query,
    roles,
    filters,
    order,
  }: (typeof harder)[number]) => {
    const request: SearchRequest = {
      query,
      roles: roles ?? ['user', 'agent', 'thinking'],
      filters: {
        harnesses: [],
        flags: [],
        range: 'all',
        timeZone: zone,
        ...filters,
      },
      ...(order && { order }),
    }
    await compare(
      request,
      () => searchTalks(talks, request, listed),
      'search_agent_conversations',
      apart,
    )
  }
  const find = (request: FindRequest) =>
    compare(
      request,
      () => findInTalks(talks, request),
      'find_in_agent_conversation',
      new Set(),
    )

  const wordsIn = (text: string) =>
    text.toLowerCase().match(/[\p{L}\p{N}_]+/gu) ?? []
  const said = new Set<string>()
  for (const { header, rows } of talks) {
    const parts = rows.flatMap((row) => row.parts)
    for (const { kind, text } of parts)
      if (kind !== 'callResult')
        for (const word of wordsIn(text)) said.add(word)
    const { id } = header.summary
    if (header.parentId || apart.has(id)) continue
    // Not all of every part: one tool's output is 1.6 MB of numbers.
    const its = new Set(
      parts.flatMap(({ text }) => wordsIn(text.slice(0, 400))),
    )
    for (const query of [...its].slice(0, 150)) await find({ id, query })
    for (const { query, order } of harder) if (!order) await find({ id, query })
  }
  for (const query of said) await search({ query })
  for (const one of harder) await search(one)

  if (differ.length > 0)
    throw new Error(
      `Asked ${asked} times, the demo's own search differs from the app's ${differ.length} times:\n  ${differ.slice(0, 10).join('\n  ')}`,
    )
  console.log(`The demo's own search answered ${asked} times as the app does.`)
}
