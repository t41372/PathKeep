/**
 * Sources: every browser profile PathKeep discovered, and every saved choice
 * it didn't find this time, with a switch to include it in backups. Also
 * where browsers the system refuses, or a failed scan, are explained.
 *
 * Profiles are grouped by browser (the user's choice, 2026-10-12): a browser
 * with one profile is one row; one with several has a row of its own (how
 * many, their visits, how many are backed up, the worst status) over its
 * profiles, closed when there are more than three and none has a problem.
 * Profiles found with no history file that aren't chosen are gathered at the
 * end, closed.
 *
 * A chosen profile that isn't here any more stays under its browser by its
 * last known name and can be switched off, not on; one PathKeep may not read
 * says so (macOS: Full Disk Access; elsewhere: the folder). A folder of a
 * browser the scan couldn't read, that no row explains, is one quiet line
 * under that browser. Every browser the system refuses is named in one notice
 * at the top, with the way to allow it: on macOS Full Disk Access lifts the
 * refusal for all of them at once. Which rows and lines there are is decided in
 * `source-list.ts`; nothing here changes the saved choice except a switch.
 *
 * Switching off the last browser while browsing history is the only kind
 * on is refused by the backend; that is said in plain words.
 *
 * Not responsible for running backups (see `app/backup-runner`).
 */
import { useMutation, useQueryClient } from '@tanstack/react-query'
import {
  ChevronRight,
  ScanSearch,
  ShieldAlert,
  TriangleAlert,
} from 'lucide-react'
import { useMemo, useState } from 'react'
import { toast } from 'sonner'
import { CloseNotice } from '@/components/app/close-notice'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { Switch } from '@/components/ui/switch'
import { useSourceStats } from '@/features/home/queries'
import { appClient } from '@/lib/backend-client/app'
import type { SourceStats } from '@/lib/backend-client/sources'
import { BrowserIcon } from '@/lib/browser-icons'
import { cn } from '@/lib/cn'
import { useClosedNotice } from '@/lib/closed-notices'
import { dataKindsErrorCode } from '@/lib/backend-client/data-kinds'
import { describeError } from '@/lib/errors'
import { useFormat, useI18n, type Translator } from '@/lib/i18n'
import { browserDiscoveryState } from '@/lib/platform-guidance'
import { queryKeys } from '@/lib/query'
import { useSaveConfig, useSnapshot } from '@/lib/queries/app'
import { isMacOsHost } from '@/lib/runtime'
import type { BrowserDiscoveryIssue } from '@/lib/types'
import { openFullDiskAccess } from './full-disk-access'
import {
  refusedBrowsers,
  sourceList,
  type BrowserSources,
  type SourceItem,
  type SourceStatus,
} from './source-list'

/** Which status a group shows: its worst. Two and up is a problem that opens it. */
const statusRank: Record<SourceStatus, number> = {
  needsPermission: 4,
  notFound: 3,
  unchecked: 2,
  paused: 1,
  ok: 0,
}

const statusStyle: Record<SourceStatus, string> = {
  ok: 'bg-green/12 text-green',
  needsPermission: 'bg-brand-soft text-brand',
  unchecked: 'bg-brand-soft text-brand',
  paused: 'bg-muted text-muted-foreground',
  notFound: 'bg-muted text-muted-foreground',
}

/** A gone profile can be switched off, never on: there is nothing to back up. */
const switchable = (item: SourceItem) =>
  item.selected || item.status !== 'notFound'

function useRescan() {
  const client = useQueryClient()
  const { t } = useI18n()
  return useMutation({
    mutationFn: appClient.getSnapshot,
    onSuccess: (snapshot) => {
      client.setQueryData(queryKeys.snapshot, snapshot)
      toast.success(
        t('backup.sources.rescanDone', {
          count: snapshot.browserProfiles.length,
        }),
      )
    },
    onError: (error) =>
      toast.error(t('backup.sources.rescanFailed'), {
        description: describeError(error, 'app_snapshot'),
      }),
  })
}

