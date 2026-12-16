/**
 * The notice beside search results while the search index hasn't caught up
 * with the archive (History, the command palette). Until then some pages can't
 * be found, so the results must not read as the whole answer: after an upgrade
 * or a reset the index is built from scratch (with its progress), and after a
 * write it lags a moment.
 *
 * A search on screen never starts over by itself. Where the screen can search
 * again (`onSearchAgain`), the notice offers it once the index holds changes
 * the results don't (`newer`): a build that went on, or a backup, an import or
 * a note since.
 */
import { Progress } from '@/components/ui/progress'
import { SearchNotice } from '@/components/app/search-submit'
import type { IndexerState } from '@/lib/backend-client/search'
import { useFormat, useI18n } from '@/lib/i18n'
import { cn } from '@/lib/cn'

export interface CoverageStatus {
  coverageComplete: boolean
  indexer: IndexerState | null
}

export function SearchCoverageNotice({
  status,
  newer = false,
  onSearchAgain,
  className,
}: {
  status: CoverageStatus | null
  /** The index holds changes these results don't. */
  newer?: boolean
  onSearchAgain?: () => void
  className?: string
}) {
  const { t } = useI18n()
  const format = useFormat()
  const again = newer && onSearchAgain ? onSearchAgain : null
  if (!status || (status.coverageComplete && !again)) return null
  const indexer = status.indexer
  const building =
    indexer !== null &&
    (indexer.phase === 'building' || indexer.phase === 'rebuilding') &&
    indexer.documentsTotal > 0
  const failed = indexer?.phase === 'failed'

  const text = failed
    ? t('history.coverage.failed', { error: indexer.error ?? '' })
    : building
      ? t('history.coverage.building', {
          done: format.number(indexer.documentsProcessed),
          total: format.number(indexer.documentsTotal),
        })
      : again
        ? t('search.newer')
        : t('history.coverage.updating')

  return (
    <div className={cn('flex flex-col gap-1.5', className)}>
      {again ? (
        <SearchNotice onAction={again}>{text}</SearchNotice>
      ) : (
        <p role="status" className="text-[13px] text-muted-foreground">
          {text}
        </p>
      )}
      {building && (
        <Progress
          className="h-1 max-w-[320px]"
          value={Math.min(
            100,
            (indexer.documentsProcessed / indexer.documentsTotal) * 100,
          )}
          aria-label={t('history.coverage.progressLabel')}
        />
      )}
    </div>
  )
}
