/**
 * What the first page of a space warns about (`archive.md`: a failing or
 * stalled automatic backup, a browser PathKeep can't read, and the archive
 * password at risk must not stay hidden in Backup or Security;
 * `data-spaces.md` §3.4). Each alert says what is wrong and links to the
 * place that fixes it; when nothing is wrong there are none.
 *
 * The whole archive's alerts (the schedule, the keychain, the password)
 * show on the first page of every space, because PathKeep opens on the
 * space used last and browsing can be off. A browser PathKeep can't read
 * is browsing's own and shows only on browsing's Home. A scheduler problem
 * links to Settings › Schedule and background work, where the
 * automatic-backup card is, whichever space shows it; an automatic backup
 * that didn't finish says which browsers or tools it missed and why, from
 * its run's record, and opens that run (user 2026-12-19: "open the latest
 * run" on a button that opened the schedule told nothing). What followed the
 * backup and went wrong (link previews, the semantic index) isn't what the
 * backup missed and stays in the run's record. One that missed only
 * browsers the system refuses isn't said twice on browsing's Home: the
 * alert about those browsers says it, and opens System Settings. On the
 * Agent space that alert doesn't show, so this one does.
 *
 * Each alert can be closed. It stays closed while it says the same: a
 * scheduler problem that every hourly backup meets again stays closed, the
 * browsers PathKeep can't read are named. It shows again when it says
 * something new (incomplete becomes failed, other browsers, a backup
 * missing something else), and its close is forgotten once the problem is
 * gone, so the problem shows again if it comes back
 * (`lib/closed-notices.ts`). A scheduler problem's close is not forgotten
 * that way: the scheduler holds its problems back for some minutes after
 * the computer wakes, and while a run's record loads its alert isn't
 * decided, and neither is the problem going away. The last backup that
 * finished tells those apart instead.
 *
 * Responsible for: deciding which alerts apply, from the snapshot and the
 * scheduler's status, and which of them are closed. Not responsible for:
 * rendering (`alerts-list.tsx`) or the fixes themselves, which live in
 * Backup and Settings.
 */
import { useQuery } from '@tanstack/react-query'
import { useEffect, useMemo } from 'react'
import { taskReasonText, warningText } from '@/features/agent-backup/words'
import { openFullDiskAccess } from '@/features/backup/full-disk-access'
import {
  unfinishedReasons,
  useRecordedEntries,
} from '@/features/backup/run-entries'
import { scheduleIssueText } from '@/features/backup/schedule-copy'
import { useUnfinishedScheduledRun } from '@/features/backup/scheduled-runs'
import { toolName } from '@/features/data-kinds/tools'
import { auditClient } from '@/lib/backend-client/audit'
import { refusedBrowsers, sourceList } from '@/features/backup/source-list'
import { useFormat, useI18n } from '@/lib/i18n'
import { browserDiscoveryState } from '@/lib/platform-guidance'
import { queryKeys } from '@/lib/query'
import { useArchiveRun, wireNumber } from '@/lib/queries/agent-backup'
import { useSaveConfig, useSnapshot } from '@/lib/queries/app'
import { isMacOsHost } from '@/lib/runtime'
import { spaceBackupPath, type SpaceWithPagesId } from '@/lib/spaces'
import { useScheduleStatus } from '@/lib/queries/schedule'
import {
  closedCovers,
  closeNotice,
  forgetClosedNotices,
  useClosedNotices,
} from '@/lib/closed-notices'

export interface HomeAlert {
  /** Stable across renders: the issue code or the alert's kind. */
  id: string
  tone: 'error' | 'warning'
  title: string
  detail: string
  /**
   * Where it is fixed, or the fix itself (System Settings, outside
   * PathKeep); none when nothing can fix it.
   */
  action?: { label: string; to: string } | { label: string; run: () => void }
  /** For a risk the user may accept: hides the alert for good. */
  dismiss?: { label: string; run: () => void }
  /** Puts the alert away until it says something new. */
  close: () => void
}