/** The line under a row's name when its status needs saying. */
function detailOf(
  t: Translator,
  item: SourceItem,
  mac: boolean,
): string | null {
  switch (item.status) {
    case 'notFound':
      // Unchosen ones sit in the group whose hint says it.
      return item.selected ? t('backup.sources.detail.notFound') : null
    case 'needsPermission':
      if (mac) return t('backup.sources.detail.fullDiskAccess')
      return item.folder
        ? t('backup.sources.detail.denied', { folder: item.folder })
        : t('backup.sources.detail.deniedNoFolder')
    case 'unchecked':
      return t('backup.sources.detail.unchecked')
    default:
      return null
  }
}

/** Folders of a browser the scan couldn't read, one quiet line each. */
function IssueLines({
  issues,
  className,
}: {
  issues: BrowserDiscoveryIssue[]
  className: string
}) {
  const { t } = useI18n()
  if (issues.length === 0) return null
  return (
    <ul
      className={cn(
        'flex flex-col gap-1 pr-5 pb-3 text-xs text-muted-foreground',
        className,
      )}
    >
      {issues.map((issue) => (
        <li
          key={`${issue.code}:${issue.rootPath}:${issue.profileId ?? ''}`}
          className="[overflow-wrap:anywhere]"
        >
          {t(
            issue.code === 'source-permission-denied'
              ? 'backup.sources.issue.denied'
              : 'backup.sources.issue.unreadable',
            { folder: issue.rootPath },
          )}
        </li>
      ))}
    </ul>
  )
}

function SourceRow({
  item,
  stat,
  statsState,
  busy,
  onToggle,
  nested = false,
  issues = [],
}: {
  item: SourceItem
  stat: SourceStats | undefined
  statsState: 'loading' | 'ready' | 'failed'
  busy: boolean
  onToggle: (next: boolean) => void
  /** Under its browser's row: the profile's name leads and the icon is left out. */
  nested?: boolean
  /** Its browser's unexplained folders, for a browser shown as this one row. */
  issues?: BrowserDiscoveryIssue[]
}) {
  const { t } = useI18n()
  const format = useFormat()
  const { status } = item
  const name = `${item.browserName} ${item.profileName}`
  const detail = detailOf(t, item, isMacOsHost())

  return (
    <li className="border-t first:border-t-0">
      <div
        className={cn(
          'flex items-center gap-3.5 py-3 pr-5',
          nested ? 'pl-[68px]' : 'pl-5',
        )}
      >
        {!nested && (
          <BrowserIcon
            browserName={item.browserName}
            className="size-7"
            decorative
          />
        )}
        <div className="flex min-w-0 flex-1 flex-col">
          <span className="truncate text-sm font-medium">
            {nested ? item.profileName : item.browserName}
          </span>
          {!nested && (
            <span className="truncate text-xs text-muted-foreground">
              {item.profileName}
            </span>
          )}
          {detail && (
            <span className="text-xs text-muted-foreground [overflow-wrap:anywhere]">
              {detail}
            </span>
          )}
        </div>
        <div className="hidden min-w-24 flex-col items-end text-right sm:flex">
          {statsState === 'loading' ? (
            <Skeleton className="h-3.5 w-16" />
          ) : stat ? (
            <>
              <span className="font-mono text-[13px] text-muted-foreground tabular">
                {format.number(stat.visitCount)}
              </span>
              <span className="text-xs text-muted-foreground">
                {stat.lastVisitAt
                  ? t('backup.sources.lastVisit', {
                      ago: format.relative(stat.lastVisitAt),
                    })
                  : t('backup.sources.noVisits')}
              </span>
            </>
          ) : (
            <span
              className="text-muted-foreground"
              title={
                statsState === 'failed'
                  ? t('backup.sources.statsFailed')
                  : undefined
              }
            >
              —
            </span>
          )}
        </div>
        <Badge
          variant="secondary"
          className={cn(
            'min-w-[76px] justify-center rounded-md border-0 font-normal',
            statusStyle[status],
          )}
        >
          {status === 'needsPermission' && <ShieldAlert />}
          {t(`backup.sources.status.${status}`)}
        </Badge>
        <Switch
          checked={item.selected}
          disabled={busy || !switchable(item)}
          onCheckedChange={onToggle}
          aria-label={t('backup.sources.toggle', { name })}
        />
      </div>
      {!nested && <IssueLines issues={issues} className="-mt-1.5 pl-[62px]" />}
    </li>
  )
}

