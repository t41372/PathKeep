/**
 * The newest automatic backup of one kind of data, and where its record
 * opens. Home's alert about it and Settings › Schedule both name that
 * backup, so the alert's button lands on the run it talks about, and the
 * schedule says the last backup didn't finish instead of showing only the
 * last one that did.
 *
 * The scheduler keeps its attempts outside the archive. Once the archive is
 * restored or another is brought in, a browsing run's number can name some
 * other run or none, so a run that didn't finish is looked up by its whole
 * reference first (as the Agent backup page does before it opens one); one
 * the archive no longer has gets no link and no record.
 *
 * Responsibilities: picking the run from the scheduler's recent attempts
 * (newest first), its address, and whether the archive still has it. A kind
 * that wasn't due in an attempt, or that is still running, didn't back up in
 * it.
 * Not responsible for: wording, or loading what the run recorded.
 */
import { useMemo } from 'react'
import {
  dataKindsErrorCode,
  type DataKindId,
} from '@/lib/backend-client/data-kinds'
import { useArchiveRun } from '@/lib/queries/agent-backup'
import { spaceBackupPath } from '@/lib/spaces'
import type { ScheduleStatus, ScheduledKindResult } from '@/lib/types'

export interface ScheduledRun {
  result: ScheduledKindResult
  /** When it finished, or when it started if it never did. */
  at: string
  /** A browsing run's id, which its record is loaded by. */
  browsingRunId: number | null
  /** Where its record opens; none when the scheduler names no run. */
  link: string | null
}

/** A run that didn't finish, once the archive was asked for it. */
export interface CheckedRun extends ScheduledRun {
  /** Whether the archive has it isn't known yet. */
  checking: boolean
}

const BACKED_UP = new Set<ScheduledKindResult['outcome']>([
  'success',
  'partial',
  'failed',
  'interrupted',
])

export function latestScheduledRun(
  status: ScheduleStatus | undefined,
  kind: DataKindId,
): ScheduledRun | null {
  for (const attempt of status?.recentAttempts ?? []) {
    const result = attempt.kindResults?.find((item) => item.kind === kind)
    if (!result || !BACKED_UP.has(result.outcome)) continue
    const ref = result.runRef
    // `browsing:<archive>/<run id>`; a conversation run is opened by its reference.
    const browsingRunId = ref?.startsWith('browsing:')
      ? Number(ref.slice(ref.lastIndexOf('/') + 1)) || null
      : null
    const link =
      kind === 'browsing'
        ? browsingRunId === null
          ? null
          : spaceBackupPath('browsing', `?run=${browsingRunId}`)
        : ref === null
          ? null
          : spaceBackupPath('agent', `?run=${encodeURIComponent(ref)}`)
    return {
      result,
      at: attempt.finishedAt ?? attempt.startedAt,
      browsingRunId,
      link,
    }
  }
  return null
}

/**
 * The newest automatic backup of a kind that didn't finish: `null` when
 * there is none, or when the newest one finished. A browsing run the archive
 * no longer has keeps its result and loses its link and its id.
 */
export function useUnfinishedScheduledRun(
  status: ScheduleStatus | undefined,
  kind: DataKindId | undefined,
): CheckedRun | null {
  const run = useMemo(() => {
    const latest = kind ? latestScheduledRun(status, kind) : null
    return latest && latest.result.outcome !== 'success' ? latest : null
  }, [status, kind])
  const ref = run?.result.runRef ?? null
  const check = useArchiveRun(ref?.startsWith('browsing:') ? ref : null)
  const asked = ref !== null && ref.startsWith('browsing:')
  const gone = dataKindsErrorCode(check.error) === 'record-unavailable'
  const checking = asked && check.isPending
  return useMemo(
    () =>
      run && {
        ...run,
        checking,
        ...(gone ? { browsingRunId: null, link: null } : {}),
      },
    [run, checking, gone],
  )
}
