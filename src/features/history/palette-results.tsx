/**
 * Browsing's results in ⌘K: up to six pages whose words match, one row per
 * page, each opening History on that visit; above them, the note that the
 * search index is still catching up when it is, and what the search found
 * when it isn't six exact matches: no page has the exact words and it is
 * looking for pages spelled close to them (with a button to stop), these
 * are such pages, it stopped, or nothing matches at all (user decision
 * 2026-12-14, `docs/features/recall.md`).
 *
 * Responsibilities: the search (once per Enter in the palette, never while
 * typing), its rows and the group around them, with the "Search … for …"
 * row the palette hands in last; one quiet line until the first answer
 * comes; the last answer, dimmed, while words typed since wait for Enter
 * or the next answer is on its way. The search streams like History's and
 * ends once its first page is settled, so the backend stops counting every
 * match for six rows (`useSearchStream`, `firstPageOnly`).
 * Not responsible for: that row itself (`src/app/shell/command-palette.tsx`).
 */
import { useMemo, useState } from 'react'
import {
  CommandGroup,
  CommandItem,
  CommandShortcut,
} from '@/components/ui/command'
import { SearchCoverageNotice } from '@/components/app/search-coverage'
import { SearchNotice } from '@/components/app/search-submit'
import type { SearchRequest } from '@/lib/backend-client/search'
import { cn } from '@/lib/cn'
import { useFormat, useI18n } from '@/lib/i18n'
import { spacePath, type PaletteResultsProps } from '@/lib/spaces'
import { SiteIcon } from './site-icon'
import { firstPageSettled, useSearchStream } from './use-search-stream'

const LINE = 'px-2 py-1.5 text-[13px] text-muted-foreground'

export default function PaletteResults({
  term,
  searchId,
  outdated,
  open,
  heading,
  searchRow,
}: PaletteResultsProps) {
  const { t } = useI18n()
  const format = useFormat()
  // One row per page: a page visited ten times should not fill the list.
  const request = useMemo<SearchRequest | null>(
    () =>
      term === '' ? null : { query: term, pageSize: 6, sort: 'relevance' },
    [term],
  )
  // Each Enter is one search; its answer stays as it came (a backup doesn't
  // search again by itself).
  const search = useSearchStream(request, {
    attempt: searchId,
    firstPageOnly: true,
  })
  // The words the rows on screen were searched with: while the next search
  // starts, the previous rows stay, and opening one or naming its words in
  // the line above uses theirs, not the new ones.
  const [answeredTerm, setAnsweredTerm] = useState(term)
  if (search.current && answeredTerm !== term) setAnsweredTerm(term)
  const shownTerm = search.current ? term : answeredTerm

  const shown = search.current ?? search.placeholder
  const page = shown?.pages[0]
  const items = page?.items ?? []
  const settled = page !== undefined && firstPageSettled(page)
  const dim =
    (outdated || search.placeholder) && 'opacity-60 transition-opacity'

  // Nothing searched yet: no group, not an empty heading.
  if (term === '') return null
  return (
    <CommandGroup heading={heading} className={cn(dim)}>
      {term !== '' && !shown && (
        <p role="status" className={LINE}>
          {t('shell.palette.searching')}
        </p>
      )}
      {shown?.error && (
        <p role="status" className={LINE}>
          {t('history.state.searchErrorTitle')}
        </p>
      )}
      {/* An index still catching up: these six can't be the whole answer. */}
      <SearchCoverageNotice status={page ?? null} className="px-2 py-1.5" />
      {page && (
        <Outcome
          similar={page.similarSpellings === true}
          settled={settled}
          stopped={shown?.stopped === true}
          found={items.length > 0}
          query={shownTerm}
          onStop={search.stop}
          onSearchAgain={search.searchAgain}
        />
      )}
      {items.map(({ visit }) => (
        <CommandItem
          key={visit.id}
          value={`visit:${visit.id}`}
          onSelect={() =>
            open(
              spacePath(
                'browsing',
                'history',
                `?q=${encodeURIComponent(shownTerm)}&visit=${visit.id}`,
              ),
            )
          }
        >
          <SiteIcon
            domain={visit.domain}
            lookup={visit}
            className="size-4 text-[9px]"
          />
          <span className="truncate">{visit.title || visit.url}</span>
          <CommandShortcut className="tracking-normal">
            {format.dayAndTime(visit.visitedAt)}
          </CommandShortcut>
        </CommandItem>
      ))}
      {searchRow}
    </CommandGroup>
  )
}

/**
 * The line that says what the first page holds when it isn't plain exact
 * matches, or nothing while it is being found and ranked.
 */
function Outcome({
  similar,
  settled,
  stopped,
  found,
  query,
  onStop,
  onSearchAgain,
}: {
  similar: boolean
  settled: boolean
  stopped: boolean
  found: boolean
  query: string
  onStop: () => void
  onSearchAgain: () => void
}) {
  const { t } = useI18n()
  if (similar && stopped) {
    return (
      <SearchNotice onAction={onSearchAgain} className="px-2 py-1.5">
        {found
          ? t('search.similarStopped', { query })
          : t('history.state.similarStoppedBody', { query })}
      </SearchNotice>
    )
  }
  if (similar && !settled) {
    return (
      <SearchNotice
        onAction={onStop}
        action={t('search.stop')}
        actionLabel={t('search.stopLabel')}
        className="px-2 py-1.5"
      >
        {t('search.similarLooking', { query })}
      </SearchNotice>
    )
  }
  if (!settled) {
    return found ? null : (
      <p role="status" className={LINE}>
        {t('shell.palette.searching')}
      </p>
    )
  }
  if (found) {
    return similar ? (
      <p role="status" className={LINE}>
        {t('search.similarFound', { query })}
      </p>
    ) : null
  }
  return (
    <p role="status" className={LINE}>
      {similar
        ? t('shell.palette.noPagesSimilar', { query })
        : t('shell.palette.noPages', { query })}
    </p>
  )
}