interface RowProps {
  statById: Map<string, SourceStats>
  statsState: 'loading' | 'ready' | 'failed'
  busy: boolean
  onToggle: (profileId: string, next: boolean) => void
}

/**
 * One browser's profiles under a row that sums them up; `missing` gathers the
 * unchosen profiles with no history file instead.
 */
function ProfileGroup({
  label,
  browserName,
  items,
  missing = false,
  hint,
  issues = [],
  rows,
}: {
  label: string
  /** For the icon; `null` for the profiles without history. */
  browserName: string | null
  items: SourceItem[]
  missing?: boolean
  hint?: string
  issues?: BrowserDiscoveryIssue[]
  rows: RowProps
}) {
  const { t } = useI18n()
  const format = useFormat()
  const worst = items
    .map((item) => item.status)
    .reduce((a, b) => (statusRank[b] > statusRank[a] ? b : a))
  const [open, setOpen] = useState(
    !missing && (items.length <= 3 || statusRank[worst] >= 2),
  )
  const on = items.filter(
    (item) => item.selected && item.status !== 'notFound',
  ).length
  const visits = items.reduce(
    (sum, item) => sum + (rows.statById.get(item.profileId)?.visitCount ?? 0),
    0,
  )
  const listId = `sources-${label.replace(/\W+/g, '-')}`
  return (
    <li className="border-t first:border-t-0">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={listId}
        aria-label={t(
          open ? 'backup.sources.group.hide' : 'backup.sources.group.show',
          {
            browser: label,
          },
        )}
        onClick={() => setOpen((value) => !value)}
        className="flex w-full items-center gap-3.5 px-5 py-3 text-left transition-colors hover:bg-muted/50"
      >
        <ChevronRight
          className={cn(
            'size-4 shrink-0 text-muted-foreground transition-transform duration-150',
            open && 'rotate-90',
          )}
          aria-hidden
        />
        {browserName && (
          <BrowserIcon
            browserName={browserName}
            className="size-7"
            decorative
          />
        )}
        <div className="flex min-w-0 flex-1 flex-col">
          <span className="truncate text-sm font-medium">{label}</span>
          <span className="truncate text-xs text-muted-foreground">
            {missing
              ? hint
              : t('backup.sources.group.profiles', { count: items.length })}
          </span>
        </div>
        {!missing && (
          <>
            <span className="hidden min-w-24 text-right font-mono text-[13px] text-muted-foreground tabular sm:block">
              {rows.statsState === 'ready' ? format.number(visits) : '—'}
            </span>
            <span className="text-xs text-muted-foreground">
              {t('backup.sources.group.on', { on, total: items.length })}
            </span>
            <Badge
              variant="secondary"
              className={cn(
                'min-w-[76px] justify-center rounded-md border-0 font-normal',
                statusStyle[worst],
              )}
            >
              {worst === 'needsPermission' && <ShieldAlert />}
              {t(`backup.sources.status.${worst}`)}
            </Badge>
          </>
        )}
      </button>
      <IssueLines issues={issues} className="-mt-1.5 pl-[68px]" />
      {open && (
        <ul id={listId} className="border-t">
          {items.map((item) => (
            <SourceRow
              key={item.profileId}
              item={item}
              stat={rows.statById.get(item.profileId)}
              statsState={rows.statsState}
              busy={rows.busy}
              onToggle={(next) => rows.onToggle(item.profileId, next)}
              nested={!missing}
            />
          ))}
        </ul>
      )}
    </li>
  )
}