/** An alert as decided, before its close and its space are applied. */
type Decided = Omit<HomeAlert, 'close'> & {
  /** What it says this time; a close holds while this stays the same. */
  occurrence: string
  /** Browsing's own: shown only on browsing's Home. */
  browsingOnly?: boolean
  /** The alert about refused browsers says it, where that one shows. */
  saidByRefused?: boolean
  /** Its run's record is still being read: what it says isn't known yet. */
  pending?: boolean
}

/** Where the closes of these alerts are kept (`closed-notices.ts`). */
const SLOT = 'home:'

/**
 * The scheduler's problems with backing up. Each lasts until a backup of
 * its kind succeeds, so the last success names the problem: the same one
 * while it stays, a new one after any success, even one nobody saw.
 */
const BACKUP_PROBLEMS = new Set([
  'latest-attempt-incomplete',
  'latest-attempt-failed',
  'worker-interrupted',
  'scheduled-backup-overdue',
])

/** Whether a stored close is one of those: kept when its alert is absent. */
function closesBackupProblem(slot: string) {
  return (
    slot.startsWith(`${SLOT}schedule:`) &&
    BACKUP_PROBLEMS.has(slot.slice(slot.lastIndexOf(':') + 1))
  )
}

const SECURITY = '/settings/security'
const SCHEDULE = '/settings/background'
/** Reasons an alert spells out; the run it opens lists the rest. */
const NAMED_REASONS = 2
const NO_RECORD = { warnings: [] as string[] }

