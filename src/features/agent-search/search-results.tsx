/**
 * Records while searching the full text (`agent-history.md` §3.4): how it
 * matches, in which tools and kinds of text (`search-controls.tsx`),
 * how far the search is (said aloud as it goes), what it left out or
 * looked for in another spelling, and every
 * matching conversation as it arrives, in a virtualized list. When it
 * ends: the exact numbers, or that nothing matched and what was searched;
 * how many of the conversations it searched couldn't be read in full, with
 * the way to list them, and folders the last backup didn't read in full;
 * a regular expression that does not compile or a search that failed says
 * so instead of "no results". A search that ended partway keeps its cards
 * and says why at the end of the list, with "Search again"; so does the
 * notice above them when conversations were saved after it answered. The
 * previous search's cards stay, dimmed, until the new one has its own.
 *
 * Responsible for: drawing a search's state. Not responsible for: running
 * it (`use-chat-search.ts`) or the URL (`chats-params.ts`).
 */
import { useVirtualizer } from '@tanstack/react-virtual'
import { SearchX, TriangleAlert } from 'lucide-react'
import { useCallback, useRef } from 'react'
import { Link } from 'react-router-dom'
import { SearchNotice } from '@/components/app/search-submit'
import { Button } from '@/components/ui/button'
import { Progress } from '@/components/ui/progress'
import { Skeleton } from '@/components/ui/skeleton'
import {
  SEARCH_ROLES,
  type SearchCard,
  type SearchMatch,
  type SearchRequest,
  type SearchRole,
  type SpellingChange,
} from '@/lib/backend-client/agent-search'
import { cn } from '@/lib/cn'
import { useI18n, type Formatters } from '@/lib/i18n'
import { spaceBackupPath } from '@/lib/spaces'
import { ResultCard } from './result-card'
import { SearchControls, type SearchChoices } from './search-controls'
import { useAnnounced } from './use-announced'
import { useChatSearch, type SearchState } from './use-chat-search'

/** The sentence under the roles: running, done, stopped. */
function statusText(
  t: ReturnType<typeof useI18n>['t'],
  f: Formatters,
  state: SearchState,
) {
  if (state.phase === 'searching' && state.stage === 'preparingIndex')
    return t('agentSearch.preparing.status')
  if (state.phase === 'searching' && state.stage === 'similarSpellings')
    return t('agentSearch.similar.looking')
  if (state.phase === 'searching' && state.stage === 'matching')
    return t('agentSearch.status.starting')
  const matches = t('agentSearch.status.matches', {
    count: state.hits,
    shown: f.number(state.hits),
  })
  if (state.phase === 'done')
    return t('agentSearch.status.done', {
      conversations: t('agentSearch.status.conversations', {
        count: state.conversations,
        shown: f.number(state.conversations),
      }),
      matches,
      searched: t(
        state.filtered
          ? 'agentSearch.status.searchedFiltered'
          : 'agentSearch.status.searchedAll',
        { count: state.total ?? 0, shown: f.number(state.total ?? 0) },
      ),
    })
  const found = t('agentSearch.status.found', {
    count: state.conversations,
    shown: f.number(state.conversations),
  })
  const progress =
    state.total === null
      ? f.number(state.scanned)
      : `${f.number(state.scanned)} / ${f.number(state.total)}`
  if (state.phase === 'stopped' || state.phase === 'halted')
    return t('agentSearch.status.stopped', { found, matches, progress })
  return t('agentSearch.status.searching', { found, matches, progress })
}

/**
 * What the search did with the words that isn't plain from them: messages
 * it left out (someone who types `rm -rf` may not mean that), and the near
 * spellings it looked for when nothing has the words as typed.
 */
