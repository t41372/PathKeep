/**
 * When Agent conversations were last backed up and when they are next, in
 * the words Home uses for browsing history, for the header of the page this
 * space opens on. It leads to the backup page, where the details are.
 */
import { Link } from 'react-router-dom'
import { Skeleton } from '@/components/ui/skeleton'
import { cn } from '@/lib/cn'
import { useNow } from '@/lib/hooks/use-now'
import { useFormat, useI18n, type MessageKey } from '@/lib/i18n'
import {
  nextScheduledBackup,
  scheduleInstalled,
  useScheduleStatus,
} from '@/lib/queries/schedule'
import { spaceBackupPath } from '@/lib/spaces'
import type { AgentBackupState } from './use-backup-state'

const outcomes: Record<string, { words: MessageKey; dot: string }> = {
  success: { words: 'shell.backup.lastAgo', dot: 'bg-green' },
  partial: { words: 'shell.backup.lastPartial', dot: 'bg-brand' },
  interrupted: { words: 'shell.backup.lastInterrupted', dot: 'bg-brand' },
  failed: { words: 'shell.backup.lastFailed', dot: 'bg-red' },
}

export function AgentBackupStatusLine({
  lastFinished,
  runsRead,
  running,
}: Pick<AgentBackupState, 'lastFinished' | 'runsRead' | 'running'>) {
  const { t } = useI18n()
  const format = useFormat()
  const now = useNow()
  const schedule = useScheduleStatus()
  if (!runsRead) return <Skeleton aria-hidden className="h-3.5 w-52" />

  const outcome = lastFinished
    ? (outcomes[lastFinished.result] ?? outcomes.failed)
    : null
  const next = nextScheduledBackup(schedule.data, now, 'agent-history')
  const paused = running?.state === 'paused'
  const text = running
    ? t(paused ? 'shell.backup.paused' : 'shell.backup.running')
    : [
        outcome && lastFinished
          ? t(outcome.words, {
              ago: format.relative(
                lastFinished.finishedAt ?? lastFinished.startedAt ?? now,
                now,
              ),
            })
          : t('shell.backup.neverRun'),
        next
          ? t('shell.backup.nextAt', { time: format.time(next) })
          : schedule.data && !scheduleInstalled(schedule.data)
            ? t('shell.backup.scheduleOff')
            : null,
      ]
        .filter(Boolean)
        .join(' · ')
  return (
    <Link
      to={spaceBackupPath('agent')}
      className="inline-flex items-center gap-2 transition-colors hover:text-foreground hover:no-underline"
    >
      <span
        aria-hidden
        className={cn(
          'size-[7px] shrink-0 rounded-full',
          running
            ? cn('bg-brand', !paused && 'animate-pulse')
            : (outcome?.dot ?? 'bg-muted-foreground/50'),
        )}
      />
      {text}
    </Link>
  )
}
