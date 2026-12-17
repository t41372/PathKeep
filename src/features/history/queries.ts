/**
 * Data for the History screen. Everything derived from archive contents sits
 * under `queryKeys.archiveData` so a backup or import refreshes it; stars and
 * notes are user data and use their own keys.
 */
import {
  keepPreviousData,
  useInfiniteQuery,
  useQuery,
  type QueryClient,
} from '@tanstack/react-query'
import { useEffect, useMemo, useState } from 'react'
import { annotationsClient } from '@/lib/backend-client/annotations'
import type {
  IndexerState,
  SearchCount,
  SearchRequest,
} from '@/lib/backend-client/search'
import { explorerClient } from '@/lib/backend-client/explorer'
import { insightsClient, localDateKey } from '@/lib/backend-client/insights'
import { intelligenceClient } from '@/lib/backend-client/intelligence'
import { sourcesClient } from '@/lib/backend-client/sources'
import { starsClient } from '@/lib/backend-client/stars'
import { urlDetailClient } from '@/lib/backend-client/url-detail'
import { supportedBrowsers } from '@/lib/browser-icons'
import { queryKeys } from '@/lib/query'
import { useDashboard, useSnapshot } from '@/lib/queries/app'
import type {
  AiSearchNote,
  AiSearchResponse,
  AiServingIndex,
  HistoryEntry,
  HistoryQueryResponse,
} from '@/lib/types'
import type { DayRange, SearchSpec } from './history-params'
import {
  browserKindOf,
  type HistoryFilters,
  type VisitItem,
} from './history-types'
import { searchRevisionKey, useSearchStream } from './use-search-stream'

const key = (...parts: unknown[]) => [
  ...queryKeys.archiveData,
  'history',
  ...parts,
]

/**
 * Search reads the user's notes and tags (full text, `note:`, `tag:`), so a
 * saved note or tag can change what a search finds. A search on screen keeps
 * its rows; it looks at the index again and offers to search again.
 */
export function invalidateSearches(client: QueryClient) {
  void client.invalidateQueries({ queryKey: searchRevisionKey })
}

/**
 * Each semantic search the screen asks for: a visit to the page, another
 * text or filter, showing semantic results again, or "Search again". Its
 * answer is kept as it came, outside `archiveData`, so a backup or import
 * never asks it again by itself. Going back to an earlier text asks again
 * too: the backend ends the search History was paging when a new one
 * arrives, so the earlier answer's cursor is gone.
 */
let semanticRuns = 0

const PAGE_SIZE = 100
const SEMANTIC_PAGE_SIZE = 50
const SITES_PAGE_SIZE = 200

function fromEntry(entry: HistoryEntry): VisitItem {
  return {
    id: entry.id,
    profileId: entry.profileId,
    url: entry.url,
    title: entry.title ?? null,
    domain: entry.domain,
    visitTime: entry.visitTime,
    visitCount: entry.visitCount,
  }
}

/**
 * A note about how a semantic search ran, said under its status line.
 * Similar spellings are about the words and get their own line.
 */
export type SemanticSearchNote = Exclude<
  AiSearchNote,
  { code: 'similarSpellings' }
>

/** What a search knows so far. */
export interface SearchStatus {
  /** Matching pages; a lower bound until `exact`. */
  pages: SearchCount
  /** Matching visits; null for semantic search, which returns pages only. */
  visits: SearchCount | null
  /** The order of the rows shown can still change. */
  sorting: boolean
  /** False while the search index hasn't caught up with the archive: pages can be missing. */
  coverageComplete: boolean
  indexer: IndexerState | null
  /** What a semantic search fell back to or ran on instead; empty for the others. */
  notes: SemanticSearchNote[]
  /** Semantic search: the index that answered, which the line under the count names. */
  servedBy: AiServingIndex | null
  /**
   * No page has the exact words, so these are pages spelled close to them
   * (a semantic search: its word matches are).
   */
  similarSpellings: boolean
  /** The person stopped the search; what it found so far is shown. */
  stopped: boolean
}