/** A browser with no profile to list, only folders the scan couldn't read. */
function UnreadBrowser({ browser }: { browser: BrowserSources }) {
  return (
    <li className="border-t first:border-t-0">
      <div className="flex items-center gap-3.5 px-5 pt-3 pb-1.5">
        <BrowserIcon
          browserName={browser.browserName}
          className="size-7"
          decorative
        />
        <span className="truncate text-sm font-medium">
          {browser.browserName}
        </span>
      </div>
      <IssueLines issues={browser.issues} className="pl-[62px]" />
    </li>
  )
}

/**
 * Names every browser the system refuses, with the way to allow them: on
 * macOS one switch (Full Disk Access) for all; elsewhere the folders, named in
 * the lines under each browser. With no names (macOS refused the scan itself),
 * it speaks of the browsers in general.
 */
function AccessNotice({
  browsers,
  onClose,
}: {
  browsers: string[]
  onClose: () => void
}) {
  const { t } = useI18n()
  const format = useFormat()
  const rescan = useRescan()
  const mac = isMacOsHost()
  const key = mac ? 'fullDiskAccess' : 'denied'
  const title =
    mac && browsers.length === 0
      ? t('backup.sources.notice.fullDiskAccess.titleUnnamed')
      : t(`backup.sources.notice.${key}.title`, {
          browsers: format.list(browsers),
        })
  return (
    <div className="flex items-start gap-3 border-t px-5 py-4 first:border-t-0">
      <ShieldAlert className="mt-0.5 size-4 shrink-0 text-brand" />
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="text-sm font-medium">{title}</span>
        <span className="text-[13px] text-muted-foreground">
          {t(`backup.sources.notice.${key}.body`)}
        </span>
      </div>
      {mac && (
        <Button
          size="sm"
          variant="outline"
          onClick={() =>
            void openFullDiskAccess(t('backup.sources.grantFailed'))
          }
        >
          {t('backup.sources.grant')}
        </Button>
      )}
      <Button
        size="sm"
        variant="ghost"
        disabled={rescan.isPending}
        onClick={() => rescan.mutate()}
      >
        {mac ? t('backup.sources.checkAgain') : t('backup.sources.rescan')}
      </Button>
      <CloseNotice title={title} onClose={onClose} className="mt-1" />
    </div>
  )
}

function DiscoveryNotice({
  kind,
  onClose,
}: {
  kind: 'discovery-error' | 'empty'
  /** The failed scan's notice can be put away; the empty list can't. */
  onClose?: () => void
}) {
  const { t } = useI18n()
  const rescan = useRescan()
  const key = kind === 'empty' ? 'empty' : 'error'
  const Icon = kind === 'empty' ? ScanSearch : TriangleAlert
  return (
    <div className="flex items-start gap-3 border-t px-5 py-4 first:border-t-0">
      <Icon
        className={cn(
          'mt-0.5 size-4 shrink-0',
          kind === 'empty' ? 'text-muted-foreground' : 'text-brand',
        )}
      />
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="text-sm font-medium">
          {t(`backup.sources.notice.${key}.title`)}
        </span>
        <span className="text-[13px] text-muted-foreground">
          {t(`backup.sources.notice.${key}.body`)}
        </span>
      </div>
      <Button
        size="sm"
        variant="ghost"
        disabled={rescan.isPending}
        onClick={() => rescan.mutate()}
      >
        {t('backup.sources.rescan')}
      </Button>
      {onClose && (
        <CloseNotice
          title={t(`backup.sources.notice.${key}.title`)}
          onClose={onClose}
          className="mt-1"
        />
      )}
    </div>
  )
}

