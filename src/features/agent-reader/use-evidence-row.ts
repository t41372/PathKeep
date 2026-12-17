/**
 * A row read from the backed-up records instead of the reader's pages. A
 * very large conversation's pages keep only what was said (the prompts,
 * replies and thinking); a tool's output or text the tool added is left
 * out (`omitted`), and opening it reads its row here (`agent-history.md`
 * §4.5).
 *
 * Responsibilities: which line the rows belong to, and reading one row,
 * cancelled when nothing needs it any more. Not responsible for: drawing,
 * or deciding what was left out (the backend does).
 */
import { useQuery } from '@tanstack/react-query'
import { createContext, useContext } from 'react'
import {
  agentChatsClient,
  type ChatRow,
} from '@/lib/backend-client/agent-chats'
import { queryKeys } from '@/lib/query'
import { hasOmitted, rowKey } from './row-model'
import { lineKey } from './use-windows'

/** The conversation and line a transcript shows: rows are read from it. */
export interface ReaderLine {
  id: string
  publication: string
  /** A source other than the current one (an in-session subagent's); `null`: the current. */
  branch: string | null
  /** A leaf (Pi, Devin); `null` for the line the tool used last. */
  leaf: number | null
}

export const ReaderLineContext = createContext<ReaderLine | null>(null)

/**
 * `row` with every part, read from the backed-up records when some are
 * left out and `wanted`; until then, and when nothing is left out, `row`.
 */
export function useEvidenceRow(row: ChatRow, wanted: boolean) {
  const line = useContext(ReaderLineContext)
  const needed = wanted && line !== null && hasOmitted(row)
  const query = useQuery({
    queryKey: queryKeys.agentChatEvidenceRow(
      line?.id ?? '',
      line?.publication ?? '',
      line === null ? 'current' : lineKey(line.branch, line.leaf),
      row.sourceId,
      row.ordinal,
    ),
    queryFn: async ({ signal }) => {
      if (!line) throw new Error('no reader line')
      const requestId = crypto.randomUUID()
      const cancel = () =>
        void agentChatsClient.cancel(requestId).catch(() => {})
      signal.addEventListener('abort', cancel, { once: true })
      try {
        const window = await agentChatsClient.window<ChatRow>({
          id: line.id,
          publication: line.publication,
          ...(line.branch === null ? {} : { branch: line.branch }),
          ...(line.leaf === null ? {} : { leaf: line.leaf }),
          anchor: {
            kind: 'record',
            sourceId: row.sourceId,
            ordinal: row.ordinal,
          },
          before: 0,
          limit: 1,
          fromEvidence: true,
          requestId,
        })
        const full = window.rows.find(
          (candidate) => rowKey(candidate) === rowKey(row),
        )
        if (!full) throw new Error('the record is not in this line')
        return full
      } finally {
        signal.removeEventListener('abort', cancel)
      }
    },
    enabled: needed,
    staleTime: Infinity,
    retry: false,
  })
  return {
    row: query.data ?? row,
    reading: needed && query.isPending,
    failed: needed && query.isError,
    retry: () => void query.refetch(),
  }
}
