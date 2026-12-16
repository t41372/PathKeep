/**
 * The line above the results when no page has the search's exact words and
 * the search went on to pages spelled close to them (user decision
 * 2026-12-14, `docs/features/recall.md`): said the moment it switches, with
 * a button to stop it while it looks, and kept above the rows it finds, so
 * they never read as exact matches.
 *
 * Responsibilities: that sentence and its one action (stop while it looks,
 * search again once stopped).
 * Not responsible for: the count (`results-line.tsx`) or the empty states,
 * which say it themselves when nothing is on screen (`history-page.tsx`).
 */
import { SearchNotice } from '@/components/app/search-submit'
import { cn } from '@/lib/cn'
import { useI18n } from '@/lib/i18n'
import type { SearchSpec } from './history-params'
import type { VisitList } from './queries'

export function SimilarSpellingsNote({
  search,
  list,
  onSearchAgain,
  className,
}: {
  search: SearchSpec
  list: VisitList
  onSearchAgain: () => void
  className?: string
}) {
  const { t } = useI18n()
  const status = list.search
  // The rows on screen are the previous search's while this one starts.
  if (!status?.similarSpellings || list.isPlaceholder) return null
  const query = search.text
  const looking = !status.stopped && !status.pages.exact
  if (looking && list.stop) {
    return (
      <SearchNotice
        onAction={list.stop}
        action={t('search.stop')}
        actionLabel={t('search.stopLabel')}
        className={className}
      >
        {t('search.similarLooking', { query })}
      </SearchNotice>
    )
  }
  // Nothing on screen: the empty state says what happened.
  if (list.items.length === 0) return null
  if (status.stopped) {
    return (
      <SearchNotice onAction={onSearchAgain} className={className}>
        {t('search.similarStopped', { query })}
      </SearchNotice>
    )
  }
  return (
    <p
      role="status"
      className={cn('text-[13px] text-muted-foreground', className)}
    >
      {/* A semantic search's rows also hold pages close in meaning. */}
      {t(
        search.mode === 'semantic'
          ? 'search.similarWords'
          : 'search.similarFound',
        { query },
      )}
    </p>
  )
}