/** The pages of a visit list, flattened. */
export interface VisitList {
  items: VisitItem[]
  /** Searches only. */
  search: SearchStatus | null
  isPending: boolean
  isPlaceholder: boolean
  error: Error | null
  hasNextPage: boolean
  isFetchingNextPage: boolean
  fetchNextPage: () => void
  /** A later page couldn't load; the rows above stay. Searches only. */
  moreError: Error | null
  /** The index holds changes these search results don't. */
  newer: boolean
  /** Ask again: the timeline's read, or the search from its start. */
  refetch: () => void
  /** End the streamed search where it is; null where there is none to end. */
  stop: (() => void) | null
}

/**
 * The timeline and the search results share one list. The timeline lists every
 * visit, read by cursor. Full-text and regex searches stream from the search
 * index (one row per page): the first rows arrive while ranking and counting
 * continue, and the count is a lower bound until it is exact. Semantic results
 * come from the AI search, which also returns one row per page.
 */
export function useVisitList(
  search: SearchSpec,
  filters: HistoryFilters,
  enabled: boolean,
): VisitList {
  const semantic = search.mode === 'semantic' && search.text !== ''
  // An invalid regex keeps the last valid search and its rows (dimmed) on screen.
  const streamed = search.text !== '' && !semantic

  const timeline = useInfiniteQuery({
    enabled: enabled && search.text === '',
    queryKey: key('list', 'visits', filters),
    initialPageParam: null as string | null,
    queryFn: ({ pageParam }) =>
      explorerClient.queryHistory({
        q: null,
        regexMode: false,
        sort: 'newest',
        ...filters,
        limit: PAGE_SIZE,
        cursor: pageParam,
        includeTotal: false,
      }),
    getNextPageParam: (last: HistoryQueryResponse) =>
      last.hasNext ? (last.nextCursor ?? undefined) : undefined,
    placeholderData: keepPreviousData,
  })

  const { startTimeMs, endTimeMs, browserKind, domain } = filters
  const typed = useMemo<SearchRequest | null>(
    () =>
      enabled && streamed && !search.regexError
        ? {
            query: search.pattern,
            regex: search.mode === 'regex',
            sort: search.sort,
            pageSize: PAGE_SIZE,
            startTimeMs,
            endTimeMs,
            browserKind,
            domain,
          }
        : null,
    [
      enabled,
      streamed,
      search.regexError,
      search.pattern,
      search.mode,
      search.sort,
      startTimeMs,
      endTimeMs,
      browserKind,
      domain,
    ],
  )
  const [lastValid, setLastValid] = useState(typed)
  if (!search.regexError && lastValid !== typed) setLastValid(typed)
  const stream = useSearchStream(search.regexError ? lastValid : typed)

  // Results belong to the index that answered. A newly published one (an
  // update, or the chosen model's index replacing the previous model's)
  // doesn't ask again by itself: the line under the count keeps naming the
  // index that answered, and the screen offers to search again.
  const serving = useSnapshot().aiStatus.serving ?? null
  // The backend keeps the search waiting for its next page until the screen
  // stops showing its results: another mode, the search cleared, the screen
  // turned off or left. Showing them again asks again.
  const showingSemantic = enabled && semantic
  const asked = showingSemantic ? JSON.stringify([search.text, filters]) : null
  const [run, setRun] = useState(() => ({ asked, n: ++semanticRuns }))
  if (run.asked !== asked) setRun({ asked, n: ++semanticRuns })
  // A semantic search shows the last one's rows (dimmed) until it answers only
  // while semantic results stay on screen. Once the screen leaves them (the
  // search cleared, or full text), the next one starts from its skeleton, as a
  // full-text search does: its stream drops the old rows on the way out.
  const [session, setSession] = useState({ id: 0, semantic })
  if (session.semantic !== semantic)
    setSession({ id: session.id + (semantic ? 1 : 0), semantic })
  const smart = useInfiniteQuery({
    enabled: showingSemantic,
    queryKey: ['history-semantic', search.text, filters, run.n, session.id],
    staleTime: Infinity,
    initialPageParam: null as string | null,
    // Filters apply to every visit before ranking, so pages and the count are the filtered ones.
    queryFn: ({ pageParam }) =>
      intelligenceClient.searchHistory({
        query: search.text,
        domain: filters.domain,
        browserKind: filters.browserKind,
        startDate:
          startTimeMs === null ? null : localDateKey(new Date(startTimeMs)),
        endDate: endTimeMs === null ? null : localDateKey(new Date(endTimeMs)),
        limit: SEMANTIC_PAGE_SIZE,
        cursor: pageParam,
      }),
    getNextPageParam: (last) => last.nextCursor ?? undefined,
    placeholderData: (previous, previousQuery) =>
      previousQuery?.queryKey[4] === session.id ? previous : undefined,
  })
  useEffect(() => {
    if (!showingSemantic) return
    return () => void intelligenceClient.endHistorySearch().catch(() => {})
  }, [showingSemantic])

  const first = smart.data?.pages[0]
  const [answer, setAnswer] = useState<{
    page: AiSearchResponse
    serving: AiServingIndex | null
  } | null>(null)
  if (first && !smart.isPlaceholderData && answer?.page !== first)
    setAnswer({ page: first, serving })
  const servedBy = answer && answer.page === first ? answer.serving : null

  const shown = stream.current ?? stream.placeholder
  const items = useMemo(() => {
    if (streamed) {
      return (shown?.pages ?? []).flatMap((page) =>
        page.items.map((hit) => fromEntry(hit.visit)),
      )
    }
    if (!semantic) {
      return (
        timeline.data?.pages.flatMap((page) => page.items.map(fromEntry)) ?? []
      )
    }
    return (smart.data?.pages ?? [])
      .flatMap((page) => page.items)
      .map<VisitItem>((item) => ({
        id: item.historyId,
        profileId: item.profileId,
        url: item.url,
        title: item.title ?? null,
        domain: item.domain,
        visitTime: Date.parse(item.visitedAt),
        score: item.score,
      }))
  }, [streamed, shown, semantic, smart.data, timeline.data])

  if (streamed) {
    const current = stream.current
    const last = current?.pages.at(-1)
    return {
      items,
      search: last
        ? {
            pages: last.count,
            visits: last.visits,
            sorting: current?.pages.some((page) => page.provisional) ?? false,
            coverageComplete: last.coverageComplete,
            indexer: current?.indexer ?? last.indexer,
            notes: [],
            servedBy: null,
            similarSpellings: last.similarSpellings ?? false,
            stopped: current?.stopped ?? false,
          }
        : null,
      isPending: enabled && shown === null,
      isPlaceholder: current === null && shown !== null,
      error: current?.error ? new Error(current.error) : null,
      hasNextPage: stream.hasNextPage,
      isFetchingNextPage: current?.loadingNext ?? false,
      fetchNextPage: stream.fetchNextPage,
      moreError: current?.moreError ? new Error(current.moreError) : null,
      newer: stream.newer,
      refetch: stream.searchAgain,
      stop: stream.stop,
    }
  }

  const active = semantic ? smart : timeline
  // Similar spellings get their own line; the others go under the semantic status.
  const notes = first?.noteCodes ?? []
  // A later page failed: the pages above stay, with the error at the end.
  const moreError = semantic && smart.isFetchNextPageError ? smart.error : null
  return {
    items,
    search:
      semantic && first
        ? {
            pages: { value: first.total, exact: true },
            visits: null,
            sorting: false,
            coverageComplete: first.searchState?.coverageComplete ?? true,
            indexer: first.searchState?.indexer ?? null,
            notes: notes.filter(
              (note): note is SemanticSearchNote =>
                note.code !== 'similarSpellings',
            ),
            servedBy,
            similarSpellings: notes.some(
              (note) => note.code === 'similarSpellings',
            ),
            stopped: false,
          }
        : null,
    isPending: enabled && (semantic || search.text === '') && active.isPending,
    isPlaceholder: active.isPlaceholderData,
    error: moreError ? null : active.error,
    hasNextPage: active.hasNextPage && moreError === null,
    isFetchingNextPage: active.isFetchingNextPage,
    fetchNextPage: () => void active.fetchNextPage(),
    moreError,
    newer:
      semantic &&
      answer !== null &&
      answer.page === first &&
      servingKey(answer.serving) !== servingKey(serving),
    refetch: semantic
      ? () => setRun({ asked, n: ++semanticRuns })
      : () => void active.refetch(),
    stop: null,
  }
}

