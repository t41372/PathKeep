/**
 * Rows of one view of one conversation, read a window at a time around
 * what is on screen (`agent-history.md` §4.5, §4.9: opening, scrolling and
 * jumping never read the whole conversation). Windows are fixed slices of
 * ranks (`WINDOW` rows each), so the same slice is one cache entry however
 * it was reached, and a slice already read stays while others load.
 *
 * Responsibilities: which windows the visible ranks need, reading them
 * (cancelling a read when it scrolls out of need), each rank's row or its
 * state (loading, failed), the windows read, the view's length, and asking
 * for a fresh header when the publication moved on (`stale_cursor`). Not
 * responsible for: drawing.
 */
import { useQueries } from '@tanstack/react-query'
import { useCallback, useEffect, useMemo } from 'react'
import {
  agentChatsClient,
  type ChatView,
  type ChatWindow,
} from '@/lib/backend-client/agent-chats'
import { commandErrorCode } from '@/lib/ipc/command-error'
import { queryClient, queryKeys } from '@/lib/query'

export const WINDOW = 100

export type RankState<Row> =
  | { state: 'row'; row: Row }
  | { state: 'loading' }
  | { state: 'failed'; error: Error; retry: () => void }

interface Options {
  id: string
  publication: string
  view: ChatView
  /** A source other than the current one (an in-session subagent's); `null`: the current. */
  branch: string | null
  /** A leaf (Pi, Devin); `null` for the line the tool used last. */
  leaf: number | null
  /** The view's length before a window says (the header's counts). */
  knownTotal: number
  /** The ranks on screen, overscan included; `null` before the first draw. */
  range: { first: number; last: number } | null
  /** Called when the publication moved on: read the header again. */
  onStale: () => void
}

/** The length a window of this line (`lineKey`, a window key without its index) gave. */
function answeredTotal(line: readonly unknown[]) {
  for (const [, data] of queryClient.getQueriesData<ChatWindow<unknown>>({
    queryKey: line,
  }))
    if (data) return data.total
  return null
}

/** The part of a cache key that names a line: its source, if not the current one, and its end. */
export function lineKey(branch: string | null, leaf: number | null) {
  const end = leaf === null ? 'current' : `leaf:${leaf}`
  return branch === null ? end : `source:${branch}|${end}`
}

export function useWindows<Row>({
  id,
  publication,
  view,
  branch,
  leaf,
  knownTotal,
  range,
  onStale,
}: Options) {
  const line = lineKey(branch, leaf)
  const keyOf = useCallback(
    (index: number) =>
      queryKeys.agentChatWindow(id, publication, view, line, index),
    [id, publication, view, line],
  )
  const indexes = useMemo(() => {
    const first = range ? Math.floor(range.first / WINDOW) : 0
    const last = range ? Math.floor(range.last / WINDOW) : 0
    const list: number[] = []
    for (let index = first; index <= last; index += 1) list.push(index)
    return list
  }, [range])

  const results = useQueries({
    queries: indexes.map((index) => ({
      queryKey: keyOf(index),
      queryFn: async ({ signal }: { signal: AbortSignal }) => {
        const requestId = crypto.randomUUID()
        const cancel = () =>
          void agentChatsClient.cancel(requestId).catch(() => {})
        signal.addEventListener('abort', cancel, { once: true })
        try {
          return await agentChatsClient.window<Row>({
            id,
            publication,
            view,
            ...(branch === null ? {} : { branch }),
            ...(leaf === null ? {} : { leaf }),
            anchor: { kind: 'rank', rank: index * WINDOW },
            limit: WINDOW,
            requestId,
          })
        } finally {
          signal.removeEventListener('abort', cancel)
        }
      },
      staleTime: Infinity,
      retry: false,
    })),
  })

  const stale = results.some(
    (result) => commandErrorCode(result.error) === 'stale_cursor',
  )
  useEffect(() => {
    if (stale) onStale()
  }, [stale, onStale])

  // The newest answer's length wins: a leaf's line is only known once read.
  // While none of the windows needed now is read (a jump far down), the
  // length another window of this line already gave stands, not
  // `knownTotal`: a publication never changes, so that length is exact, and
  // the list keeps its height instead of shrinking under the scroll.
  let total: number | null = null
  for (const result of results) if (result.data) total = result.data.total
  total ??= answeredTotal(keyOf(0).slice(0, -1)) ?? knownTotal

  // Window `index` (ranks `index * WINDOW` onward), once read: rows look
  // at the rows read around them (`callJoins`).
  const windowAt = useCallback(
    (index: number) =>
      queryClient.getQueryData<ChatWindow<Row>>(keyOf(index)) ?? null,
    // `results` changes whenever a window arrives, so windows are read again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [keyOf, results],
  )

  const rankState = useCallback(
    (rank: number): RankState<Row> => {
      const index = Math.floor(rank / WINDOW)
      const data = windowAt(index)
      if (data) {
        const row = data.rows[rank - data.first]
        if (row !== undefined) return { state: 'row', row }
      }
      const key = keyOf(index)
      const error = queryClient.getQueryState(key)?.error
      if (error)
        return {
          state: 'failed',
          error: error instanceof Error ? error : new Error(String(error)),
          retry: () => void queryClient.refetchQueries({ queryKey: key }),
        }
      return { state: 'loading' }
    },
    [keyOf, windowAt],
  )

  return { total, rankState, windowAt }
}