export function useHomeAlerts(
  space: SpaceWithPagesId = 'browsing',
): HomeAlert[] {
  const { t } = useI18n()
  const format = useFormat()
  const snapshot = useSnapshot()
  const schedule = useScheduleStatus()
  const { mutate: saveConfig } = useSaveConfig()
  const closed = useClosedNotices()

  // The newest automatic backup of each kind, when it didn't finish: what
  // it missed is in its run's record.
  const browsingRun = useUnfinishedScheduledRun(schedule.data, 'browsing')
  const browsingRunId = browsingRun?.browsingRunId ?? null
  const browsingChecking = browsingRun?.checking ?? false
  const browsingRecord = useQuery({
    queryKey: [...queryKeys.archiveData, 'run-detail', browsingRunId],
    queryFn: () => auditClient.getRunDetail(browsingRunId as number),
    enabled: browsingRunId !== null && !browsingChecking,
  })
  const browsingPending =
    browsingChecking || (browsingRunId !== null && browsingRecord.isPending)
  const browsingWarnings = useRecordedEntries(
    browsingRecord.data ?? NO_RECORD,
  ).warnings
  const browsingError = browsingRecord.data?.errorMessage ?? null
  const agentRun = useUnfinishedScheduledRun(schedule.data, 'agent-history')
  const agentRef = agentRun?.result.runRef ?? null
  const agentRecord = useArchiveRun(agentRef)
  const agentPending = agentRef !== null && agentRecord.isPending
  const agentDetail = agentRecord.data?.pages[0]
  const agentGroups = agentDetail?.warningGroups
  const agentReason = agentDetail?.task?.reason

  const decided = useMemo(() => {
    const alerts: Decided[] = []
    const openBackup = {
      label: t('home.alerts.openBackup'),
      to: spaceBackupPath(space),
    }
    const openSecurity = { label: t('home.alerts.openSecurity'), to: SECURITY }
    const openSchedule = { label: t('home.alerts.openSchedule'), to: SCHEDULE }

    // Decided on every space, shown only on browsing's, so that a close is
    // forgotten only when the problem is gone, not when the space changes.
    const discovery = browserDiscoveryState(
      snapshot.browserDiscoveryIssue,
      snapshot.browserProfiles.length,
    )
    // Browsers the system refuses: a chosen profile, or a folder whose
    // profiles couldn't even be listed. One left out on purpose isn't named.
    const refused = refusedBrowsers(sourceList(snapshot, undefined), {
      chosenOnly: true,
    })
    const mac = isMacOsHost()
    const refusedAlert = discovery === 'full-disk-access' || refused.length > 0
    if (refusedAlert) {
      const key = mac ? 'fullDiskAccess' : 'browsersDenied'
      alerts.push({
        id: 'discovery:refused',
        occurrence: [...refused].sort().join('\n'),
        browsingOnly: true,
        tone: 'warning',
        title:
          mac && refused.length === 0
            ? t('home.alerts.fullDiskAccess.titleUnnamed')
            : t(`home.alerts.${key}.title`, {
                browsers: format.list(refused),
              }),
        detail: t(`home.alerts.${key}.detail`),
        // The fix is in System Settings; Backup only says the same again.
        action: mac
          ? {
              label: t('home.alerts.openFullDiskAccess'),
              run: () =>
                void openFullDiskAccess(t('home.alerts.openSettingsFailed')),
            }
          : openBackup,
      })
    }
    if (discovery === 'discovery-error') {
      alerts.push({
        id: 'discovery:discovery-error',
        occurrence: '',
        browsingOnly: true,
        tone: 'warning',
        title: t('home.alerts.discoveryError.title'),
        detail: t('home.alerts.discoveryError.detail'),
        action: openBackup,
      })
    }

    const lastSuccess = schedule.data?.lastScheduledSuccessByKind ?? {}
    const named = (reasons: string[]) =>
      [
        ...reasons.slice(0, NAMED_REASONS),
        ...(reasons.length > NAMED_REASONS
          ? [
              t('home.alerts.moreReasons', {
                count: reasons.length - NAMED_REASONS,
              }),
            ]
          : []),
      ].join(t('agentTasks.finished.sentenceJoin'))
    for (const issue of schedule.data?.issues ?? []) {
      // Dismissible issues describe what this platform can't check (Linux
      // has no install-status detection), not something gone wrong.
      if (issue.severity === 'info' || issue.dismissible) continue
      // One that belongs to a kind of data names it; each kind can have
      // the same problem at once.
      const text = scheduleIssueText(t, issue)
      // An automatic backup that ran and missed something says what, from
      // its run, and opens it; other problems are the scheduler's own.
      const ran =
        issue.code === 'latest-attempt-incomplete' ||
        issue.code === 'latest-attempt-failed'
      const run = !ran
        ? null
        : issue.kind === 'browsing'
          ? browsingRun
          : issue.kind === 'agent-history'
            ? agentRun
            : null
      let reasons: string[] = []
      // What it missed, the same in every language and from run to run.
      let missedKeys: string[] = []
      let pending = false
      let saidByRefused = false
      if (run && issue.kind === 'browsing') {
        pending = browsingPending
        const missed = browsingWarnings.filter((entry) => entry.missed)
        // Only browsers the system refuses: the alert about them says it
        // and opens the fix.
        saidByRefused =
          refusedAlert &&
          browsingError === null &&
          missed.length > 0 &&
          missed.every((entry) => entry.action === 'full-disk-access')
        reasons = unfinishedReasons(browsingWarnings, browsingError)
        missedKeys = missed.map(
          (entry) => `${entry.code}:${entry.profileId ?? ''}`,
        )
      } else if (run && issue.kind === 'agent-history') {
        pending = agentPending
        const groups = agentGroups ?? []
        const stopped = taskReasonText(t, agentReason)
        reasons = [
          ...(stopped && groups.length === 0 ? [stopped] : []),
          ...groups.map((group) => {
            const said = warningText(t, group, true)
            const line = group.tool
              ? t('agentTasks.warnings.tool', {
                  tool: t(toolName(group.tool)),
                  text: said,
                })
              : said
            return t('home.alerts.reasonCount', {
              reason: line,
              count: wireNumber(group.count),
            })
          }),
        ]
        missedKeys = groups.map((group) => `${group.code}:${group.tool ?? ''}`)
      }
      const since =
        (issue.kind
          ? lastSuccess[issue.kind]
          : schedule.data?.lastScheduledSuccessAt) ?? ''
      const reasonCode = run?.result.reasonCode
      alerts.push({
        id: `schedule:${issue.kind ?? 'all'}:${issue.code}`,
        // The next backup meeting the same problem is the one already
        // closed: keyed by the attempt, a close would last only an hour.
        // One that misses something else, or comes after a backup that
        // finished, says something new: a line for each.
        occurrence: !BACKUP_PROBLEMS.has(issue.code)
          ? ''
          : [
              `since:${since}`,
              ...(reasonCode ? [`reason:${reasonCode}`] : []),
              ...missedKeys.sort(),
            ].join('\n'),
        pending,
        saidByRefused,
        tone: issue.severity === 'error' ? 'error' : 'warning',
        title: text.title ?? t('home.alerts.scheduleFallback'),
        detail:
          reasons.length > 0
            ? named(reasons)
            : (text.consequence ?? text.detail ?? ''),
        action: run?.link
          ? { label: t('home.alerts.openRun'), to: run.link }
          : openSchedule,
      })
    }

    const { config, keyringStatus: keyring } = snapshot
    if (snapshot.archiveStatus.encrypted) {
      if (config.rememberDatabaseKeyInKeyring && !keyring.available) {
        // The system's keychain is missing; nothing in Security brings it back.
        alerts.push({
          id: 'keychain:unavailable',
          occurrence: '',
          tone: 'warning',
          title: t('home.alerts.keychainUnavailable.title'),
          detail: t('home.alerts.keychainUnavailable.detail'),
        })
      } else if (config.rememberDatabaseKeyInKeyring && !keyring.storedSecret) {
        alerts.push({
          id: 'keychain:missing',
          occurrence: '',
          tone: 'warning',
          title: t('home.alerts.keyMissing.title'),
          detail: t('home.alerts.keyMissing.detail'),
          action: openSecurity,
        })
      } else if (!keyring.storedSecret && !config.passwordKeptElsewhere) {
        // Nowhere but in the user's memory. Without a keychain the switch in
        // Security is off for good, so only keeping it elsewhere is left.
        alerts.push({
          id: 'password:risk',
          // With a keychain it offers one; without, it says to write it down.
          occurrence: keyring.available ? 'keychain' : 'no-keychain',
          tone: 'warning',
          title: t('home.alerts.passwordRisk.title'),
          detail: keyring.available
            ? t('home.alerts.passwordRisk.detail')
            : t('home.alerts.passwordRisk.noKeychain'),
          action: keyring.available
            ? { label: t('home.alerts.passwordRisk.keep'), to: SECURITY }
            : undefined,
          dismiss: {
            label: t('home.alerts.passwordRisk.dismiss'),
            run: () =>
              saveConfig((next) => ({ ...next, passwordKeptElsewhere: true })),
          },
        })
      }
    }
    return alerts
  }, [
    t,
    format,
    snapshot,
    schedule.data,
    saveConfig,
    space,
    browsingRun,
    browsingPending,
    browsingWarnings,
    browsingError,
    agentRun,
    agentPending,
    agentGroups,
    agentReason,
  ])

  // Until the scheduler's status is in, its problems aren't known to be gone.
  const known = schedule.data !== undefined
  useEffect(() => {
    if (!known) return
    const live = new Set(decided.map((alert) => SLOT + alert.id))
    for (const slot of Object.keys(closed))
      if (closesBackupProblem(slot)) live.add(slot)
    forgetClosedNotices(SLOT, live)
  }, [known, decided, closed])

  return useMemo(
    () =>
      decided
        .filter(
          (alert) =>
            !alert.pending &&
            !(alert.browsingOnly && space !== 'browsing') &&
            !(alert.saidByRefused && space === 'browsing') &&
            !closedCovers(closed[SLOT + alert.id], alert.occurrence),
        )
        .map(({ occurrence, ...alert }) => ({
          ...alert,
          close: () => closeNotice(SLOT + alert.id, occurrence),
        })),
    [decided, closed, space],
  )
}
