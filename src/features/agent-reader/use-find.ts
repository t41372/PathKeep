/**
 * Find in this conversation (`agent-history.md` §4.6): every occurrence in
 * the conversation and its subagents, collapsed parts and titles included,
 * streamed, so a long conversation counts up while it is searched. What was
 * said arrives first, from anywhere in the conversation; the scan of the
 * backup follows in order and brings the rest, repeating what was said.
 *
 * Responsibilities: one find at a time (a new query or closing stops the
 * one before), the occurrences in the conversation's order (by `position`,
 * each once) and grouped by where they are drawn, shown once per frame;
 * starting again when the conversation was published anew
 * (`stale_cursor`). Not responsible for: which occurrence is current,
 * scrolling or painting (`find-paint.ts`, `reader.tsx`).
 */
import { useEffect, useState } from 'react'
import type {
  SearchFrame,
  SearchMatch,
  SpellingChange,
} from '@/lib/backend-client/agent-search'
import { commandErrorCode } from '@/lib/ipc/command-error'
import { openConversationFind } from '@/lib/ipc/agent-read-stream'
import { utf8RangeToIndexes } from '@/lib/utf8-range'

/** Where an occurrence is drawn: a record's part, or a subagent's title. */
export function partToken(match: SearchMatch) {
  if (match.role === 'title') return `title:${match.subagentId ?? ''}`
  if (!match.address || match.part === null) return null
  return `${match.address.sourceId}:${match.address.ordinal}:${match.part}`
}

/** Which comes first in the conversation: negative when `a` does. */
export function comparePositions(a: SearchMatch, b: SearchMatch) {
  const x = a.position ?? []
  const y = b.position ?? []
  for (let i = 0; i < Math.min(x.length, y.length); i += 1)
    if (x[i] !== y[i]) return x[i] - y[i]
  return x.length - y.length
}

/** One occurrence, however it was found. */
export function matchKey(match: SearchMatch) {
  return (match.position ?? []).join(',')
}

/** Where `match` is (or would go) in `items`, which are in order. */
export function positionIndex(items: SearchMatch[], match: SearchMatch) {
  let low = 0
  let high = items.length
  while (low < high) {
    const middle = (low + high) >> 1
    if (comparePositions(items[middle], match) < 0) low = middle + 1
    else high = middle
  }
  return low
}

/** The words that matched, as the snippet shows them. */
export function matchedText(match: SearchMatch) {
  const [from, to] = utf8RangeToIndexes(match.text, match.highlight)
  return match.text.slice(from, to)
}

export interface FoundMatches {
  /** In the conversation's order, each once: `items[i]` is number `i + 1`. */
  items: SearchMatch[]
  /** By `partToken`. */
  byToken: Map<string, SearchMatch[]>
}

export interface FindState {
  phase: 'idle' | 'finding' | 'done' | 'failed'
  matches: FoundMatches
  error: string | null
}

const idle: FindState = {
  phase: 'idle',
  matches: { items: [], byToken: new Map() },
  error: null,
}
const finding: FindState = { ...idle, phase: 'finding' }

export function useFind(
  id: string,
  query: string | null,
  /** The Pi leaf the reader shows; `null` for the line the tool used last. */
  leaf: number | null,
  /** Spellings the search it was opened from looked for instead. */
  near: SpellingChange[],
  onStale: () => void,
) {
  const [attempt, setAttempt] = useState(0)
  // What was found, and for which find: from the render that asks for a new
  // query, conversation or attempt on, the last one's matches are not this
  // one's (the reader would go to the last query's first occurrence as the
  // new one's).
  const spellings = JSON.stringify(near)
  const key = query
    ? `${id}\n${leaf ?? ''}\n${attempt}\n${spellings}\n${query}`
    : null
  const [found, setFound] = useState<{ key: string; state: FindState } | null>(
    null,
  )

  useEffect(() => {
    if (!key || !query) return
    let live = true
    let frame = 0
    const items: SearchMatch[] = []
    const seen = new Set<string>()
    const byToken = new Map<string, SearchMatch[]>()
    let phase: FindState['phase'] = 'finding'
    let error: string | null = null
    const flush = () => {
      frame = 0
      if (!live) return
      setFound({
        key,
        state: { phase, matches: { items: items.slice(), byToken }, error },
      })
    }
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(flush)
    }
    const onFrame = (event: SearchFrame) => {
      if (!live) return
      if (event.type === 'matches') {
        for (const match of event.payload.items) {
          const key = matchKey(match)
          if (seen.has(key)) continue
          seen.add(key)
          // Mostly at the end: each pass arrives in order.
          const at =
            items.length === 0 ||
            comparePositions(items[items.length - 1], match) < 0
              ? items.length
              : positionIndex(items, match)
          items.splice(at, 0, match)
          const token = partToken(match)
          if (!token) continue
          const list = byToken.get(token)
          if (list) list.push(match)
          else byToken.set(token, [match])
        }
        schedule()
      } else if (event.type === 'finished') {
        phase = 'done'
        schedule()
      } else if (event.type === 'error') {
        if (event.payload.code === 'stale_cursor') {
          onStale()
          setAttempt((n) => n + 1)
          return
        }
        phase = 'failed'
        error = event.payload.code
        schedule()
      }
    }
    let close: (() => void) | null = null
    openConversationFind(
      {
        id,
        query,
        ...(leaf === null ? {} : { leaf }),
        ...(spellings === '[]'
          ? {}
          : { spellings: JSON.parse(spellings) as SpellingChange[] }),
      },
      onFrame,
    ).then(
      (stream) => {
        if (live) close = stream.close
        else stream.close()
      },
      (failure: unknown) => {
        if (!live) return
        phase = 'failed'
        error = commandErrorCode(failure) ?? 'failed'
        schedule()
      },
    )
    return () => {
      live = false
      if (frame) cancelAnimationFrame(frame)
      close?.()
    }
  }, [key, id, query, leaf, spellings, onStale])

  if (!key) return idle
  return found?.key === key ? found.state : finding
}
