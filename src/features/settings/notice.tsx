/**
 * A tinted callout inside a settings dialog or row: a warning or a plain
 * note. One that stays in a settings row can be closed (`onClose`); one in
 * a dialog goes with the dialog.
 */
import { TriangleAlert } from 'lucide-react'
import type { ReactNode } from 'react'
import { CloseNotice } from '@/components/app/close-notice'

export function Notice({
  tone,
  children,
  onClose,
}: {
  tone: 'warning' | 'info'
  children: ReactNode
  onClose?: () => void
}) {
  return (
    <div
      className={
        tone === 'warning'
          ? 'flex items-start gap-2.5 rounded-lg bg-brand-soft p-3 text-[13px]'
          : 'flex items-start gap-2.5 rounded-lg bg-muted p-3 text-[13px] text-muted-foreground'
      }
    >
      {tone === 'warning' && (
        <TriangleAlert className="mt-0.5 size-4 shrink-0 text-brand" />
      )}
      <span className="min-w-0 flex-1">{children}</span>
      {onClose && <CloseNotice onClose={onClose} className="-my-0.5" />}
    </div>
  )
}
