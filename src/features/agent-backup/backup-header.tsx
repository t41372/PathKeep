/**
 * The Agent backup page's header: what the archive holds, the last finished
 * backup (its dot follows how it ended, with what it left for the next
 * backup and its notes counted beside it; one that failed, did not save
 * everything, left something for the next backup or left notes opens its
 * details),
 * "Back up now", or while this kind backs up
 * a line of progress in real units and a bar that slides (no total is
 * known; paused in its last step, the bar holds still and says so). Where
 * "Back up now" would be refused, the way out stands in its place: "Set up"
 * while this computer isn't backing up yet, "Choose folders" while no
 * approved folder is here. Under it, the states the spec asks for: paused,
 * this computer not backing up yet, on with nothing to back up (choose
 * folders; or every tool switched off: switch one on), the first backup not
 * finished, the last backup's problem. Those notes can be closed, which is
 * why none of them holds the only button for anything.
 *
 * Not responsible for: starting the backup (`use-start-backup.ts`).
 */
import { HardDriveDownload, Info, TriangleAlert } from 'lucide-react'
import type { ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { CloseNotice } from '@/components/app/close-notice'
import { PageHeader } from '@/components/app/section-card'
import { Button } from '@/components/ui/button'
import { Progress } from '@/components/ui/progress'
import { Skeleton } from '@/components/ui/skeleton'
import type {
  AgentOverview,
  ArchiveRun,
  KindTask,
} from '@/lib/backend-client/agent-backup'
import { cn } from '@/lib/cn'
import { useClosedNotice } from '@/lib/closed-notices'
import { useFormat, useI18n, type MessageKey } from '@/lib/i18n'
import { useArchiveRun, wireNumber } from '@/lib/queries/agent-backup'
import { useOpenEnableAgent } from '@/features/enable-agent/links'
import { useRunParam } from './run-param'
import { useStartAgentBackup } from './use-start-backup'
import { taskProgressText } from './words'

const lastWords: Record<string, MessageKey> = {
  success: 'agentBackup.last.success',
  partial: 'agentBackup.last.partial',
  failed: 'agentBackup.last.failed',
  interrupted: 'agentBackup.last.interrupted',
}

const dotColour: Record<string, string> = {
  success: 'bg-green',
  partial: 'bg-brand',
  interrupted: 'bg-brand',
  failed: 'bg-red',
}

function LastBackup({ run }: { run: ArchiveRun | undefined }) {
  const { t } = useI18n()
  const format = useFormat()
  const { open } = useRunParam()
  const pill =
    'flex items-center gap-1.5 rounded-full border bg-card px-3 py-1 text-xs text-muted-foreground shadow-card'
  if (!run) {
    return (
      <span className={pill}>
        <span
          aria-hidden
          className="size-1.5 rounded-full bg-muted-foreground/50"
        />
        {t('agentBackup.last.never')}
      </span>
    )
  }
  const time = format.dayAndTime(run.finishedAt ?? run.startedAt ?? 0)
  const notes = wireNumber(run.noteCount)
  const deferred = wireNumber(run.deferredCount)
  const text = [
    t(lastWords[run.result] ?? 'agentBackup.last.failed', { time }),
    deferred > 0 && t('agentBackup.runs.deferred', { count: deferred }),
    notes > 0 && t('agentBackup.runs.notes', { count: notes }),
  ]
    .filter(Boolean)
    .join(t('agentTasks.progress.join'))
  const dot = (
    <span
      aria-hidden
      className={cn('size-1.5 rounded-full', dotColour[run.result] ?? 'bg-red')}
    />
  )
  if (run.result === 'success' && notes === 0 && deferred === 0) {
    return (
      <span className={pill}>
        {dot}
        {text}
      </span>
    )
  }
  return (
    <button
      type="button"
      onClick={() => open(run.runRef)}
      className={cn(pill, 'transition-colors hover:text-foreground')}
    >
      {dot}
      {text}
    </button>
  )
}

function Running({ task }: { task: KindTask }) {
  const { t } = useI18n()
  const format = useFormat()
  const paused = task.state === 'paused'
  const detail = [
    taskProgressText(t, format.bytes, task),
    paused && t('tasks.row.youPaused'),
  ]
    .filter(Boolean)
    .join(t('agentTasks.progress.join'))
  return (
    <span className="flex min-w-[260px] flex-col gap-1.5 rounded-lg border bg-card px-3 py-1.5 text-[13px] shadow-card">
      <span aria-live="polite" className="truncate tabular">
        {t('agentBackup.running', { detail })}
      </span>
      <Progress
        aria-label={t('agentBackup.runningLabel', {
          name: t('spaces.agent.name'),
        })}
        className={cn(
          'h-1 bg-muted [&>[data-slot=progress-indicator]]:bg-brand',
          // Paused: the bar holds still where it was.
          paused && '[&>[data-slot=progress-indicator]]:animate-none',
        )}
      />
    </span>
  )
}

function Note({
  tone = 'info',
  children,
  action,
  onClose,
}: {
  tone?: 'info' | 'warn'
  children: ReactNode
  action?: ReactNode
  /** Puts the note away (`useClosedNotice`). */
  onClose: () => void
}) {
  const Icon = tone === 'warn' ? TriangleAlert : Info
  return (
    <div
      role="status"
      className={cn(
        'flex flex-wrap items-start gap-3 rounded-xl border px-5 py-3.5 text-[13px]',
        tone === 'warn' ? 'border-brand/25 bg-brand-soft' : 'bg-card',
      )}
    >
      <Icon
        aria-hidden
        className={cn(
          'mt-0.5 size-4 shrink-0',
          tone === 'warn' ? 'text-brand' : 'text-muted-foreground',
        )}
      />
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">{children}</div>
      {action}
      <CloseNotice onClose={onClose} className={action ? 'mt-1' : '-my-0.5'} />
    </div>
  )
}

export function BackupHeader({
  overview,
  lastFinished,
  running,
  paused,
  viewOnly,
  needsReview,
  review,
}: {
  overview: AgentOverview | undefined
  lastFinished: ArchiveRun | undefined
  running: KindTask | undefined
  paused: boolean
  viewOnly: boolean
  /** On, with nothing to back up: "Back up now" would be refused. */
  needsReview: boolean
  /** Which way out, once the sources say (`agentReviewKind`). */
  review: 'choose-folders' | 'switch-on' | undefined
}) {
  const { t } = useI18n()
  const backup = useStartAgentBackup()
  const openEnable = useOpenEnableAgent()
  const { open } = useRunParam()
  const name = t('spaces.agent.name')
  const first = overview?.firstBackup
  // Each group of notes below shows one at a time; a closed one stays away
  // while the same note applies (`closed-notices.ts`).
  const stateNote = useClosedNotice(
    'agent-backup:state',
    viewOnly
      ? 'view-only'
      : (review ?? (paused ? 'paused' : needsReview ? undefined : null)),
  )
  const firstNote = useClosedNotice(
    'agent-backup:first',
    first === 'running'
      ? 'running'
      : first === 'interrupted' || first === 'failed'
        ? 'not-finished'
        : overview
          ? null
          : undefined,
  )
  // As on Home: the next backup with the same problem is the one already
  // closed; one that failed where it saved too little before, or that
  // couldn't save something else, is new. What it couldn't save is in its
  // record, so until that is read the note is neither shown nor forgotten.
  const problem =
    lastFinished?.result === 'failed' || lastFinished?.result === 'partial'
      ? lastFinished
      : undefined
  const record = useArchiveRun(problem?.runRef ?? null)
  const problemNote = useClosedNotice(
    'agent-backup:problem',
    lastFinished === undefined || (problem && record.isPending)
      ? undefined
      : problem
        ? [
            problem.result,
            ...(record.data?.pages[0]?.warningGroups ?? [])
              .map((group) => `${group.code}:${group.tool ?? ''}`)
              .sort(),
          ].join('\n')
        : null,
  )

  return (
    <>
      <PageHeader
        title={t('agentBackup.title')}
        subtitle={
          overview ? (
            t('agentBackup.subtitle', {
              name,
              count: t('agentBackup.conversations', {
                count: wireNumber(overview.roots),
              }),
            })
          ) : (
            <>
              <span className="sr-only">{t('agentBackup.countLoading')}</span>
              <Skeleton aria-hidden className="mt-1 h-3.5 w-72" />
            </>
          )
        }
        actions={
          <>
            {overview && <LastBackup run={lastFinished} />}
            {running ? (
              <Running task={running} />
            ) : viewOnly ? (
              <Button className="h-9" onClick={openEnable}>
                {t('agentBackup.viewOnly.setUp')}
              </Button>
            ) : review === 'choose-folders' ? (
              <Button className="h-9" onClick={openEnable}>
                {t('agentBackup.review.choose')}
              </Button>
            ) : (
              !needsReview && (
                <Button
                  className="h-9"
                  disabled={backup.starting}
                  onClick={() => void backup.start()}
                >
                  <HardDriveDownload />
                  {t('agentBackup.now')}
                </Button>
              )
            )}
          </>
        }
      />
      {stateNote.closed ? null : viewOnly ? (
        <Note onClose={stateNote.close}>
          <span className="font-medium">{t('agentBackup.viewOnly.title')}</span>
          <span className="text-muted-foreground">
            {t('agentBackup.viewOnly.body')}
          </span>
        </Note>
      ) : review === 'choose-folders' ? (
        <Note tone="warn" onClose={stateNote.close}>
          <span className="font-medium">{t('agentBackup.review.title')}</span>
          <span className="text-muted-foreground">
            {t('agentBackup.review.body')}
          </span>
        </Note>
      ) : review === 'switch-on' ? (
        <Note tone="warn" onClose={stateNote.close}>
          <span className="font-medium">{t('agentBackup.switchOn.title')}</span>
          <span className="text-muted-foreground">
            {t('agentBackup.switchOn.body')}
          </span>
        </Note>
      ) : (
        paused && (
          <Note
            onClose={stateNote.close}
            action={
              <Button size="sm" variant="outline" asChild>
                <Link to="/settings/kinds">
                  {t('agentBackup.paused.manage')}
                </Link>
              </Button>
            }
          >
            <span className="font-medium">{t('agentBackup.paused.title')}</span>
            <span className="text-muted-foreground">
              {t('agentBackup.paused.body')}
            </span>
          </Note>
        )
      )}
      {!firstNote.closed && first === 'running' && (
        <Note onClose={firstNote.close}>{t('agentBackup.first.running')}</Note>
      )}
      {!firstNote.closed && (first === 'interrupted' || first === 'failed') && (
        <Note tone="warn" onClose={firstNote.close}>
          {t('agentBackup.first.notFinished')}
        </Note>
      )}
      {problem && !record.isPending && !problemNote.closed && (
        <Note
          tone="warn"
          onClose={problemNote.close}
          action={
            <Button
              size="sm"
              variant="outline"
              onClick={() => open(problem.runRef)}
            >
              {t('agentBackup.problem.see')}
            </Button>
          }
        >
          {t(
            problem.result === 'failed'
              ? 'agentBackup.problem.failed'
              : 'agentBackup.problem.partial',
          )}
        </Note>
      )}
    </>
  )
}
