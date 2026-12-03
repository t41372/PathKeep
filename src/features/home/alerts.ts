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
 * automatic-backup card is, whichever space shows it.
 *
 * Responsible for: deciding which alerts apply, from the snapshot and the
 * scheduler's status. Not responsible for: rendering (`alerts-list.tsx`) or
 * the fixes themselves, which live in Backup and Settings.
 */
import { useMemo } from 'react'
import { scheduleIssueText } from '@/features/backup/schedule-copy'
import { refusedBrowsers, sourceList } from '@/features/backup/source-list'
import { useFormat, useI18n } from '@/lib/i18n'
import { browserDiscoveryState } from '@/lib/platform-guidance'
import { useSaveConfig, useSnapshot } from '@/lib/queries/app'
import { isMacOsHost } from '@/lib/runtime'
import { spaceBackupPath, type SpaceWithPagesId } from '@/lib/spaces'
import { useScheduleStatus } from '@/lib/queries/schedule'

export interface HomeAlert {
  /** Stable across renders: the issue code or the alert's kind. */
  id: string
  tone: 'error' | 'warning'
  title: string
  detail: string
  /** Where it is fixed; none when nothing in PathKeep can fix it. */
  action?: { label: string; to: string }
  /** For a risk the user may accept: hides the alert for good. */
  dismiss?: { label: string; run: () => void }
}

const SECURITY = '/settings/security'
const SCHEDULE = '/settings/background'

export function useHomeAlerts(
  space: SpaceWithPagesId = 'browsing',
): HomeAlert[] {
  const { t } = useI18n()
  const format = useFormat()
  const snapshot = useSnapshot()
  const schedule = useScheduleStatus()
  const { mutate: saveConfig } = useSaveConfig()

  return useMemo(() => {
    const alerts: HomeAlert[] = []
    const openBackup = {
      label: t('home.alerts.openBackup'),
      to: spaceBackupPath(space),
    }
    const openSecurity = { label: t('home.alerts.openSecurity'), to: SECURITY }
    const openSchedule = { label: t('home.alerts.openSchedule'), to: SCHEDULE }

    for (const issue of schedule.data?.issues ?? []) {
      // Dismissible issues describe what this platform can't check (Linux
      // has no install-status detection), not something gone wrong.
      if (issue.severity === 'info' || issue.dismissible) continue
      // One that belongs to a kind of data names it; each kind can have
      // the same problem at once.
      const text = scheduleIssueText(t, issue)
      alerts.push({
        id: `schedule:${issue.kind ?? 'all'}:${issue.code}`,
        tone: issue.severity === 'error' ? 'error' : 'warning',
        title: text.title ?? t('home.alerts.scheduleFallback'),
        detail: text.consequence ?? text.detail ?? '',
        action: openSchedule,
      })
    }

    const discovery =
      space === 'browsing'
        ? browserDiscoveryState(
            snapshot.browserDiscoveryIssue,
            snapshot.browserProfiles.length,
          )
        : null
    // Browsers the system refuses: a chosen profile, or a folder whose
    // profiles couldn't even be listed. One left out on purpose isn't named.
    const refused =
      space === 'browsing'
        ? refusedBrowsers(sourceList(snapshot, undefined), { chosenOnly: true })
        : []
    if (discovery === 'full-disk-access' || refused.length > 0) {
      const mac = isMacOsHost()
      const key = mac ? 'fullDiskAccess' : 'browsersDenied'
      alerts.push({
        id: 'discovery:refused',
        tone: 'warning',
        title:
          mac && refused.length === 0
            ? t('home.alerts.fullDiskAccess.titleUnnamed')
            : t(`home.alerts.${key}.title`, {
                browsers: format.list(refused),
              }),
        detail: t(`home.alerts.${key}.detail`),
        action: openBackup,
      })
    }
    if (discovery === 'discovery-error') {
      alerts.push({
        id: 'discovery:discovery-error',
        tone: 'warning',
        title: t('home.alerts.discoveryError.title'),
        detail: t('home.alerts.discoveryError.detail'),
        action: openBackup,
      })
    }

    const { config, keyringStatus: keyring } = snapshot
    if (snapshot.archiveStatus.encrypted) {
      if (config.rememberDatabaseKeyInKeyring && !keyring.available) {
        // The system's keychain is missing; nothing in Security brings it back.
        alerts.push({
          id: 'keychain:unavailable',
          tone: 'warning',
          title: t('home.alerts.keychainUnavailable.title'),
          detail: t('home.alerts.keychainUnavailable.detail'),
        })
      } else if (config.rememberDatabaseKeyInKeyring && !keyring.storedSecret) {
        alerts.push({
          id: 'keychain:missing',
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
  }, [t, format, snapshot, schedule.data, saveConfig, space])
}