/** Which index answers semantic searches: another model, or an update of the same. */
function servingKey(serving: AiServingIndex | null) {
  return serving
    ? `${serving.providerId}|${serving.model}|${serving.lastIndexedAt ?? ''}`
    : ''
}

export interface BrowserOption {
  kind: string
  name: string
  profileIds: string[]
}

/** The browsers present in the archive, falling back to the ones discovered on this machine. */
export function useBrowserCatalog() {
  const snapshot = useSnapshot()
  const stats = useQuery({
    queryKey: [...queryKeys.archiveData, 'source-stats'],
    queryFn: sourcesClient.stats,
  })

  return useMemo(() => {
    const names = new Map<string, string>()
    const profiles = new Map<string, Set<string>>()
    const add = (profileId: string, browserName: string) => {
      const kind = browserKindOf(profileId)
      names.set(
        kind,
        supportedBrowsers.find((browser) => browser.key === kind)?.name ??
          browserName,
      )
      profiles.set(kind, (profiles.get(kind) ?? new Set()).add(profileId))
    }
    const archived = stats.data ?? []
    if (archived.length > 0) {
      for (const stat of archived) add(stat.profileId, stat.browserName)
    } else {
      for (const profile of snapshot.browserProfiles) {
        if (profile.historyExists) add(profile.profileId, profile.browserName)
      }
    }
    const options: BrowserOption[] = [...profiles].map(([kind, ids]) => ({
      kind,
      name: names.get(kind) ?? kind,
      profileIds: [...ids],
    }))
    const nameOf = (profileId: string) => {
      const kind = browserKindOf(profileId)
      return (
        names.get(kind) ??
        supportedBrowsers.find((browser) => browser.key === kind)?.name ??
        kind
      )
    }
    return { options, nameOf }
  }, [stats.data, snapshot.browserProfiles])
}