function ReadAs({ state }: { state: SearchState }) {
  const { t, locale } = useI18n()
  const excluded = state.understood?.excluded ?? []
  const list = new Intl.ListFormat(locale, { type: 'disjunction' })
  return (
    <>
      {state.spellings.length > 0 && (
        <p role="status" className="text-[12.5px]">
          {t('agentSearch.similar.found', {
            changes: new Intl.ListFormat(locale, { type: 'unit' }).format(
              state.spellings.map(
                ({ from, to }) => `${from} → ${list.format(to)}`,
              ),
            ),
          })}
        </p>
      )}
      {excluded.length > 0 && (
        <p className="text-[12px] text-muted-foreground">
          {t('agentSearch.excluded', {
            words: list.format(
              excluded.map((word) =>
                t('agentSearch.excludedWord', {
                  word: word.replace(/^"|"$/g, ''),
                }),
              ),
            ),
          })}
        </p>
      )}
    </>
  )
}

/** The option someone may have meant by `-rf`, and the search for it as it is. */
function literally(query: string, excluded: readonly string[]) {
  const option = excluded.find(
    (word) => !word.startsWith('"') && query.includes(`-${word}`),
  )
  return option === undefined
    ? null
    : {
        text: `-${option}`,
        query: query.replace(`-${option}`, `"-${option}"`),
      }
}

function NoResults({
  query,
  state,
  roles,
  onSearch,
}: {
  query: string
  state: SearchState
  roles: SearchRole[]
  onSearch: (query: string) => void
}) {
  const { t, locale } = useI18n()
  const meant = literally(query, state.understood?.excluded ?? [])
  const all = !state.filtered && roles.length === SEARCH_ROLES.length
  const kinds = new Intl.ListFormat(locale, { type: 'conjunction' }).format(
    SEARCH_ROLES.filter((role) => roles.includes(role)).map((role) =>
      t(`agentSearch.scope.${role}`),
    ),
  )
  return (
    <div className="animate-rise flex flex-col items-center gap-2 px-8 py-10 text-center">
      <SearchX className="size-6 text-muted-foreground/70" aria-hidden />
      <p className="text-[14px] font-medium">
        {t(
          state.indexLag > 0
            ? 'agentSearch.empty.titleBehind'
            : 'agentSearch.empty.title',
          { query },
        )}
      </p>
      <p className="text-[12.5px] text-muted-foreground">
        {all
          ? t('agentSearch.empty.all', { count: state.total ?? 0 })
          : t('agentSearch.empty.some', {
              count: state.total ?? 0,
              kinds,
            })}
      </p>
      {meant && (
        <Button
          size="sm"
          variant="outline"
          onClick={() => onSearch(meant.query)}
        >
          {t('agentSearch.empty.literal', { text: meant.text })}
        </Button>
      )}
    </div>
  )
}

function Failed({
  state,
  onRetry,
}: {
  state: SearchState
  onRetry: () => void
}) {
  const { t } = useI18n()
  const code = state.error?.code
  const nothing = code === 'nothing_to_find'
  // The search itself is what has to change: trying it again won't help.
  const rewrite = code === 'invalid_regex' || nothing
  return (
    <div
      role="alert"
      className="animate-rise flex flex-col items-center gap-2 px-8 py-10 text-center"
    >
      <TriangleAlert className="size-6 text-muted-foreground/70" aria-hidden />
      <p className="text-[14px] font-medium">
        {t(
          code === 'invalid_regex'
            ? 'agentSearch.error.regex'
            : nothing
              ? 'agentSearch.error.nothing'
              : code === 'index_prepare_failed'
                ? 'agentSearch.error.prepare'
                : code === 'index_behind'
                  ? 'agentSearch.error.index'
                  : 'agentSearch.error.failed',
        )}
      </p>
      {(nothing ||
        (state.error && state.error.message !== state.error.code)) && (
        <p className="max-w-[320px] text-[12.5px] break-words text-muted-foreground">
          {nothing ? t('agentSearch.error.nothingBody') : state.error?.message}
        </p>
      )}
      {!rewrite && (
        <Button size="sm" variant="outline" onClick={onRetry}>
          {t('agentReader.rows.retry')}
        </Button>
      )}
    </div>
  )
}

