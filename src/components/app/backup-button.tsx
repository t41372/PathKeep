/**
 * Backup status pill and "Back up now" button, shared by Home and Backup.
 *
 * The pill tells the last browsing backup that finished, whatever its
 * outcome: a partial, failed or interrupted run after a success must not
 * read as fine. Under a run that didn't fully succeed it adds when the last
 * complete one was.
 */
import { RefreshCw } from 'lucide-react'
import { Link } from 'react-router-dom'
import { Button } from '@/components/ui/button'
import { useBackupRunner } from '@/app/backup-runner'
import { cn } from '@/lib/cn'
import { useNow } from '@/lib/hooks/use-now'
import { useFormat, useI18n } from '@/lib/i18n'
import { useSnapshot } from '@/lib/queries/app'
import type { FinishedBrowsingBackup } from '@/lib/types'
import { spacePath } from '@/lib/spaces'
import {
  nextScheduledBackup,
  scheduleInstalled,
  useScheduleStatus,
} from '@/lib/queries/schedule'

const outcomeKey = {
  success: 'shell.backup.lastAgo',
  partial: 'shell.backup.lastPartial',
  failed: 'shell.backup.lastFailed',
  interrupted: 'shell.backup.lastInterrupted',
} as const satisfies Record<FinishedBrowsingBackup['outcome'], string>

export function BackupStatusPill() {
  const { t } = useI18n()
  const format = useFormat()
  const snapshot = useSnapshot()
  const schedule = useScheduleStatus()
  const backup = useBackupRunner()
  const now = useNow()
  const { lastFinishedBackup, lastSuccessfulBackupAt: complete } =
    snapshot.archiveStatus
  // An archive read before finished outcomes were recorded knows only the last success.
  const last =
    lastFinishedBackup ??
    (complete ? { outcome: 'success' as const, finishedAt: complete } : null)
  const next = nextScheduledBackup(schedule.data, now)

  const dueHours = schedule.data?.dueAfterHours ?? 24
  const fresh =
    last?.outcome === 'success' &&
    now - Date.parse(last.finishedAt) < dueHours * 2 * 3_600_000
  const dot = backup.running
    ? 'bg-brand animate-pulse'
    : last?.outcome === 'failed'
      ? 'bg-red'
      : fresh
        ? 'bg-green'
        : 'bg-brand'

  let text = last
    ? t(outcomeKey[last.outcome], {
        ago: format.relative(last.finishedAt, now),
      })
    : t('shell.backup.neverRun')
  const completeLine =
    !backup.running && last && last.outcome !== 'success'
      ? complete
        ? t('shell.backup.lastComplete', {
            ago: format.relative(complete, now),
          })
        : t('shell.backup.noComplete')
      : null
  if (backup.running) {
    const progress = backup.progress
    text = progress?.totalProfiles
      ? t('shell.backup.runningDetail', {
          done: Math.min(
            progress.completedProfiles + 1,
            progress.totalProfiles,
          ),
          total: progress.totalProfiles,
        })
      : t('shell.backup.running')
  } else if (next) {
    text += ` · ${t('shell.backup.nextAt', { time: format.time(next) })}`
  } else if (schedule.data && !scheduleInstalled(schedule.data)) {
    text += ` · ${t('shell.backup.scheduleOff')}`
  }

  return (
    <Link
      to={spacePath('browsing', 'backup')}
      className="flex min-h-9 items-center gap-2 rounded-lg border bg-card px-3 py-1 text-[13px] text-muted-foreground transition-colors hover:text-foreground"
    >
      <span className={cn('size-[7px] shrink-0 rounded-full', dot)} />
      <span className="flex flex-col leading-tight">
        <span>{text}</span>
        {/* The space keeps the two lines apart in the link's name. */}
        {completeLine && ' '}
        {completeLine && <span className="text-[11px]">{completeLine}</span>}
      </span>
    </Link>
  )
}

export function BackupNowButton({ className }: { className?: string }) {
  const { t } = useI18n()
  const backup = useBackupRunner()
  const percent = backup.progress?.progressPercent
  return (
    <Button
      onClick={() => void backup.run({ kindSpecific: true })}
      disabled={backup.running}
      className={cn('h-9', className)}
    >
      <RefreshCw className={cn(backup.running && 'animate-spin')} />
      {backup.running
        ? percent != null
          ? `${t('shell.backup.running')} ${Math.round(percent)}%`
          : t('shell.backup.running')
        : t('shell.backup.now')}
    </Button>
  )
}
