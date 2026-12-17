/**
 * Holds one streamed search for the History list.
 *
 * Responsibilities:
 * - Start a search session when the request changes or the person asks to
 *   search again, and close the old one.
 * - Fold steps into pages: a step replaces the earlier steps of its page.
 * - Ask for the next page with the settled page's cursor.
 * - Keep the previous rows (dimmed) until the new session's first step lands.
 * - Never start over by itself: once rows are on screen they stay. When the
 *   index can find more than this session read (it caught up, or a backup,
 *   an import or a note added to it), say so (`newer`) and leave searching
 *   again to the person.
 * - When a later page fails, keep the pages above (`moreError`).
 * - Stop when the person asks (`stop`): the session ends, the rows found so
 *   far stay, and searching again starts it over.
 * - For a screen that shows only the first page (⌘K, `firstPageOnly`): end
 *   the session once that page is settled, so the backend stops counting
 *   every match, and neither follow the index nor offer a next page.
 *
 * Not responsible for: wording or layout (search-status.tsx), the timeline or
 * semantic search (queries.ts).
 *
 * Failure modes this guards against: a slow earlier session's events landing
 * in a newer search (every event is checked against the live session);
 * re-rendering on every step on a fast stream (steps are applied once per
 * animation frame); treating an empty step from a partly built index as "no
 * results" (coverage is reported separately); the session's first event (the
 * indexer's state, before any step) clearing the previous rows.
 */
import { useQuery } from '@tanstack/react-query'
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react'
import {
  searchClient,
  type IndexerState,
  type SearchEvent,
  type SearchRequest,
  type SearchStep,
} from '@/lib/backend-client/search'
import { queryKeys } from '@/lib/query'
import type { SearchStream } from '@/lib/ipc/search-stream'

export interface SearchStreamState {
  /** The session these pages came from: request and how many times it was searched again. */
  session: string | null
  pages: SearchStep[]
  indexer: IndexerState | null
  /** The search failed before any of its rows arrived. */
  error: string | null
  /** A later page (or the rest of a page) couldn't load; the rows above stay. */
  moreError: string | null
  /** The next page was asked for and hasn't started arriving. */
  loadingNext: boolean
  /** The person stopped this search; the rows it found stay. */
  stopped: boolean
}

/** How a screen uses its search's stream. */
export interface SearchStreamOptions {
  /**
   * Tells two searches for the same words apart: each Enter in ⌘K searches
   * again, even when the words didn't change.
   */
  attempt?: number
  /** The screen shows the first page and nothing more (⌘K). */
  firstPageOnly?: boolean
}

/**
 * The first page can't change any more: it is ranked, and it has rows or its
 * count is exact. A ranked page without rows while the count still runs isn't
 * the answer yet: when the exact words match nothing, the search goes on to
 * pages spelled close to them (`similarSpellings`).
 */
export function firstPageSettled(step: SearchStep) {
  return (
    step.page === 1 &&
    !step.provisional &&
    (step.items.length > 0 || step.count.exact)
  )
}

/** How often the index's progress is checked while it is busy. */
const INDEXER_POLL_MS = 1000

const EMPTY: SearchStreamState = {
  session: null,
  pages: [],
  indexer: null,
  error: null,
  moreError: null,
  loadingNext: false,
  stopped: false,
}

/**
 * The revision bumps whenever the archive or what search reads changed (a
 * backup, an import, a note or tag; see `invalidateSearches`). A search on
 * screen only looks at the index again; it never starts over.
 */
export const searchRevisionKey = [...queryKeys.archiveData, 'search-revision']

function errorText(error: unknown) {
  return error instanceof Error ? error.message : String(error)
}

/** The index is still working toward the archive's latest write. */
function busy(indexer: IndexerState) {
  switch (indexer.phase) {
    case 'building':
    case 'rebuilding':
    case 'updating':
      return true
    case 'ready':
      return indexer.appliedSeq < indexer.targetSeq
    default:
      return false
  }
}

function apply(
  state: SearchStreamState,
  event: SearchEvent,
): SearchStreamState {
  switch (event.type) {
    case 'indexer':
      return { ...state, indexer: event.data }
    case 'step': {
      const step = event.data
      const pages = state.pages.slice(0, step.page)
      pages[step.page - 1] = step
      return {
        ...state,
        pages,
        indexer: step.indexer,
        loadingNext: state.loadingNext && step.page < pages.length,
      }
    }
    case 'error':
      return state.pages.length > 0
        ? { ...state, moreError: event.data, loadingNext: false }
        : { ...state, error: event.data, loadingNext: false }
    case 'cancelled':
      return state
  }
}

