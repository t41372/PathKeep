/**
 * What every box that searches the archive shares, so the screens look and
 * behave alike (`ux-principles.md`「搜尋什麼時候開始」):
 * - the search button at the box's end, doing what Enter does: lit while the
 *   box holds words that haven't been searched; muted, but still there to
 *   press, when the box holds the words on screen (it searches them again,
 *   since results never refresh by themselves); off only with an empty box;
 * - the line saying which words the results on screen are for while the
 *   box holds others;
 * - a notice with a "Search again" button, for newer data, or for the rest
 *   of a search that couldn't load.
 *
 * Not responsible for: what the box holds or when a search runs
 * (`use-search-draft.ts` and each screen).
 */
import { CornerDownLeft } from 'lucide-react'
import type { ReactNode } from 'react'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/cn'
import { useI18n } from '@/lib/i18n'

export function SearchSubmitButton({
  pending,
  disabled,
  onClick,
  className,
}: {
  /** The box holds words that haven't been searched. */
  pending: boolean
  /** The box is empty: there is nothing to search. */
  disabled: boolean
  onClick: () => void
  className?: string
}) {
  const { t } = useI18n()
  return (
    <button
      type="button"
      aria-label={t('search.submit')}
      title={t('search.submitHint')}
      disabled={disabled}
      onClick={onClick}
      className={cn(
        'flex size-[22px] shrink-0 items-center justify-center rounded-full outline-none transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring/50 disabled:text-muted-foreground/40 motion-reduce:transition-none',
        pending && !disabled
          ? 'bg-primary text-primary-foreground hover:bg-primary/90'
          : 'text-muted-foreground enabled:hover:bg-muted enabled:hover:text-foreground',
        className,
      )}
    >
      <CornerDownLeft className="size-3.5" aria-hidden />
    </button>
  )
}

/** The results on screen are for `query`; the box holds other words. */
export function PendingSearchNote({
  query,
  className,
}: {
  query: string
  className?: string
}) {
  const { t } = useI18n()
  return (
    <p
      role="status"
      data-search-pending=""
      className={cn(
        'flex min-w-0 animate-rise items-center gap-1.5 text-[12px] text-muted-foreground',
        className,
      )}
    >
      <CornerDownLeft className="size-3 shrink-0" aria-hidden />
      <span className="min-w-0 truncate">{t('search.pending', { query })}</span>
    </p>
  )
}

/**
 * A short sentence and one button: "Search again" unless `action` names
 * another (a retry, or stopping a search). Above the results for newer data
 * or a search looking for similar spellings; at the end of the list when the
 * rest couldn't load.
 */
export function SearchNotice({
  children,
  onAction,
  action,
  actionLabel,
  className,
}: {
  children: ReactNode
  onAction: () => void
  action?: string
  /** The button's accessible name when its text alone doesn't say what it acts on. */
  actionLabel?: string
  className?: string
}) {
  const { t } = useI18n()
  return (
    <div
      role="status"
      className={cn(
        'flex animate-rise flex-wrap items-center gap-x-2.5 gap-y-1 text-[13px] text-muted-foreground',
        className,
      )}
    >
      <span className="min-w-0">{children}</span>
      <Button
        size="xs"
        variant="outline"
        onClick={onAction}
        aria-label={actionLabel}
      >
        {action ?? t('search.again')}
      </Button>
    </div>
  )
}
