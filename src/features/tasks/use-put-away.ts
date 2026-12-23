/**
 * Putting rows of "Needs a look" away on the background tasks page: one
 * row's "Got it", or "Hide all" for every row the group shows. The rows
 * leave the list the moment the button is pressed, the backend is told, and
 * the lists are read again; a row that could not be put away comes back,
 * with a notice that says why (user 2026-12-19: each press waited until the
 * whole page was read again, and dozens of rows took minutes to clear).
 *
 * Responsibilities: which rows are on their way out; sending what puts each
 * away (a ledger row's dismiss; a conversation backup's dismiss and its
 * format notices), all at once and without holding the page's other
 * buttons; one notice for whatever failed.
 * Not responsible for: which rows need a look (the backend) or a row's
 * other commands.
 */
import { useSyncExternalStore } from 'react'
import { backgroundTasksClient } from '@/lib/backend-client/background-tasks'
import { useI18n } from '@/lib/i18n'
import { queryClient, queryKeys } from '@/lib/query'
import { browsingTasksKey } from '@/lib/queries/background-tasks'
import {
  putAwayTask,
  toastControlError,
} from '@/features/agent-backup/use-task-control'
import type { TaskEntry } from './task-entry'

let leaving: ReadonlySet<string> = new Set()
const listeners = new Set<() => void>()

function publish(next: ReadonlySet<string>) {
  leaving = next
  for (const listener of listeners) listener()
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

/** The keys (`TaskEntry.key`) of rows on their way out of "Needs a look". */
export function useLeaving() {
  return useSyncExternalStore(subscribe, () => leaving)
}

/** Whether "Hide all" can take the row out of "Needs a look". */
export function canPutAway(entry: TaskEntry) {
  if (entry.browsing) return entry.browsing.commands.includes('dismiss')
  if (entry.agent)
    return (
      entry.agent.actions.includes('dismiss') ||
      (entry.agent.formatNotices?.length ?? 0) > 0
    )
  return false
}

export function usePutAway() {
  const { t } = useI18n()
  return async (entries: readonly TaskEntry[]) => {
    const rows = entries.filter(canPutAway)
    if (rows.length === 0) return
    const keys = rows.map((entry) => entry.key)
    publish(new Set([...leaving, ...keys]))
    const failures: unknown[] = []
    const failed = (error: unknown) => {
      failures.push(error)
    }
    await Promise.all([
      ...rows.flatMap((entry) =>
        entry.browsing
          ? [backgroundTasksClient.dismiss(entry.browsing.taskId).catch(failed)]
          : [],
      ),
      // A conversation backup's actions change its token, so one at a time.
      (async () => {
        for (const entry of rows)
          if (entry.agent) await putAwayTask(entry.agent).catch(failed)
      })(),
    ])
    if (failures.length > 0) toastControlError(t, failures[0])
    // Read afresh, past any read that started before the backend knew.
    await Promise.all([
      queryClient.refetchQueries({
        queryKey: browsingTasksKey,
        type: 'active',
      }),
      queryClient.refetchQueries({
        queryKey: queryKeys.kindTasks,
        type: 'active',
      }),
    ]).catch(() => undefined)
    const next = new Set(leaving)
    for (const key of keys) next.delete(key)
    publish(next)
  }
}
