/**
 * Home: a summary of the archive. Header with backup status, alerts when
 * something needs fixing, the card that offers to keep Agent conversations
 * while they are off, four stat cards, the 30-day trend, on-this-day, the
 * year heatmap, recurring topics and sources.
 */
import { Link } from 'react-router-dom'
import {
  BackupNowButton,
  BackupStatusPill,
} from '@/components/app/backup-button'
import { FluidPage } from '@/components/app/fluid-page'
import { PageHeader } from '@/components/app/section-card'
import { Skeleton } from '@/components/ui/skeleton'
import { cn } from '@/lib/cn'
import { useFormat, useI18n, type Translator } from '@/lib/i18n'
import { useDashboard, useSnapshot } from '@/lib/queries/app'
import { spacePath } from '@/lib/spaces'
import { AgentIntroCard } from '@/features/data-kinds/agent-intro-card'
import { HomeAlerts } from './alerts-list'
import {
  OnThisDayCard,
  SourcesCard,
  ThreadsCard,
  TrendCard,
  YearCard,
} from './home-cards'
import {
  dailySeries,
  noVisits,
  stillBuilding,
  useBrowserSummaries,
} from './home-data'
import { useThirtyDayTrend } from './queries'
import { historyPath, insightsPath } from '@/features/insights/links'
import { useInsightsZone } from '@/features/insights/zone'
import { todayIn } from '@/lib/time-zone'

function greeting(t: Translator, hour = new Date().getHours()) {
  if (hour < 5) return t('home.greetingEvening')
  if (hour < 12) return t('home.greetingMorning')
  if (hour < 18) return t('home.greetingAfternoon')
  return t('home.greetingEvening')
}

function timeSpan(t: Translator, earliest: string) {
  const start = new Date(earliest)
  const now = new Date()
  const months =
    (now.getFullYear() - start.getFullYear()) * 12 +
    now.getMonth() -
    start.getMonth()
  if (months >= 12) {
    return t('home.stats.spanYearsMonths', {
      years: Math.floor(months / 12),
      months: months % 12,
    })
  }
  if (months >= 1) return t('home.stats.spanMonths', { count: months })
  const days = Math.max(
    1,
    Math.round((now.getTime() - start.getTime()) / 86_400_000),
  )
  return t('home.stats.spanDays', { count: days })
}

function StatCard({
  to,
  label,
  value,
  sub,
  loading,
}: {
  to: string
  label: string
  value: string
  sub: string
  loading?: boolean
}) {
  return (
    <Link
      to={to}
      className="flex flex-col gap-1.5 rounded-xl border bg-card px-[18px] py-4 shadow-card transition-colors hover:bg-card/90 hover:no-underline"
    >
      <span className="text-[13px] text-muted-foreground">{label}</span>
      {loading ? (
        <Skeleton className="my-1 h-6 w-28" />
      ) : (
        <span className="text-2xl font-semibold tracking-[-0.02em] tabular">
          {value}
        </span>
      )}
      {loading ? (
        <Skeleton className="h-3.5 w-24" />
      ) : (
        <span className="text-xs text-muted-foreground">{sub}</span>
      )}
    </Link>
  )
}