/** Why a search ended partway, and the way on: searching again. */
function Halted({
  state,
  onSearchAgain,
  className,
}: {
  state: SearchState
  onSearchAgain: () => void
  className?: string
}) {
  const { t } = useI18n()
  const changed = state.error?.code === 'stale_cursor'
  return (
    <SearchNotice
      onAction={onSearchAgain}
      className={cn('justify-center px-4 py-4 text-center', className)}
    >
      {t(changed ? 'agentSearch.halted.changed' : 'agentSearch.halted.failed')}
      {!changed &&
        state.error &&
        state.error.message !== state.error.code &&
        ` ${state.error.message}`}
    </SearchNotice>
  )
}

/**
 * What a finished search couldn't read. The counts are of what it searched,
 * so a search of other conversations says nothing; without counts (a
 * conversation not listed yet) it says so without a number.
 */
function PartlyRead({
  counts,
  onShow,
}: {
  counts: SearchState['partlyRead']
  onShow: () => void
}) {
  const { t } = useI18n()
  const conversations = counts?.conversations ?? 0
  const folders = counts?.folders ?? 0
  return (
    <>
      {conversations > 0 && (
        <SearchNotice
          onAction={onShow}
          action={t('agentSearch.partlyRead.show', { count: conversations })}
          className="text-[12px]"
        >
          {t('agentSearch.partlyRead.conversations', { count: conversations })}
        </SearchNotice>
      )}
      {folders > 0 && (
        <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 text-[12px] text-muted-foreground">
          <span className="min-w-0">
            {t('agentSearch.partlyRead.folders', { count: folders })}
          </span>
          <Button asChild size="xs" variant="outline">
            <Link to={spaceBackupPath('agent')}>
              {t('agentSearch.partlyRead.backup')}
            </Link>
          </Button>
        </div>
      )}
      {conversations === 0 && folders === 0 && (
        <p className="text-[12px] text-muted-foreground">
          {t('agentSearch.partlyRead.some')}
        </p>
      )}
    </>
  )
}