export interface SiteCount {
  domain: string
  visits: number
}

/**
 * Every site visited in the date filter, most visited first, a page at a time.
 * The backend sums the profiles of the chosen browser; no site is cut off.
 */
export function useTopSites(
  range: DayRange | null,
  profileIds: string[] | null,
) {
  const dashboard = useDashboard()
  const earliest = dashboard.data?.earliestVisitAt
  const start =
    range?.start ?? (earliest ? localDateKey(new Date(earliest)) : '2000-01-01')
  const end = range?.end ?? localDateKey(new Date())
  const ready = range !== null || !dashboard.isPending

  return useInfiniteQuery({
    enabled: ready,
    queryKey: key('top-sites', start, end, profileIds),
    initialPageParam: null as string | null,
    queryFn: async ({ pageParam }) => {
      const section = await insightsClient.topSites(
        { dateRange: { start, end }, profileIds: profileIds ?? [] },
        SITES_PAGE_SIZE,
        pageParam,
      )
      return {
        sites: section.data.items.map<SiteCount>((site) => ({
          domain: site.registrableDomain,
          visits: site.visitCount,
        })),
        nextCursor: section.data.nextCursor,
        stale: section.meta?.state === 'stale',
      }
    },
    getNextPageParam: (last) => last.nextCursor ?? undefined,
    placeholderData: keepPreviousData,
    refetchInterval: (query) =>
      query.state.data?.pages.some((page) => page.stale) ? 5_000 : false,
  })
}

/** The newest visit to a site: gives Sites rows a subtitle and an icon to look up. */
export function useLatestVisit(domain: string, filters: HistoryFilters | null) {
  return useQuery({
    queryKey: key('latest-visit', domain, filters),
    queryFn: async () => {
      const response = await explorerClient.queryHistory({
        ...(filters ?? {}),
        domain,
        sort: 'newest',
        limit: 1,
        includeTotal: false,
      })
      return response.items[0] ? fromEntry(response.items[0]) : null
    },
    staleTime: 10 * 60_000,
  })
}

/** Every star, newest first, a page at a time as the list scrolls. */
export function useStarList() {
  return useInfiniteQuery({
    queryKey: ['stars', 'list'],
    queryFn: ({ pageParam }) =>
      starsClient.listStars(null, 'recently_starred', pageParam),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.nextCursor,
  })
}

export function useStarCounts() {
  return useQuery({
    queryKey: ['stars', 'counts'],
    queryFn: starsClient.getStarCounts,
  })
}

export function useUrlDetail(url: string) {
  return useQuery({
    queryKey: key('url-detail', url),
    queryFn: () => urlDetailClient.get(url),
  })
}

export function useUrlAnnotation(url: string) {
  return useQuery({
    queryKey: ['annotations', 'url', url],
    queryFn: () => annotationsClient.getUrlAnnotation(url),
    staleTime: 0,
  })
}