export function SourcesCard() {
  const { t } = useI18n()
  const snapshot = useSnapshot()
  const stats = useSourceStats()
  const save = useSaveConfig()
  const rescan = useRescan()
  const statById = new Map(
    (stats.data ?? []).map((stat) => [stat.profileId, stat]),
  )
  const statsState = stats.isPending
    ? 'loading'
    : stats.isError
      ? 'failed'
      : 'ready'
  const discovery = browserDiscoveryState(
    snapshot.browserDiscoveryIssue,
    snapshot.browserProfiles.length,
  )

  const list = useMemo(
    () => sourceList(snapshot, stats.data),
    [snapshot, stats.data],
  )
  const { browsers, withoutHistory } = list
  const refused = useMemo(() => refusedBrowsers(list), [list])
  const showAccess = discovery === 'full-disk-access' || refused.length > 0
  // Closed, each stays away while it names the same browsers or the same
  // failure; the snapshot is always loaded here, so "gone" is known.
  const access = useClosedNotice(
    'backup:access',
    showAccess ? [...refused].sort().join('\n') : null,
  )
  const scanFailed = useClosedNotice(
    'backup:discovery-error',
    discovery === 'discovery-error' ? '' : null,
  )
  const rows: RowProps = {
    statById,
    statsState,
    busy: save.isPending,
    onToggle: (profileId, next) => toggle(profileId, next),
  }

  function toggle(profileId: string, next: boolean) {
    save.mutate(
      (config) => ({
        ...config,
        selectedProfileIds: next
          ? [...new Set([...config.selectedProfileIds, profileId])]
          : config.selectedProfileIds.filter((id) => id !== profileId),
      }),
      {
        onError: (error) =>
          // The last browser of the only kind on: the backend keeps it.
          dataKindsErrorCode(error) === 'source-selection-empty'
            ? toast.error(t('backup.sources.lastProfile'))
            : toast.error(t('backup.sources.saveFailed'), {
                description: describeError(error, 'save_config'),
              }),
      },
    )
  }

  return (
    <section className="overflow-hidden rounded-xl border bg-card shadow-card">
      <header className="flex items-center justify-between px-5 py-3.5">
        <h2 className="text-sm font-semibold">{t('backup.sources.title')}</h2>
        <Button
          size="sm"
          variant="outline"
          disabled={rescan.isPending}
          onClick={() => rescan.mutate()}
        >
          <ScanSearch className={cn(rescan.isPending && 'animate-pulse')} />
          {t('backup.sources.rescan')}
        </Button>
      </header>
      <ul className="border-t">
        {showAccess && !access.closed && (
          <AccessNotice browsers={refused} onClose={access.close} />
        )}
        {discovery === 'discovery-error' && !scanFailed.closed && (
          <DiscoveryNotice kind="discovery-error" onClose={scanFailed.close} />
        )}
        {discovery === 'empty' && refused.length === 0 && (
          <DiscoveryNotice kind="empty" />
        )}
        {browsers.map((browser) =>
          browser.items.length === 0 ? (
            <UnreadBrowser key={browser.browserName} browser={browser} />
          ) : browser.items.length === 1 ? (
            <SourceRow
              key={browser.items[0].profileId}
              item={browser.items[0]}
              stat={statById.get(browser.items[0].profileId)}
              statsState={statsState}
              busy={save.isPending}
              onToggle={(next) => toggle(browser.items[0].profileId, next)}
              issues={browser.issues}
            />
          ) : (
            <ProfileGroup
              key={browser.browserName}
              label={browser.browserName}
              browserName={browser.browserName}
              items={browser.items}
              issues={browser.issues}
              rows={rows}
            />
          ),
        )}
        {withoutHistory.length > 0 && (
          <ProfileGroup
            label={t('backup.sources.group.notFound', {
              count: withoutHistory.length,
            })}
            browserName={null}
            items={withoutHistory}
            missing
            hint={t('backup.sources.group.notFoundHint')}
            rows={rows}
          />
        )}
      </ul>
    </section>
  )
}