function StatCards() {
  const { t } = useI18n()
  const format = useFormat()
  const snapshot = useSnapshot()
  const dashboard = useDashboard()
  const trend = useThirtyDayTrend()
  const browsers = useBrowserSummaries()
  const today = todayIn(useInsightsZone().shown)

  const data = dashboard.data
  const thisWeek = dailySeries(trend.data?.data.points ?? [], 7, today).reduce(
    (sum, day) => sum + day.visits,
    0,
  )
  const storage = data?.storage
  const archiveBytes = storage
    ? Object.values<number>({ ...storage }).reduce(
        (sum, value) => sum + value,
        0,
      )
    : null
  const active = browsers.list.filter((item) => item.selected).length
  const paused = browsers.list.length - active

  return (
    <div className="grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-3">
      <StatCard
        to={historyPath({})}
        label={t('home.stats.saved')}
        // A failed read is unknown, not an empty archive.
        value={data ? format.number(data.totalVisits) : '—'}
        sub={t('home.stats.savedSub', { count: thisWeek })}
        // "N new this week" comes from the trend; wait for both, and for its first build.
        loading={
          dashboard.isPending ||
          trend.isPending ||
          stillBuilding(trend.data, noVisits)
        }
      />
      <StatCard
        to={insightsPath()}
        label={t('home.stats.span')}
        value={data?.earliestVisitAt ? timeSpan(t, data.earliestVisitAt) : '—'}
        sub={
          data?.earliestVisitAt
            ? t('home.stats.spanSince', {
                date: format.date(data.earliestVisitAt, {
                  year: 'numeric',
                  month: 'long',
                }),
              })
            : ''
        }
        loading={dashboard.isPending}
      />
      <StatCard
        to="/settings/storage"
        label={t('home.stats.size')}
        value={archiveBytes === null ? '—' : format.bytes(archiveBytes)}
        sub={t(
          snapshot.archiveStatus.encrypted
            ? 'home.stats.encrypted'
            : 'home.stats.notEncrypted',
        )}
        loading={dashboard.isPending}
      />
      <StatCard
        to={spacePath('browsing', 'backup')}
        label={t('home.stats.sources')}
        value={t('home.stats.sourcesValue', { count: active })}
        sub={
          paused > 0
            ? t('home.stats.sourcesPaused', { count: paused })
            : t('home.stats.sourcesAllOn')
        }
      />
    </div>
  )
}

/**
 * The cards, in the columns the page has room for. The year calendar has a
 * width of its own (54 weeks at most), so from the width where a second
 * card fits beside it, it sets the first column:
 *
 *   narrow                 wide                 very wide
 *   trend   | this day     trend  | topics      trend | topics | this day
 *   year ────────────      year   | this day    year  |   ┊    | sources
 *   topics  | sources      sources ────────
 */
function Cards() {
  const cell = 'flex min-w-0 flex-col *:flex-1'
  return (
    <div className="grid grid-cols-[minmax(0,1.6fr)_minmax(0,1fr)] gap-4 @min-[1220px]/page:grid-cols-[904px_minmax(0,1fr)] @min-[1720px]/page:grid-cols-[904px_minmax(0,1fr)_minmax(0,1fr)]">
      <div className={cell}>
        <TrendCard />
      </div>
      <div
        className={cn(
          cell,
          '@min-[1220px]/page:col-start-2 @min-[1220px]/page:row-start-2',
          '@min-[1720px]/page:col-start-3 @min-[1720px]/page:row-start-1',
        )}
      >
        <OnThisDayCard />
      </div>
      <div
        className={cn(
          cell,
          'col-span-2 @min-[1220px]/page:col-span-1 @min-[1220px]/page:row-start-2',
        )}
      >
        <YearCard />
      </div>
      <div
        className={cn(
          cell,
          '@min-[1220px]/page:col-start-2 @min-[1220px]/page:row-start-1',
          '@min-[1720px]/page:row-span-2',
        )}
      >
        <ThreadsCard />
      </div>
      <div
        className={cn(
          cell,
          '@min-[1220px]/page:col-span-2',
          '@min-[1720px]/page:col-span-1 @min-[1720px]/page:col-start-3',
        )}
      >
        <SourcesCard />
      </div>
    </div>
  )
}

export default function HomePage() {
  const { t } = useI18n()
  const format = useFormat()

  return (
    <FluidPage>
      <PageHeader
        eyebrow={format.weekdayDate(new Date())}
        title={t('home.title', { greeting: greeting(t) })}
        actions={
          <>
            <BackupStatusPill />
            <BackupNowButton />
          </>
        }
      />
      <HomeAlerts />
      <AgentIntroCard />
      <StatCards />
      <Cards />
    </FluidPage>
  )
}
