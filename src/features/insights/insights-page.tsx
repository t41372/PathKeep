/**
 * Insights: deterministic statistics over a chosen scope, computed locally
 * from the archive, plus optional search groups from saved vectors. Grouped
 * by the questions people ask of their history: how much and where, when,
 * what they search for, and what they keep coming back to. Every card links
 * into a drill-in (day, site, search, page), and the drill-ins link onward to
 * History.
 *
 * Opening the page reads two batches (`overview.ts`) rather than one request
 * per deterministic card; the optional search-group card reads its own
 * snapshots.
 */
import type { ReactNode } from 'react'
import { FluidPage } from '@/components/app/fluid-page'
import { PageHeader } from '@/components/app/section-card'
import { useI18n } from '@/lib/i18n'
import { BandsProvider } from './bands'
import {
  DailyActivityCard,
  KpiRow,
  RhythmCard,
  SearchesAndRefindCard,
  TopSitesCard,
} from './insights-cards'
import { SearchGroupsCard } from './search-groups-card'
import { useSearchGroups } from './queries'
import { ComparedPagesCard } from './compare-card'
import { ActivityMixCard } from './mix-card'
import { NewSitesCard } from './new-sites-card'
import { useOverviewBands } from './overview'
import { PathsCard } from './paths-card'
import {
  BreadthCard,
  BrowsersCard,
  HabitsCard,
  ThreadsCard,
} from './pattern-cards'
import { useScope } from './range'
import { ScopeControls } from './scope-controls'
import { ZoneNotice } from './zone-notice'
import {
  SearchEnginesCard,
  SearchLandingsCard,
  SearchOutcomesCard,
  SearchTriesCard,
  SearchWordsCard,
} from './search-cards'

/** Two cards side by side, the first one wider. */
function Pair({ children }: { children: ReactNode }) {
  return (
    <div className="grid grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)] gap-4">
      {children}
    </div>
  )
}

/** Four cards: two by two, or in one row where the page is wide enough. */
function Four({ children }: { children: ReactNode }) {
  return (
    <div className="grid grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)] gap-4 @min-[1720px]/page:grid-cols-4">
      {children}
    </div>
  )
}

/** Cards that share one column, and get a column each on a very wide page. */
const STACK = 'flex min-w-0 flex-col gap-4 @min-[1720px]/page:contents'

function Heading({ children }: { children: ReactNode }) {
  return <h2 className="mt-3 text-[15px] font-semibold">{children}</h2>
}

export default function InsightsPage() {
  const { t } = useI18n()
  const [scope] = useScope()
  const bands = useOverviewBands(scope)
  const searchGroups = useSearchGroups(scope)

  return (
    <BandsProvider value={bands}>
      <FluidPage>
        <PageHeader
          title={t('insights.title')}
          subtitle={t('insights.subtitle')}
          actions={<ScopeControls />}
        />
        <ZoneNotice />
        <KpiRow scope={scope} />
        <div className="grid grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)] gap-4 @min-[1720px]/page:grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)_minmax(0,1fr)]">
          <div className={STACK}>
            <DailyActivityCard scope={scope} />
            <ActivityMixCard scope={scope} />
          </div>
          <TopSitesCard scope={scope} />
        </div>
        <Heading>{t('insights.sections.time')}</Heading>
        {/* The rhythm grid has a width of its own; the bars take the rest. */}
        <div className="grid grid-cols-[560px_minmax(0,1fr)] gap-4 @min-[1720px]/page:grid-cols-2">
          <RhythmCard scope={scope} />
          <NewSitesCard scope={scope} />
        </div>
        <Heading>{t('insights.sections.searching')}</Heading>
        {searchGroups.visible ? (
          <div className="grid grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)] gap-4 @min-[1720px]/page:grid-cols-3">
            <SearchGroupsCard scope={scope} query={searchGroups.query} />
            <SearchesAndRefindCard scope={scope} />
            <div className="col-span-2 grid grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)] gap-4 @min-[1720px]/page:col-span-1 @min-[1720px]/page:flex @min-[1720px]/page:flex-col @min-[1720px]/page:*:last:flex-1">
              <SearchEnginesCard scope={scope} />
              <SearchWordsCard scope={scope} />
            </div>
          </div>
        ) : (
          <Pair>
            <SearchesAndRefindCard scope={scope} />
            <div className="flex min-w-0 flex-col gap-4 *:last:flex-1">
              <SearchEnginesCard scope={scope} />
              <SearchWordsCard scope={scope} />
            </div>
          </Pair>
        )}
        <Four>
          <SearchOutcomesCard scope={scope} />
          <SearchTriesCard scope={scope} />
          <SearchLandingsCard scope={scope} />
          <ComparedPagesCard scope={scope} />
        </Four>
        <Heading>{t('insights.patterns')}</Heading>
        <Four>
          <ThreadsCard scope={scope} />
          <HabitsCard scope={scope} />
          <PathsCard scope={scope} />
          <div className="flex min-w-0 flex-col gap-4">
            <BreadthCard scope={scope} />
            <BrowsersCard scope={scope} />
          </div>
        </Four>
      </FluidPage>
    </BandsProvider>
  )
}
