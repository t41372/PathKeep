/**
 * Whether the parked-conversations notice applies, and whether the user
 * closed it: the notice shows it, and the Agent card in Manage data types
 * keeps its repair once it is closed (`parked-notice.tsx`).
 */
import type { DataKindRow } from '@/lib/backend-client/data-kinds'
import { useClosedNotice } from '@/lib/closed-notices'

/**
 * Whether the notice applies and whether it was closed. Only the available
 * Agent-history row says whether lists are set aside: another kind's row,
 * or Agent conversations that don't open, leave an earlier close as it was.
 */
export function useParkedNotice(row: DataKindRow | undefined) {
  const known =
    row?.kind === 'agent-history' && row.availability === 'available'
  const applies = known && row.readerRebuildRequired === true
  const notice = useClosedNotice(
    'agent-repair:parked',
    known ? (applies ? '' : null) : undefined,
  )
  return { applies, closed: notice.closed, close: notice.close }
}
