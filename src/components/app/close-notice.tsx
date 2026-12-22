/**
 * The X that puts a warning or hint away, the same on every notice that
 * stays on a page. It sits at the notice's top right, after its own
 * buttons. What closing does, and for how long, is the notice's
 * (`lib/closed-notices.ts` for most of them).
 */
import { X } from 'lucide-react'
import { cn } from '@/lib/cn'
import { useI18n } from '@/lib/i18n'

export function CloseNotice({
  title,
  onClose,
  className,
}: {
  /** The notice's title, so a screen reader says which notice closes. */
  title?: string
  onClose: () => void
  className?: string
}) {
  const { t } = useI18n()
  return (
    <button
      type="button"
      aria-label={
        title
          ? t('common.closeNoticeNamed', { title })
          : t('common.closeNotice')
      }
      title={t('common.close')}
      onClick={onClose}
      className={cn(
        'shrink-0 self-start rounded-md p-1 text-muted-foreground transition-colors hover:bg-card hover:text-foreground outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50',
        className,
      )}
    >
      <X aria-hidden className="size-4" />
    </button>
  )
}