export function useSearchStream(
  request: SearchRequest | null,
  { attempt = 0, firstPageOnly = false }: SearchStreamOptions = {},
) {
  const requestKey = request ? JSON.stringify(request) : null
  const revision = useQuery({
    queryKey: searchRevisionKey,
    queryFn: () => Date.now(),
    staleTime: Infinity,
    refetchOnWindowFocus: false,
  }).data
  const [state, setState] = useState<SearchStreamState>(EMPTY)
  const [restarts, setRestarts] = useState(0)
  const stream = useRef<SearchStream | null>(null)
  const session =
    requestKey === null ? null : `${requestKey}#${attempt}.${restarts}`
  const [resetFor, setResetFor] = useState(session)
  // Adjust only local view state when the request changes. Keep old rows as
  // placeholders; the effect below owns the external search subscription.
  if (resetFor !== session) {
    setResetFor(session)
    setState((previous) =>
      session === null
        ? EMPTY
        : { ...previous, error: null, moreError: null, loadingNext: false },
    )
  }

  // End the old subscription during commit, before its next animation frame.
  useLayoutEffect(() => {
    if (!request || session === null) return
    let live = true
    // A first-page-only search got its answer: the session ends here.
    let answered = false
    let queued: SearchEvent[] = []
    let frame = 0
    // Steps can arrive much faster than the screen refreshes; apply them once a frame.
    const flush = () => {
      frame = 0
      const events = queued
      queued = []
      if (!live || events.length === 0) return
      setState((previous) => {
        if (!live) return previous
        if (previous.session === session) return events.reduce(apply, previous)
        // Rows of the previous session stay (as placeholder) until this one's
        // first step or error; the indexer's state comes first and replaces nothing.
        if (
          !events.some(
            (event) => event.type === 'step' || event.type === 'error',
          )
        )
          return events.reduce(
            (held, event) =>
              event.type === 'indexer'
                ? { ...held, indexer: event.data }
                : held,
            previous,
          )
        return events.reduce(apply, {
          ...EMPTY,
          session,
          indexer: previous.indexer,
        })
      })
    }
    const onEvent = (event: SearchEvent) => {
      if (!live) return
      queued.push(event)
      if (frame === 0) frame = requestAnimationFrame(flush)
      if (
        firstPageOnly &&
        !answered &&
        event.type === 'step' &&
        firstPageSettled(event.data)
      ) {
        // What came stays; the backend stops counting the rest.
        answered = true
        stream.current?.close()
        stream.current = null
      }
    }
    void searchClient
      .start(request, onEvent)
      .then((started) => {
        if (!live) {
          started.close()
          return
        }
        if (answered) started.close()
        else stream.current = started
        setState((previous) => {
          if (!live || previous.session === session) return previous
          return { ...previous, indexer: started.indexer }
        })
      })
      .catch((error: unknown) => {
        if (!live) return
        setState((previous) => {
          if (!live) return previous
          return { ...EMPTY, session, error: errorText(error) }
        })
      })
    return () => {
      live = false
      if (frame !== 0) cancelAnimationFrame(frame)
      stream.current?.close()
      stream.current = null
    }
    // `request` is captured through `session`, which also changes on every search again;
    // `firstPageOnly` belongs to the screen and never changes for it.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session])

  const current = state.session === session ? state : null
  const firstPage = current?.pages[0]
  const lastPage = current?.pages.at(-1)
  const indexer = current?.indexer ?? null

  // A session reads the index as it was when it started. Follow the index
  // while it works, and look once after every write the app knows of, so
  // the screen can say when searching again would find more.
  // A first-page-only search has ended by then and searches again only on Enter.
  const watching = !firstPageOnly && firstPage !== undefined
  const following = watching && indexer !== null && busy(indexer)
  const lookedAt = useRef(revision)
  const shown = watching
  useEffect(() => {
    const changed = shown && lookedAt.current !== revision
    if (!following && !changed) return
    lookedAt.current = revision
    let live = true
    const look = () =>
      void searchClient
        .indexerState()
        .then((next) => {
          if (!live) return
          setState((previous) =>
            previous.session === session
              ? { ...previous, indexer: next }
              : previous,
          )
        })
        .catch(() => undefined)
    if (changed) look()
    const timer = following ? setInterval(look, INDEXER_POLL_MS) : undefined
    return () => {
      live = false
      clearInterval(timer)
    }
  }, [following, shown, revision, session])

  const fetchNextPage = useCallback(() => {
    const active = stream.current
    const cursor = lastPage?.cursor
    if (!active || !cursor || current?.loadingNext || current?.moreError) return
    setState((previous) => ({ ...previous, loadingNext: true }))
    // A cursor is single-use; if asking fails, only searching again helps.
    void searchClient
      .nextPage(active.sessionId, cursor)
      .catch((error: unknown) =>
        setState((previous) =>
          previous.session === session
            ? { ...previous, loadingNext: false, moreError: errorText(error) }
            : previous,
        ),
      )
  }, [lastPage?.cursor, current?.loadingNext, current?.moreError, session])

  const searchAgain = useCallback(() => setRestarts((n) => n + 1), [])

  // Ending the session drops its remaining events too: what was found stays.
  const stop = useCallback(() => {
    stream.current?.close()
    stream.current = null
    setState((previous) =>
      previous.session === session
        ? { ...previous, stopped: true, loadingNext: false }
        : previous,
    )
  }, [session])

  return useMemo(
    () => ({
      /** Pages of the current request, or null until its first step. */
      current,
      /** Rows still shown from an earlier session while this one starts. */
      placeholder: current === null && state.session !== null ? state : null,
      hasNextPage:
        !firstPageOnly &&
        Boolean(lastPage?.cursor) &&
        !current?.moreError &&
        !current?.stopped,
      fetchNextPage,
      /**
       * The index now holds changes this session doesn't read: searching
       * again would find more, or find what changed.
       */
      newer:
        firstPage !== undefined &&
        indexer !== null &&
        indexer.appliedSeq > firstPage.snapshotSeq,
      /** Start this search over; its rows stay, dimmed, until the new ones come. */
      searchAgain,
      /** End this search where it is; the rows it found stay. */
      stop,
    }),
    [
      current,
      state,
      firstPageOnly,
      lastPage?.cursor,
      fetchNextPage,
      firstPage,
      indexer,
      searchAgain,
      stop,
    ],
  )
}
