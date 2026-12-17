/**
 * What ⌘K shows of Agent conversations: the six most recent conversations
 * (not put away) and five projects before any search; once searched (Enter
 * in the palette), the conversations whose title matches (put-away ones
 * too) and the projects whose name does (`data-spaces.md` §6).
 *
 * Responsibilities: one read per search, each with its own request id, so
 * the backend stops a read the next search or closing the palette made
 * pointless (`cancel_agent_read`), and the last answer stays on screen
 * until the next arrives. A search's answer stays as it came (outside
 * `archiveData`: a backup doesn't search again by itself); the recent list
 * is read afresh at every opening. Read only while the kind is on or
 * paused and its store opens. A refusal that only means "not now" (locked,
 * off, its store closed, a read called off) is no error worth showing.
 * Not responsible for: drawing (`palette-results.tsx`).
 */
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { agentChatsClient } from '@/lib/backend-client/agent-chats'
import { agentPaletteClient } from '@/lib/backend-client/agent-palette'
import { commandErrorCode } from '@/lib/ipc/command-error'
import { queryKeys } from '@/lib/query'
import { useAgentKind } from '@/lib/queries/agent-backup'

const QUIET = new Set([
  'lock-required',
  'kind-off',
  'kind-unavailable',
  'cancelled',
  'archive-busy',
])

export function useAgentPalette(term: string, searchId: number) {
  const { readable } = useAgentKind()
  const recent = term === ''
  const query = useQuery({
    queryKey: recent
      ? [...queryKeys.archiveData, 'agent-palette', '']
      : ['palette-search', 'agent', term, searchId],
    queryFn: ({ signal }) => {
      const requestId = crypto.randomUUID()
      // Unused once the words change or the palette closes: stop the read.
      signal.addEventListener('abort', () => {
        void agentChatsClient.cancel(requestId).catch(() => undefined)
      })
      return agentPaletteClient.query(term, requestId)
    },
    enabled: readable,
    placeholderData: keepPreviousData,
    // Every opening reads the recent list afresh: a backup or a rename may
    // have come since. A search is read once per Enter.
    staleTime: recent ? 0 : Infinity,
    gcTime: 60_000,
  })
  const code = query.isError ? commandErrorCode(query.error) : null
  return {
    data: readable ? query.data : undefined,
    /** Nothing to show yet for any words. */
    loading: readable && query.isPending && query.fetchStatus !== 'idle',
    /** Rows from earlier words, while the answer for these is on its way. */
    stale: query.isPlaceholderData,
    failed: readable && query.isError && !QUIET.has(code ?? ''),
  }
}