export function SearchResults({
  request,
  rerun,
  selectedId,
  f,
  zone,
  choices,
  onSearch,
  onOpen,
  onShowPartlyRead,
}: {
  request: SearchRequest
  /** Bumps when the person searches the same words again. */
  rerun: number
  selectedId: string | null
  f: Formatters
  zone: string
  choices: SearchChoices
  /** Searches other words instead. */
  onSearch: (query: string) => void
  /** Opens a conversation at a snippet, with the spellings that found it. */
  onOpen: (
    card: SearchCard,
    snippet: SearchMatch | null,
    spellings: SpellingChange[],
  ) => void
  /** The list of the conversations it couldn't read in full. */
  onShowPartlyRead: () => void
}) {
  const { t } = useI18n()
  const { state, stop, retry } = useChatSearch(request, rerun)
  const scrollRef = useRef<HTMLDivElement>(null)
  // The previous search's cards, dimmed, until this one has its own.
  const held = state.cards.order.length === 0 ? state.held : null
  const { order, byId } = held ?? state.cards
  const running = state.phase === 'starting' || state.phase === 'searching'
  const halted = state.phase === 'halted' && held === null
  // eslint-disable-next-line react-hooks/incompatible-library -- the virtualizer is only read below
  const virtualizer = useVirtualizer({
    count: order.length + (halted ? 1 : 0),
    getScrollElement: () => scrollRef.current,
    estimateSize: () => 132,
    getItemKey: (index) => order[index] ?? 'halted',
    overscan: 6,
  })
  const status = statusText(t, f, state)
  const announced = useAnnounced(status, !running)
  const preparing = running && state.stage === 'preparingIndex'
  // Before it goes through the conversations it can't say how far it is.
  const progress =
    state.stage === 'delivering' && state.total
      ? Math.min(100, (state.scanned / state.total) * 100)
      : null
  const { spellings } = state
  const open = useCallback(
    (card: SearchCard, snippet: SearchMatch | null) =>
      onOpen(card, snippet, spellings),
    [onOpen, spellings],
  )
  return (
    <section
      aria-label={t('agentSearch.results')}
      className="flex min-h-0 flex-1 flex-col"
    >
      <SearchControls mode="text" choices={choices} />
      {state.phase !== 'failed' && (
        <div className="flex flex-col gap-1.5 border-b px-4 pb-2">
          <div className="flex items-center gap-2">
            <p
              aria-live="polite"
              className="min-w-0 flex-1 text-[12px] text-muted-foreground tabular"
            >
              <span className="sr-only">{announced}</span>
              <span aria-hidden data-search-status="">
                {state.phase === 'starting'
                  ? t('agentSearch.status.starting')
                  : status}
              </span>
            </p>
            {running && (
              <Button size="xs" variant="outline" onClick={stop}>
                {t('agentSearch.stop')}
              </Button>
            )}
          </div>
          {running && (
            <Progress
              value={progress}
              aria-label={t(
                preparing
                  ? 'agentSearch.preparing.progress'
                  : 'agentSearch.progress',
              )}
              className="h-1"
            />
          )}
          <ReadAs state={state} />
          {state.indexLag > 0 && (
            <p className="text-[12px] text-muted-foreground">
              {t('agentSearch.indexLag', { count: state.indexLag })}
            </p>
          )}
          {state.complete === false && state.indexLag === 0 && (
            <PartlyRead counts={state.partlyRead} onShow={onShowPartlyRead} />
          )}
          {state.newer && (
            <SearchNotice onAction={retry} className="text-[12px]">
              {t('search.newer')}
            </SearchNotice>
          )}
        </div>
      )}
      {state.phase === 'failed' ? (
        <Failed state={state} onRetry={retry} />
      ) : order.length === 0 ? (
        halted ? (
          <Halted state={state} onSearchAgain={retry} />
        ) : running ? (
          <div
            role="status"
            aria-label={t('agentSearch.status.starting')}
            className="flex flex-col gap-3 px-4 pt-3"
          >
            {Array.from({ length: 4 }, (_, index) => (
              <div key={index} className="flex flex-col gap-1.5">
                <Skeleton className="h-3.5 w-3/5" />
                <Skeleton className="h-3 w-4/5" />
              </div>
            ))}
          </div>
        ) : (
          <NoResults
            query={request.query}
            state={state}
            roles={request.roles}
            onSearch={onSearch}
          />
        )
      ) : (
        <div
          ref={scrollRef}
          role="feed"
          aria-label={t('agentSearch.results')}
          aria-busy={running}
          className="min-h-0 flex-1 overflow-y-auto"
        >
          <div
            className={cn(
              'relative w-full transition-opacity duration-150 motion-reduce:transition-none',
              // Not this search's cards: opening one would find other words.
              held && 'pointer-events-none opacity-60',
            )}
            style={{ height: virtualizer.getTotalSize() }}
          >
            {virtualizer.getVirtualItems().map((item) => {
              const card =
                item.index < order.length
                  ? byId.get(order[item.index])
                  : undefined
              return (
                <div
                  key={item.key}
                  data-index={item.index}
                  ref={virtualizer.measureElement}
                  className="absolute top-0 left-0 w-full"
                  style={{ transform: `translateY(${item.start}px)` }}
                >
                  {card ? (
                    <ResultCard
                      card={card}
                      selected={card.id === selectedId}
                      f={f}
                      zone={zone}
                      onOpen={open}
                    />
                  ) : (
                    item.index === order.length &&
                    halted && <Halted state={state} onSearchAgain={retry} />
                  )}
                </div>
              )
            })}
          </div>
        </div>
      )}
    </section>
  )
}
