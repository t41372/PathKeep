/**
 * Where backing up Agent conversations stands: the last backup that
 * finished, the one running now, and what stands in the way of starting
 * one. The backup page and Insights (the page this space opens on) both
 * have "Back up now", so both decide from this one reading.
 *
 * Not responsible for: starting the backup (`use-start-backup.ts`).
 */
import type { ArchiveRun } from '@/lib/backend-client/agent-backup'
import { agentReviewKind } from '@/lib/backend-client/data-kinds'
import {
  useAgentKind,
  useAgentRuns,
  useAgentSources,
  useKindTasks,
  useTaskSummary,
} from '@/lib/queries/agent-backup'

/** The newest backup of this kind that has ended; running ones are not "last". */
function newestFinished(runs: readonly ArchiveRun[]) {
  return runs.find(
    (run) => run.scope === 'agent-history' && run.result !== 'running',
  )
}

export function useAgentBackupState() {
  const kind = useAgentKind()
  const sources = useAgentSources()
  const runs = useAgentRuns()
  const summary = useTaskSummary()
  // A backup paused in its last step waits there; it is still this kind's backup.
  const waiting = useKindTasks('waiting')
  const approvedHere = sources.data?.pages.some((page) =>
    page.items.some((item) => item.rootId !== null),
  )
  return {
    ...kind,
    /** Which way out when there is nothing to back up, once the sources say. */
    review: agentReviewKind(kind.row, approvedHere),
    running:
      summary.data?.running[0] ??
      waiting.data?.pages[0]?.items.find((task) => task.state === 'paused'),
    lastFinished: newestFinished(
      runs.data?.pages.flatMap((page) => page.items) ?? [],
    ),
    /** The list of backups has been read, so no `lastFinished` means none yet. */
    runsRead: runs.isSuccess,
  }
}

export type AgentBackupState = ReturnType<typeof useAgentBackupState>
